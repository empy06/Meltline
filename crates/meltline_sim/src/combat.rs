//! Pooled projectiles with simple ballistics. Every round is a real object that flies and can hit any enemy in its way.

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};

use crate::{Battle, SimConfig, TICK_DT, Tick, air::{AIRCRAFT_RADIUS, Aircraft}, rng::UnitRng, terrain::Terrain, tuning::Tuning};

pub const GRAVITY: f32 = 9.81;
pub const POOL: usize = 16_384;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShotKind {
    Bullet,
    Shell,
    /// Chases the player's aircraft, or a decoy.
    Missile,
}

#[derive(Clone, Copy)]
pub struct Shot {
    pub from: Vec3,
    pub vel: Vec3,
    pub faction: u8,
    pub kind: ShotKind,
    pub ttl: f32,
}

/// The round a unit fired this tick, if any.
#[derive(Component, Default)]
pub struct Outbox(pub Option<Shot>);

#[derive(Clone, Copy)]
struct Hit {
    at: Vec3,
    target: Option<u32>,
    air: bool,
}

/// A pool slot. Entities are spawned once and reused, so firing never allocates or changes archetypes.
#[derive(Component)]
pub struct Projectile {
    pub live: bool,
    pub pos: Vec3,
    pub prev: Vec3,
    pub vel: Vec3,
    pub faction: u8,
    pub kind: ShotKind,
    ttl: f32,
    /// Counts rounds fired since the war began.
    serial: u32,
    hit: Option<Hit>,
    near: [u32; 4],
    near_count: u8,
}

impl Projectile {
    pub fn empty() -> Self {
        Self {
            live: false,
            pos: Vec3::ZERO,
            prev: Vec3::ZERO,
            vel: Vec3::ZERO,
            faction: 0,
            kind: ShotKind::Bullet,
            ttl: 0.0,
            serial: 0,
            hit: None,
            near: [0; 4],
            near_count: 0,
        }
    }
}

#[derive(Resource)]
pub struct ProjectilePool {
    pub slots: Vec<Entity>,
    pub free: Vec<u32>,
    /// Rounds that could not be fired because the pool was empty. Should stay at zero.
    pub starved: u64,
    pub fired: u64,
}

/// Shell bursts this tick, for effects.
#[derive(Resource, Default)]
pub struct Bursts(pub Vec<Vec3>);

/// Moves rounds from unit outboxes into the pool, in unit-id order.
pub fn launch(mut pool: ResMut<ProjectilePool>, outboxes: Query<&Outbox>, mut air: ResMut<Aircraft>, mut rounds: Query<&mut Projectile>) {
    for shot in outboxes.iter().filter_map(|o| o.0).chain(air.shots.drain(..)) {
        let Some(slot) = pool.free.pop() else {
            pool.starved += 1;
            continue;
        };
        pool.fired += 1;
        if let Ok(mut p) = rounds.get_mut(pool.slots[slot as usize]) {
            *p = Projectile {
                live: true,
                pos: shot.from,
                prev: shot.from,
                vel: shot.vel,
                faction: shot.faction,
                kind: shot.kind,
                ttl: shot.ttl,
                serial: pool.fired as u32,
                ..Projectile::empty()
            };
        }
    }
}

