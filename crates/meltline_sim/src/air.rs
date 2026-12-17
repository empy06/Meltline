//! The player's aircraft as the war sees it: something to shoot at. How it flies is not the sim's business;
//! its position arrives every tick as a logged command.

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};

use crate::{
    Battle, SimConfig, TICK_DT, Tick,
    combat::{GRAVITY, Shot, ShotKind},
    hq::ticks,
    rng::UnitRng,
    terrain::Terrain,
    tuning::Tuning,
    units::{Faction, UnitKind},
};

pub const AIRCRAFT_RADIUS: f32 = 3.2;

#[derive(Clone, Copy, Debug)]
pub struct Decoy {
    pub id: u32,
    pub pos: Vec3,
    pub vel: Vec3,
    pub until: u32,
}

#[derive(Resource, Default)]
pub struct Aircraft {
    /// In the air or on the ground somewhere on the battlefield, and not yet lost.
    pub active: bool,
    pub faction: u8,
    pub pos: Vec3,
    pub vel: Vec3,
    /// Damage taken since the war began. Only ever goes up; whoever flies the thing keeps track of repairs.
    pub struck: f32,
    pub decoys: Vec<Decoy>,
    pub missiles_fired: u32,
    next_missile: u32,
    next_decoy: u32,
    /// Rounds fired at the aircraft, and by its door gun, waiting to be launched.
    pub shots: Vec<Shot>,
}

impl Aircraft {
    pub fn drop_decoys(&mut self, tick: u32) {
        for i in 0..4 {
            let a = i as f32 * std::f32::consts::FRAC_PI_2 + 0.8;
            let vel = self.vel * 0.6 + Vec3::new(a.cos() * 16.0, 2.0, a.sin() * 16.0);
            self.decoys.push(Decoy { id: self.next_decoy, pos: self.pos, vel, until: tick + ticks(4.5) });
            self.next_decoy += 1;
        }
    }

    /// What a missile chases: a decoy it has fallen for, or the aircraft.
    pub fn lure(&self, missile: u32, at: Vec3, chance: f32) -> Option<(Vec3, bool)> {
        let fooled = self.decoys.iter().find(|d| {
            let roll = (missile ^ d.id.wrapping_mul(0x9E37_79B1)).wrapping_mul(0x85EB_CA6B) >> 16 & 1023;
            d.pos.distance_squared(at) < 350.0 * 350.0 && (roll as f32) < chance * 1024.0
        });
        match fooled {
            Some(d) => Some((d.pos, false)),
            None => self.active.then_some((self.pos, true)),
        }
    }
}

/// Enemy troops who can see the aircraft shoot at it. Serial, in grid order, which is the same on every run.
pub fn air_defence(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    terrain: Res<Terrain>,
    mut air: ResMut<Aircraft>,
) {
    for d in &mut air.decoys {
        d.vel *= 0.96;
        d.vel.y -= 3.0 * TICK_DT;
        d.pos += d.vel * TICK_DT;
    }
    air.decoys.retain(|d| d.until > tick.0);
    if !air.active {
        return;
    }
    let (at, vel) = (air.pos, air.vel);
    let ground = Vec2::new(at.x, at.z);
    let enemies = battle.enemies_of(Faction(air.faction));

    let range = tuning.rifle_range;
    let mut shots = Vec::new();
    enemies.for_each_in_box(ground - range, ground + range, |e| {
        let i = e.id as usize;
        let rate = match battle.kind[i] {
            UnitKind::Rifleman => tuning.air_rifle_rate,
            UnitKind::Carrier => tuning.air_rifle_rate * 4.0,
            _ => return,
        };
        let mut rng = UnitRng::new(config.seed ^ 0xA1_2D3F, tick.0, e.id);
        // Troops under fire keep their heads down.
        if rng.unit() >= rate * TICK_DT * (1.0 - battle.suppression[i]) {
            return;
        }
        let from = battle.pos[i] + Vec3::Y * 1.6;
        let distance = from.distance(at);
        if distance > range || !terrain.line_of_sight(from, at) {
            return;
        }
        let flight = distance / 520.0;
        let dir = (at + vel * flight - from).normalize();
        let side = Vec3::new(-dir.z, 0.0, dir.x).normalize_or(Vec3::X);
        // A fast crossing target is much harder to hit than a hovering one.
        let spread = tuning.air_spread + 0.0006 * vel.length();
        let aim = dir + side * rng.bell() * spread + Vec3::Y * rng.bell() * spread;
        shots.push(Shot {
            from,
            vel: aim.normalize() * 520.0 + Vec3::Y * (0.5 * GRAVITY * flight),
            faction: battle.faction[i],
            kind: ShotKind::Bullet,
            ttl: flight + 0.5,
        });
    });

    if tick.0 >= air.next_missile {
        let reach = tuning.missile_range;
        let mut best: Option<(f32, u32)> = None;
        enemies.for_each_in_box(ground - reach, ground + reach, |e| {
            let i = e.id as usize;
            if battle.kind[i] != UnitKind::Launcher || battle.suppression[i] > 0.5 {
                return;
            }
            let d = battle.pos[i].distance(at);
            if d < reach
                && best.is_none_or(|(b, _)| d < b)
                && terrain.line_of_sight(battle.pos[i] + Vec3::Y * 1.6, at)
            {
                best = Some((d, e.id));
            }
        });
        if let Some((_, id)) = best {
            let from = battle.pos[id as usize] + Vec3::Y * 1.8;
            shots.push(Shot {
                from,
                vel: ((at - from).normalize() + Vec3::Y * 0.25).normalize() * tuning.missile_speed,
                faction: battle.faction[id as usize],
                kind: ShotKind::Missile,
                ttl: 11.0,
            });
            let mut rng = UnitRng::new(config.seed ^ 0x3155_11E, tick.0, id);
            air.next_missile = tick.0 + ticks(rng.range(tuning.missile_gap.0, tuning.missile_gap.1));
            air.missiles_fired += 1;
        } else {
            // Nobody has a lock. Look again in half a second.
            air.next_missile = tick.0 + 10;
        }
    }
    air.shots.extend(shots);
}
