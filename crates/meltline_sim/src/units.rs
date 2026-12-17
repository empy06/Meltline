//! Individual soldiers and vehicles: a flat FSM held in a small enum component.

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};

use crate::{
    Battle, Focus, SimConfig, TICK_DT, Tick,
    combat::{GRAVITY, Outbox, Shot, ShotKind},
    flow::{CENTRE, FlowCache, FlowFields},
    rng::UnitRng,
    squads::{SquadBoard, SquadOrder},
    terrain::{MAP_HALF, Terrain},
    tuning::Tuning,
};

pub const NO_TARGET: u32 = u32::MAX;

/// Stable index, assigned at spawn and never reused. Unit `i` is always element `i` of the `Battle` arrays.
#[derive(Component, Clone, Copy)]
pub struct UnitId(pub u32);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitKind {
    Rifleman,
    /// Carries the squad's anti-armour launcher.
    Launcher,
    Tank,
    Carrier,
}

impl UnitKind {
    #[inline]
    pub fn is_vehicle(self) -> bool {
        matches!(self, UnitKind::Tank | UnitKind::Carrier)
    }
    pub fn radius(self) -> f32 {
        if self.is_vehicle() { 3.0 } else { 0.5 }
    }
    pub fn height(self) -> f32 {
        if self.is_vehicle() { 2.6 } else { 1.8 }
    }
    pub fn max_health(self) -> f32 {
        match self {
            UnitKind::Tank => 900.0,
            UnitKind::Carrier => 500.0,
            _ => 100.0,
        }
    }
    fn muzzle(self) -> f32 {
        if self.is_vehicle() { 2.2 } else { 1.4 }
    }
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitState {
    Idle,
    Moving,
    Engaging,
    Suppressed,
    Retreating,
    Routed,
    /// Down and out of the fight. Dies if nobody comes.
    Wounded,
    /// Lifted out alive. Back on duty some day, but not in this battle.
    Evacuated,
    Dead,
}

impl UnitState {
    /// Not able to move or fight.
    #[inline]
    pub fn is_down(self) -> bool {
        matches!(self, UnitState::Wounded | UnitState::Evacuated | UnitState::Dead)
    }
}

pub const UNIT_STATES: [UnitState; 9] = [
    UnitState::Idle,
    UnitState::Moving,
    UnitState::Engaging,
    UnitState::Suppressed,
    UnitState::Retreating,
    UnitState::Routed,
    UnitState::Wounded,
    UnitState::Evacuated,
    UnitState::Dead,
];

#[derive(Component, Clone, Copy)]
pub struct Faction(pub u8);

#[derive(Component, Clone, Copy)]
pub struct Membership {
    pub squad: u32,
    pub slot: u8,
}

/// Position now and one tick ago, so the renderer can interpolate.
#[derive(Component, Clone, Copy)]
pub struct Motion {
    pub pos: Vec3,
    pub prev: Vec3,
    pub vel: Vec2,
    /// Unit vector on the ground plane.
    pub facing: Vec2,
    pub prev_facing: Vec2,
}

#[derive(Component, Clone, Copy)]
pub struct Vitals {
    pub health: f32,
    /// 0 calm, 1 pinned.
    pub suppression: f32,
    /// Ticks spent in the current state.
    pub state_ticks: u32,
}

#[derive(Component, Clone, Copy)]
pub struct Weapon {
    pub target: u32,
    pub cooldown: f32,
    pub burst_left: u8,
    /// Share of a full load, 0 to 1.
    pub ammo: f32,
}

fn reach(kind: UnitKind, t: &Tuning) -> f32 {
    match kind {
        UnitKind::Rifleman => t.rifle_range,
        UnitKind::Launcher => t.launcher_range,
        UnitKind::Tank | UnitKind::Carrier => t.cannon_range,
    }
}

/// Target acquisition and FSM transitions. Staggered: each unit runs this every 4 or 8 ticks.
#[allow(clippy::type_complexity)]
pub fn think(
    tick: Res<Tick>,
    focus: Res<Focus>,
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    terrain: Res<Terrain>,
    squads: Res<SquadBoard>,
    mut units: Query<(
        &UnitId,
        &UnitKind,
        &Faction,
        &Membership,
        &Motion,
        &mut UnitState,
        &mut Vitals,
        &mut Weapon,
    )>,
) {
    units.par_iter_mut().for_each(|(id, kind, faction, member, motion, mut state, mut vitals, mut weapon)| {
        if state.is_down() {
            return;
        }
        let ground = Vec2::new(motion.pos.x, motion.pos.z);
        let near = ground.distance_squared(focus.0) < tuning.focus_radius * tuning.focus_radius;
        let period = if near { tuning.near_period } else { tuning.far_period };
        if !(tick.0 + id.0).is_multiple_of(period) {
            return;
        }

        weapon.target = acquire(id.0, *kind, *faction, motion.pos, weapon.target, &tuning, &battle, &terrain);

        let squad = &squads.0[member.squad as usize];
        let s = vitals.suppression;
        let next = match *state {
            UnitState::Routed if vitals.state_ticks < 200 => UnitState::Routed,
            UnitState::Suppressed if s > 0.35 => {
                if s > 0.95 && squad.strength < 0.4 { UnitState::Routed } else { UnitState::Suppressed }
            }
            _ if s > 0.7 && !kind.is_vehicle() => UnitState::Suppressed,
            _ if squad.order == SquadOrder::FallBack => UnitState::Retreating,
            _ if squad.moves(member.slot) => UnitState::Moving,
            _ if weapon.target != NO_TARGET && weapon.ammo > 0.0 => UnitState::Engaging,
            _ => UnitState::Idle,
        };
        if next != *state {
            *state = next;
            vitals.state_ticks = 0;
        }
    });
}

/// Nearest few enemies in range, first one with a clear line of sight. Keeps a still-valid target.
#[allow(clippy::too_many_arguments)]
fn acquire(
    id: u32,
    kind: UnitKind,
    faction: Faction,
    pos: Vec3,
    current: u32,
    tuning: &Tuning,
    battle: &Battle,
    terrain: &Terrain,
) -> u32 {
    let range = reach(kind, tuning);
    let eye = pos + Vec3::Y * kind.muzzle();
    let visible = |t: u32| {
        let t = t as usize;
        battle.alive[t]
            && battle.pos[t].distance_squared(pos) < range * range
            && terrain.line_of_sight(eye, battle.pos[t] + Vec3::Y * 1.2)
    };
    if current != NO_TARGET && visible(current) {
        return current;
    }
    const K: usize = 4;
    let mut best = [(f32::MAX, NO_TARGET); K];
    let ground = Vec2::new(pos.x, pos.z);
    battle.enemies_of(faction).for_each_in_box(ground - range, ground + range, |e| {
        let vehicle = battle.kind[e.id as usize].is_vehicle();
        // Rifles cannot hurt armour. Launchers and tanks strongly prefer it.
        let weight = match kind {
            UnitKind::Rifleman if vehicle => return,
            UnitKind::Launcher | UnitKind::Tank if !vehicle => 6.0,
            _ => 1.0,
        };
        let d2 = e.pos.distance_squared(ground);
        if d2 > range * range {
            return;
        }
        // A small per-pair offset stops a whole squad picking the same man.
        let jitter = 1.0 + ((e.id ^ id.wrapping_mul(0x9E37_79B1)) % 64) as f32 / 64.0;
        let score = d2 * weight * jitter;
        if score < best[K - 1].0 {
            let mut i = K - 1;
            while i > 0 && score < best[i - 1].0 {
                best[i] = best[i - 1];
                i -= 1;
            }
            best[i] = (score, e.id);
        }
    });
    best.iter().map(|b| b.1).take_while(|&t| t != NO_TARGET).find(|&t| visible(t)).unwrap_or(NO_TARGET)
}

/// Movement: flow field, formation slot and separation. Runs every tick for every living unit.
#[allow(clippy::type_complexity)]
pub fn steer(
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    terrain: Res<Terrain>,
    flow: Res<FlowFields>,
    orders: Res<FlowCache>,
    squads: Res<SquadBoard>,
    mut units: Query<(&UnitId, &UnitKind, &Faction, &Membership, &UnitState, &Weapon, &mut Motion)>,
) {
    units.par_iter_mut().for_each(|(id, kind, faction, member, state, weapon, mut m)| {
        m.prev = m.pos;
        m.prev_facing = m.facing;
        if state.is_down() {
            m.vel = Vec2::ZERO;
            return;
        }
        let squad = &squads.0[member.squad as usize];
        let vehicle = kind.is_vehicle();
        let here = Vec2::new(m.pos.x, m.pos.z);
        let rear = if faction.0 == 0 { 0 } else { 2 };
        let column = match *state {
            UnitState::Moving => Some(CENTRE),
            UnitState::Retreating | UnitState::Routed => Some(rear),
            _ => None,
        };

        let mut want = Vec2::ZERO;
        if let Some(goal) = squad.goal.filter(|_| matches!(*state, UnitState::Moving | UnitState::Retreating)) {
            // Under a company order: follow its field to the area, then walk to the assigned spot.
            let field = orders.get(if vehicle { goal.vehicle_field } else { goal.infantry_field });
            let offset = squad.offset + slot_offset(member.slot as u32, vehicle);
            let to_spot = field.goal + offset - here;
            let distance = to_spot.length();
            want = if distance < 60.0 {
                if distance < 2.0 { Vec2::ZERO } else { to_spot / distance.max(6.0) }
            } else {
                let v = field.sample(here - squad.offset);
                let v = if v.length_squared() < 0.04 { field.sample(here) } else { v };
                let to_slot = squad.centroid + slot_offset(member.slot as u32, vehicle) - here;
                if to_slot.length_squared() < 100.0 * 100.0 { v + to_slot.clamp_length_max(12.0) / 12.0 * 0.5 } else { v }
            }
            .clamp_length_max(1.0);
        } else if let Some(column) = column {
            let field = flow.get(column, squad.lane, vehicle);
            // Sampling at a shifted point spreads squads that share a lane instead of stacking them.
            let shift = Vec2::new(0.0, squad.lateral);
            want = field.sample(here - shift);
            if want.length_squared() < 0.04 {
                want = field.sample(here);
            }
            let to_slot = squad.centroid + slot_offset(member.slot as u32, vehicle) - here;
            if *state == UnitState::Moving && to_slot.length_squared() < 100.0 * 100.0 {
                want += to_slot.clamp_length_max(12.0) / 12.0 * 0.6;
            }
            want = want.clamp_length_max(1.0);
        }

        // Separation from anyone close, friend or foe.
        let reach = if vehicle { 9.0 } else { 4.5 };
        let mut push = Vec2::ZERO;
        battle.near.for_each_in_box(here - reach, here + reach, |e| {
            if e.id == id.0 {
                return;
            }
            let gap = match (vehicle, battle.kind[e.id as usize].is_vehicle()) {
                (true, true) => 9.0,
                (false, false) => 2.2,
                (false, true) => 4.5,
                // Vehicles do not yield to infantry.
                (true, false) => return,
            };
            let d = here - e.pos;
            let l2 = d.length_squared();
            if l2 < gap * gap {
                let l = l2.sqrt();
                // Units on the same spot split by id.
                let dir = if l > 0.01 { d / l } else { Vec2::new(if id.0 < e.id { 1.0 } else { -1.0 }, 0.0) };
                push += dir * (1.0 - l / gap);
            }
        });

        let top = if vehicle { tuning.vehicle_speed } else { tuning.infantry_speed };
        let hurry = if *state == UnitState::Routed { 1.3 } else { 1.0 };
        let climb = 1.0 / (1.0 + 1.5 * terrain.slope(here));
        let desired = (want * hurry + push * 0.8).clamp_length_max(1.3) * top * climb;
        let accel = if vehicle { 0.12 } else { 0.35 };
        m.vel = m.vel + (desired - m.vel) * accel;

        let edge = Vec2::splat(MAP_HALF - 20.0);
        let next = (here + m.vel * TICK_DT).clamp(-edge, edge);
        m.pos = Vec3::new(next.x, terrain.height(next), next.y);

        let look = if weapon.target != NO_TARGET && !vehicle && *state != UnitState::Routed {
            let t = battle.pos[weapon.target as usize];
            Vec2::new(t.x - next.x, t.z - next.y)
        } else {
            m.vel
        };
        if look.length_squared() > 0.25 {
            let turn = if vehicle { 0.12 } else { 0.4 };
            m.facing = m.facing.lerp(look.normalize(), turn).normalize_or(look.normalize());
        }
    });
}

/// Where a member stands relative to the squad centre: two ranks of five.
pub fn slot_offset(slot: u32, vehicle: bool) -> Vec2 {
    let gap = if vehicle { 16.0 } else { 6.0 };
    Vec2::new((slot / 5) as f32 - 0.5, (slot % 5) as f32 - 2.0) * gap
}

/// Cooldowns and trigger pulls. Rounds go to the unit's own outbox; `combat::launch` collects them.
#[allow(clippy::type_complexity)]
pub fn shoot(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    mut units: Query<(&UnitId, &UnitKind, &UnitState, &Vitals, &Motion, &mut Weapon, &mut Outbox)>,
) {
    units.par_iter_mut().for_each(|(id, kind, state, vitals, motion, mut weapon, mut outbox)| {
        outbox.0 = None;
        weapon.cooldown -= TICK_DT;
        if weapon.target == NO_TARGET
            || !battle.alive[weapon.target as usize]
            || weapon.ammo <= 0.0
            || state.is_down()
            || matches!(state, UnitState::Routed | UnitState::Retreating)
        {
            weapon.burst_left = 0;
            return;
        }
        if weapon.burst_left == 0 && weapon.cooldown > 0.0 {
            return;
        }
        let mut rng = UnitRng::new(config.seed, tick.0, id.0);
        if weapon.burst_left == 0 {
            let (reload, rounds, bursts) = match kind {
                UnitKind::Rifleman => (tuning.rifle_reload, 3, tuning.rifle_bursts),
                UnitKind::Launcher => (tuning.launcher_reload, 1, tuning.launcher_shells),
                UnitKind::Tank => (tuning.cannon_reload, 1, tuning.cannon_shells),
                UnitKind::Carrier => (tuning.rifle_reload, 6, tuning.carrier_bursts),
            };
            let pinned = if *state == UnitState::Suppressed { 3.0 } else { 1.0 };
            // Running low, troops make each burst count.
            let frugal = if weapon.ammo < 0.25 { 1.8 } else { 1.0 };
            weapon.cooldown = reload * pinned * frugal * rng.range(0.7, 1.3);
            if !config.stress {
                weapon.ammo = (weapon.ammo - 1.0 / bursts).max(0.0);
            }
            weapon.burst_left = rounds;
        }
        weapon.burst_left -= 1;

        let shell = matches!(kind, UnitKind::Launcher | UnitKind::Tank);
        let speed = if shell { 260.0 } else { 520.0 };
        let from = motion.pos + Vec3::Y * kind.muzzle();
        let to = battle.pos[weapon.target as usize] + Vec3::Y;
        let dist = from.distance(to).max(1.0);
        let moving = if *state == UnitState::Moving { 2.5 } else { 1.0 };
        let base = if shell { tuning.cannon_spread } else { tuning.rifle_spread };
        let spread = base * moving * (1.0 + 2.0 * vitals.suppression);
        let dir = (to - from) / dist;
        let side = Vec3::new(-dir.z, 0.0, dir.x).normalize_or(Vec3::X);
        let flight = dist / speed;
        let aim = dir + side * rng.bell() * spread + Vec3::Y * (rng.bell() * spread * 0.5);
        // Aim high by the drop over the flight time.
        let vel = aim.normalize() * speed + Vec3::Y * (0.5 * GRAVITY * flight);
        outbox.0 = Some(Shot {
            from: from + dir * kind.radius(),
            vel,
            faction: battle.faction[id.0 as usize],
            kind: if shell { ShotKind::Shell } else { ShotKind::Bullet },
            ttl: flight + 0.4,
        });
    });
}

/// Applies the tick's damage and suppression, and replaces casualties when reinforcement is on.
#[allow(clippy::type_complexity)]
pub fn wound(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    terrain: Res<Terrain>,
    squads: Res<SquadBoard>,
    mut units: Query<(
        &UnitId,
        &UnitKind,
        &Faction,
        &Membership,
        &mut UnitState,
        &mut Vitals,
        &mut Motion,
        &mut Weapon,
    )>,
) {
    units.par_iter_mut().for_each(|(id, kind, faction, member, mut state, mut vitals, mut motion, mut weapon)| {
        let i = id.0 as usize;
        vitals.state_ticks += 1;
        if state.is_down() {
            if *state == UnitState::Wounded {
                // How long a casualty lasts varies from person to person, and is fixed by who they are.
                let toughness = 0.6 + 0.8 * ((id.0.wrapping_mul(0x9E37_79B1) >> 16) & 255) as f32 / 255.0;
                if vitals.state_ticks as f32 * TICK_DT > tuning.wounded_seconds * toughness {
                    *state = UnitState::Dead;
                    vitals.state_ticks = 0;
                }
            } else if config.stress
                && vitals.state_ticks as f32 * TICK_DT > tuning.respawn_seconds
            {
                let squad = &squads.0[member.squad as usize];
                let back = if faction.0 == 0 { -1.0 } else { 1.0 };
                let edge = Vec2::splat(MAP_HALF - 40.0);
                let at = squad.centroid
                    + Vec2::new(back * tuning.respawn_distance, 0.0)
                    + slot_offset(member.slot as u32, kind.is_vehicle());
                let at = at.clamp(-edge, edge);
                motion.pos = Vec3::new(at.x, terrain.height(at), at.y);
                motion.prev = motion.pos;
                *state = UnitState::Moving;
                weapon.ammo = 1.0;
                *vitals = Vitals { health: kind.max_health(), suppression: 0.0, state_ticks: 0 };
                weapon.target = NO_TARGET;
            }
            return;
        }
        vitals.suppression = (vitals.suppression * 0.97 + battle.shock[i]).min(1.0);
        vitals.health -= battle.damage[i];
        if vitals.health <= 0.0 {
            let survives = !config.stress
                && !kind.is_vehicle()
                && UnitRng::new(config.seed ^ 0xB10_0D, tick.0, id.0).unit() < tuning.wounded_share;
            *state = if survives { UnitState::Wounded } else { UnitState::Dead };
            vitals.state_ticks = 0;
            weapon.target = NO_TARGET;
        }
    });
}