/// Flies every live round one tick and finds the first thing it touches. Writes only to the round itself.
pub fn fly(
    battle: Res<Battle>,
    terrain: Res<Terrain>,
    tuning: Res<Tuning>,
    air: Res<Aircraft>,
    mut rounds: Query<&mut Projectile>,
) {
    rounds.par_iter_mut().for_each(|mut p| {
        if !p.live {
            return;
        }
        let a = p.pos;
        let mut closing = false;
        if p.kind == ShotKind::Missile {
            if let Some((goal, real)) = air.lure(p.serial, a, tuning.decoy_chance) {
                closing = real;
                let speed = p.vel.length();
                let (now, want) = (p.vel / speed, (goal - a).normalize_or(Vec3::Y));
                let turn = tuning.missile_turn * TICK_DT;
                let angle = now.angle_between(want);
                p.vel = now.lerp(want, (turn / angle.max(0.001)).min(1.0)).normalize_or(now) * speed;
            }
        } else {
            p.vel.y -= GRAVITY * TICK_DT;
        }
        let b = a + p.vel * TICK_DT;
        p.prev = a;
        p.pos = b;
        p.ttl -= TICK_DT;

        let seg = b - a;
        let seg_len2 = seg.length_squared();
        const NEAR_MISS: f32 = 4.0;
        let (a2, b2) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
        let mut first: Option<(f32, u32)> = None;
        let (mut near, mut near_count) = ([0; 4], 0u8);
        let enemy = 1 - p.faction;
        battle.near.for_each_in_box(a2.min(b2) - NEAR_MISS, a2.max(b2) + NEAR_MISS, |e| {
            let i = e.id as usize;
            if battle.faction[i] != enemy {
                return;
            }
            let kind = battle.kind[i];
            let centre = battle.pos[i] + Vec3::Y * (kind.height() * 0.5);
            let t = ((centre - a).dot(seg) / seg_len2).clamp(0.0, 1.0);
            let miss = a + seg * t - centre;
            let flat = Vec2::new(miss.x, miss.z).length_squared();
            let r = kind.radius();
            if flat < r * r && miss.y.abs() < kind.height() * 0.5 {
                if first.is_none_or(|(best, _)| t < best) {
                    first = Some((t, e.id));
                }
            } else if flat < NEAR_MISS * NEAR_MISS && (near_count as usize) < near.len() {
                near[near_count as usize] = e.id;
                near_count += 1;
            }
        });

        // The aircraft. Missiles go off close by; bullets have to hit.
        let struck = (air.active && air.faction == enemy && (p.kind != ShotKind::Missile || closing))
            .then(|| {
                let t = ((air.pos - a).dot(seg) / seg_len2).clamp(0.0, 1.0);
                let r = AIRCRAFT_RADIUS + if p.kind == ShotKind::Missile { 4.0 } else { 0.0 };
                ((a + seg * t).distance_squared(air.pos) < r * r).then_some(t)
            })
            .flatten();

        // Terrain, sampled about every 9 m for the fastest rounds.
        let ground = (1..=3).map(|k| k as f32 / 3.0).find_map(|t| {
            let q = a + seg * t;
            (q.y < terrain.height(Vec2::new(q.x, q.z))).then_some((t, q))
        });
        p.near = near;
        p.near_count = near_count;
        p.hit = match (first, ground) {
            (Some((t, id)), g) if g.is_none_or(|(tg, _)| t <= tg) => Some(Hit { at: a + seg * t, target: Some(id), air: false }),
            (_, Some((_, at))) => Some(Hit { at, target: None, air: false }),
            _ if p.ttl <= 0.0 => Some(Hit { at: b, target: None, air: false }),
            _ => None,
        };
        if let Some(t) = struck
            && ground.is_none_or(|(tg, _)| t <= tg)
            && first.is_none_or(|(tf, _)| t <= tf)
        {
            p.hit = Some(Hit { at: a + seg * t, target: None, air: true });
        }
    });
}

/// Turns hits into damage and suppression, and returns spent rounds to the pool.
/// Serial and in pool order, so the totals are the same on every run.
pub fn resolve(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut battle: ResMut<Battle>,
    mut pool: ResMut<ProjectilePool>,
    mut bursts: ResMut<Bursts>,
    mut air: ResMut<Aircraft>,
    mut rounds: Query<&mut Projectile>,
) {
    bursts.0.clear();
    let battle = &mut *battle;
    battle.damage.fill(0.0);
    battle.shock.fill(0.0);
    for (slot, mut p) in rounds.iter_mut().enumerate() {
        if !p.live {
            continue;
        }
        for &i in &p.near[..p.near_count as usize] {
            battle.shock[i as usize] += tuning.near_miss_shock;
        }
        let Some(hit) = p.hit.take() else { continue };
        p.live = false;
        pool.free.push(slot as u32);
        if hit.air {
            air.struck += match p.kind {
                ShotKind::Bullet => tuning.air_bullet_damage,
                ShotKind::Shell => 30.0,
                ShotKind::Missile => tuning.missile_damage,
            };
        }
        if let Some(i) = hit.target {
            let i = i as usize;
            battle.damage[i] += match (p.kind, battle.kind[i].is_vehicle()) {
                (ShotKind::Bullet, true) => 1.0,
                (ShotKind::Bullet, false) => {
                    let mut rng = UnitRng::new(config.seed ^ 0xC0_7E4, tick.0, slot as u32);
                    if rng.unit() < battle.cover[i] { 0.0 } else { tuning.rifle_damage }
                }
                (ShotKind::Shell | ShotKind::Missile, _) => tuning.shell_damage * 2.0,
            };
            battle.shock[i] += 0.25;
        }
        if p.kind != ShotKind::Bullet {
            bursts.0.push(hit.at);
            let r = tuning.shell_radius;
            let scare = r * 3.0;
            let c = Vec2::new(hit.at.x, hit.at.z);
            let (kind, cover, damage, shock) =
                (&battle.kind, &battle.cover, &mut battle.damage, &mut battle.shock);
            battle.near.for_each_in_box(c - scare, c + scare, |e| {
                let d = e.pos.distance(c);
                let i = e.id as usize;
                if d < scare {
                    shock[i] += 0.5 * (1.0 - d / scare);
                }
                if d < r && !kind[i].is_vehicle() {
                    damage[i] += tuning.shell_damage * (1.0 - d / r) * (1.0 - cover[i] * 0.8);
                }
            });
        }
    }
}
