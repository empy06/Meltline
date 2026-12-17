//! The war, with no rendering. Depends on `bevy_ecs` alone and runs headless.
//!
//! The game and the headless runner both call [`setup`] on a `World` and then run the [`SimTick`]
//! schedule once per fixed tick. The same seed and the same command log give the same war.

pub mod air;
pub mod combat;
pub mod flow;
pub mod grid;
pub mod hq;
pub mod requests;
pub mod rng;
pub mod squads;
pub mod terrain;
pub mod tuning;
pub mod units;

use std::time::Instant;

use bevy_ecs::{prelude::*, schedule::ScheduleLabel};
use glam::{Vec2, Vec3};

use air::Aircraft;
use combat::{Bursts, Outbox, POOL, Projectile, ProjectilePool, Shot, ShotKind};
use flow::{CENTRE, FlowCache, FlowFields};
use grid::{Grid, GridEntry};
use hq::{Hq, Mailbox, SQUADS_PER_COMPANY, WarLog};
use requests::{AutoSupport, Delivery, Logistics, RequestBoard};
use squads::{Squad, SquadBoard, SquadBrief, SquadOrder, SquadState, lane_for};
use terrain::Terrain;
use tuning::Tuning;
use units::*;

pub const TICK_HZ: f64 = 20.0;
pub const TICK_DT: f32 = 1.0 / TICK_HZ as f32;

/// Runs one simulation tick.
#[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
pub struct SimTick;

#[derive(Resource, Clone, Debug)]
pub struct SimConfig {
    pub seed: u64,
    pub infantry: u32,
    pub vehicles: u32,
    /// The M1 stress test: no commanders, endless ammunition, and casualties are replaced to hold the count steady.
    pub stress: bool,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self { seed: 1, infantry: 5000, vehicles: 300, stress: false }
    }
}

#[derive(Resource, Default)]
pub struct Tick(pub u32);

/// Ground position the player cares about. Units near it think more often.
#[derive(Resource, Default)]
pub struct Focus(pub Vec2);

/// The only way the outside world touches the sim.
#[derive(Clone, Copy, Debug)]
pub enum Command {
    SetFocus(Vec2),
    /// Sends an AI pilot to answer a request.
    Dispatch { request: u32 },
    /// Lets AI pilots answer a side's requests on their own, most urgent first.
    AutoSupport { faction: u8, on: bool },
    /// "6 pallets delivered at this grid."
    DropSupplies { faction: u8, at: Vec2, pallets: u32, request: Option<u32> },
    /// Wounded within the radius go aboard the player's aircraft, up to the number of seats.
    LiftWounded { faction: u8, at: Vec2, seats: u32, radius: f32 },
    /// "4 wounded lifted." Answers a MEDEVAC request.
    ReportLifted { request: u32, count: u32 },
    /// The player takes a request off the board, or puts it back.
    Claim { request: u32, taken: bool },
    /// Where the player's aircraft is, every tick it is on the battlefield.
    Aircraft { faction: u8, pos: Vec3, vel: Vec3 },
    /// It went down with this many wounded aboard.
    AircraftLost { wounded: u32 },
    Decoys,
    DoorGun { from: Vec3, vel: Vec3 },
}

/// Commands stamped with the tick they apply on. Replaying the log with the same seed replays the war.
#[derive(Resource, Default)]
pub struct CommandLog {
    pub entries: Vec<(u32, Command)>,
    next: usize,
}

impl CommandLog {
    pub fn push(&mut self, tick: u32, command: Command) {
        self.entries.push((tick, command));
    }
}

/// Dense per-unit arrays indexed by `UnitId`, refreshed at the start of each tick.
/// Parallel systems read these and write only their own unit's components.
#[derive(Resource)]
pub struct Battle {
    pub pos: Vec<Vec3>,
    pub alive: Vec<bool>,
    pub kind: Vec<UnitKind>,
    pub faction: Vec<u8>,
    pub target: Vec<u32>,
    pub suppression: Vec<f32>,
    pub wounded: Vec<bool>,
    pub evacuated: Vec<bool>,
    pub ammo: Vec<f32>,
    /// Chance that cover stops a round.
    pub cover: Vec<f32>,
    pub damage: Vec<f32>,
    pub shock: Vec<f32>,
    /// Everyone alive, small cells: separation and projectile hits.
    pub near: Grid,
    /// One grid per faction, larger cells: target acquisition.
    by_faction: [Grid; 2],
}

impl Battle {
    #[inline]
    pub fn enemies_of(&self, f: Faction) -> &Grid {
        &self.by_faction[1 - f.0 as usize]
    }

    #[inline]
    pub fn side(&self, faction: u8) -> &Grid {
        &self.by_faction[faction as usize]
    }
}

pub const PHASES: [&str; 9] = ["snapshot", "command", "squads", "think", "steer", "shoot", "fly", "resolve", "wound"];

/// Wall-clock microseconds spent in each phase of the last tick. Never read by the simulation.
#[derive(Resource)]
pub struct TickTimings {
    pub micros: [f32; PHASES.len()],
    last: Instant,
    next: usize,
}

fn begin(mut t: ResMut<TickTimings>) {
    t.last = Instant::now();
    t.next = 0;
}

fn lap(mut t: ResMut<TickTimings>) {
    let now = Instant::now();
    let i = t.next;
    t.micros[i] = (now - t.last).as_secs_f32() * 1e6;
    t.last = now;
    t.next += 1;
}

#[allow(clippy::too_many_arguments)]
fn apply_commands(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut log: ResMut<CommandLog>,
    mut focus: ResMut<Focus>,
    mut auto: ResMut<AutoSupport>,
    mut board: ResMut<RequestBoard>,
    mut mail: ResMut<Mailbox>,
    mut logistics: ResMut<Logistics>,
    mut air: ResMut<Aircraft>,
    mut war: ResMut<WarLog>,
) {
    while let Some(&(at, command)) = log.entries.get(log.next) {
        if at > tick.0 {
            break;
        }
        match command {
            Command::SetFocus(p) => focus.0 = p,
            Command::Dispatch { request } => {
                board.dispatch(request, tick.0, &config, &tuning, &mut mail);
            }
            Command::AutoSupport { faction, on } => auto.0[faction as usize & 1] = on,
            Command::DropSupplies { faction, at, pallets, request } => {
                logistics.incoming.push(Delivery::Supplies { faction, at, pallets, request });
            }
            Command::LiftWounded { faction, at, seats, radius } => {
                logistics.incoming.push(Delivery::Seats { faction, at, seats, radius, request: None });
            }
            Command::ReportLifted { request, count } => board.lifted(request, count, tick.0, &mut war),
            Command::Claim { request, taken } => board.claim(request, taken),
            Command::Aircraft { faction, pos, vel } => {
                (air.active, air.faction, air.pos, air.vel) = (true, faction, pos, vel);
            }
            Command::AircraftLost { wounded } => {
                air.active = false;
                logistics.lost_aboard += wounded;
            }
            Command::Decoys => air.drop_decoys(tick.0),
            Command::DoorGun { from, vel } => {
                let faction = air.faction;
                air.shots.push(Shot { from, vel, faction, kind: ShotKind::Bullet, ttl: 1.6 });
            }
        }
        log.next += 1;
    }
}

fn snapshot(
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut battle: ResMut<Battle>,
    units: Query<(&UnitId, &Motion, &UnitState, &Vitals, &Weapon)>,
) {
    let b = &mut *battle;
    for (id, motion, state, vitals, weapon) in &units {
        let i = id.0 as usize;
        b.pos[i] = motion.pos;
        b.alive[i] = !state.is_down();
        b.wounded[i] = *state == UnitState::Wounded;
        b.evacuated[i] = *state == UnitState::Evacuated;
        b.ammo[i] = weapon.ammo;
        b.cover[i] = match *state {
            _ if config.stress => 0.0,
            UnitState::Suppressed => tuning.cover_prone,
            // Five seconds in one place is enough to find something to get behind.
            UnitState::Idle | UnitState::Engaging if vitals.state_ticks > 100 => tuning.cover_still,
            _ => tuning.cover_moving,
        };
        b.target[i] = weapon.target;
        b.suppression[i] = vitals.suppression;
    }
    let (pos, alive, faction) = (&b.pos, &b.alive, &b.faction);
    let living = (0..pos.len())
        .filter(|&i| alive[i])
        .map(|i| GridEntry { pos: Vec2::new(pos[i].x, pos[i].z), id: i as u32 });
    b.near.rebuild(living.clone());
    for (f, grid) in b.by_faction.iter_mut().enumerate() {
        grid.rebuild(living.clone().filter(move |e| faction[e.id as usize] == f as u8));
    }
}

fn advance_tick(mut tick: ResMut<Tick>) {
    tick.0 += 1;
}

const SQUAD_SIZE: u32 = 10;
const PLATOON_SIZE: u32 = 5;

/// Builds the battlefield, the order of battle and the [`SimTick`] schedule.
pub fn setup(world: &mut World, config: SimConfig, tuning: Tuning) {
    let terrain = Terrain::canyon(config.seed);
    let flow = FlowFields::build(&terrain);
    let mut orders = FlowCache::new(&terrain);

    let infantry_squads = config.infantry.div_ceil(SQUAD_SIZE);
    let platoons = config.vehicles.div_ceil(PLATOON_SIZE);
    let total = (config.infantry + config.vehicles) as usize;
    let squads_per_side = infantry_squads.div_ceil(2);
    let mut hq = if config.stress { Hq::default() } else { hq::form_up(&mut orders, squads_per_side) };
    let companies_per_side = hq.companies.len() as u32 / 2;
    let platoons_per_side = platoons.div_ceil(2);

    let mut battle = Battle {
        pos: vec![Vec3::ZERO; total],
        alive: vec![true; total],
        kind: Vec::with_capacity(total),
        faction: Vec::with_capacity(total),
        target: vec![NO_TARGET; total],
        suppression: vec![0.0; total],
        wounded: vec![false; total],
        evacuated: vec![false; total],
        ammo: vec![1.0; total],
        cover: vec![0.0; total],
        damage: vec![0.0; total],
        shock: vec![0.0; total],
        near: Grid::new(16.0),
        by_faction: [Grid::new(64.0), Grid::new(64.0)],
    };
    let mut board = SquadBoard::default();
    let mut squads = Vec::new();

    let mut next_id = 0;
    for s in 0..infantry_squads + platoons {
        let vehicle = s >= infantry_squads;
        let (index, count, size, end) = if vehicle {
            (s - infantry_squads, platoons, PLATOON_SIZE, config.infantry + config.vehicles)
        } else {
            (s, infantry_squads, SQUAD_SIZE, config.infantry)
        };
        let size = size.min(end - next_id);
        let faction = (index % 2) as u8;
        // Three echelons deep, starting just outside rifle range of each other.
        let k = index / 2;
        let (lane, lateral) = lane_for(k, count.div_ceil(2));
        let side = if faction == 0 { -1.0 } else { 1.0 };
        let depth = if vehicle { 280.0 } else { 190.0 } + (k % 3) as f32 * 35.0;
        let mut centroid = Vec2::new(side * depth, flow.get(CENTRE, lane, vehicle).goal.y + lateral);
        let (mut company, mut offset) = (None, Vec2::ZERO);
        if !config.stress {
            let (nth, place) = if vehicle {
                let nth = k * companies_per_side / platoons_per_side;
                (nth, k - (nth * platoons_per_side).div_ceil(companies_per_side))
            } else {
                (k / SQUADS_PER_COMPANY, k % SQUADS_PER_COMPANY)
            };
            let c = faction as u32 * companies_per_side + nth;
            let order = hq.companies[c as usize].standing;
            offset = hq::formation(place, vehicle, side);
            centroid = orders.get(order.infantry_field).goal + offset;
            hq.companies[c as usize].members.extend(next_id..next_id + size);
            company = Some(c);
        }
        let first = next_id;
        for slot in 0..size {
            let kind = match (vehicle, slot) {
                (true, 0..=2) => UnitKind::Tank,
                (true, _) => UnitKind::Carrier,
                (false, 4) => UnitKind::Launcher,
                _ => UnitKind::Rifleman,
            };
            let at = centroid + slot_offset(slot, vehicle);
            let pos = Vec3::new(at.x, terrain.height(at), at.y);
            let facing = Vec2::new(-side, 0.0);
            let mut rng = rng::UnitRng::new(config.seed, u32::MAX, next_id);
            world.spawn((
                UnitId(next_id),
                kind,
                Faction(faction),
                Membership { squad: s, slot: slot as u8 },
                Motion { pos, prev: pos, vel: Vec2::ZERO, facing, prev_facing: facing },
                UnitState::Idle,
                Vitals { health: kind.max_health(), suppression: 0.0, state_ticks: 0 },
                Weapon { target: NO_TARGET, cooldown: rng.range(0.0, 3.0), burst_left: 0, ammo: 1.0 },
                Outbox::default(),
            ));
            battle.kind.push(kind);
            battle.faction.push(faction);
            next_id += 1;
        }
        board.0.push(SquadBrief {
            order: SquadOrder::Hold,
            centroid,
            strength: 1.0,
            lane,
            lateral,
            goal: company.map(|c| hq.companies[c as usize].standing),
            offset,
        });
        squads.push((
            Squad { id: s, first, size, lane, lateral, company, offset, state_ticks: 0, centroid, strength: 1.0 },
            SquadState::Advance,
        ));
    }
    world.spawn_batch(squads);
    let slots: Vec<Entity> = world.spawn_batch((0..POOL).map(|_| Projectile::empty())).collect();

    world.insert_resource(ProjectilePool { slots, free: (0..POOL as u32).rev().collect(), starved: 0, fired: 0 });
    world.insert_resource(terrain);
    world.insert_resource(flow);
    world.insert_resource(orders);
    world.insert_resource(hq);
    world.init_resource::<Mailbox>();
    world.init_resource::<WarLog>();
    world.init_resource::<RequestBoard>();
    world.init_resource::<Logistics>();
    world.init_resource::<AutoSupport>();
    world.init_resource::<Aircraft>();
    world.insert_resource(battle);
    world.insert_resource(board);
    world.insert_resource(config);
    world.insert_resource(tuning);
    world.init_resource::<Tick>();
    world.init_resource::<Focus>();
    world.init_resource::<CommandLog>();
    world.init_resource::<Bursts>();
    world.insert_resource(TickTimings { micros: [0.0; PHASES.len()], last: Instant::now(), next: 0 });

    let mut schedule = Schedule::new(SimTick);
    // Phases run one after another; the heavy ones are parallel inside. Order matters for determinism.
    schedule.add_systems(
        (
            (apply_commands, begin, snapshot, lap).chain(),
            (
                hq::deliver,
                requests::supply,
                hq::assess,
                hq::company_command,
                hq::battalion_command,
                requests::manage,
                lap,
            )
                .chain(),
            (squads::command, lap).chain(),
            (units::think, lap).chain(),
            (units::steer, lap).chain(),
            (units::shoot, air::air_defence, combat::launch, lap).chain(),
            (combat::fly, lap).chain(),
            (combat::resolve, lap).chain(),
            (units::wound, lap, advance_tick).chain(),
        )
            .chain(),
    );
    world.add_schedule(schedule);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Census {
    /// Indexed like [`UNIT_STATES`].
    pub states: [u32; 9],
    pub alive_infantry: u32,
    pub alive_vehicles: u32,
    pub with_target: u32,
    pub live_rounds: u32,
}

pub fn census(world: &mut World) -> Census {
    let mut c = Census::default();
    for (state, kind, weapon) in world.query::<(&UnitState, &UnitKind, &Weapon)>().iter(world) {
        c.states[*state as usize] += 1;
        if !state.is_down() {
            if kind.is_vehicle() {
                c.alive_vehicles += 1;
            } else {
                c.alive_infantry += 1;
            }
            c.with_target += (weapon.target != NO_TARGET) as u32;
        }
    }
    c.live_rounds = world.query::<&Projectile>().iter(world).filter(|p| p.live).count() as u32;
    c
}

/// FNV-1a over everything that matters. Two runs of the same war give the same value on every tick.
pub fn world_hash(world: &mut World) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |v: u32| h = (h ^ v as u64).wrapping_mul(0x100_0000_01b3);
    for (m, s, v, w) in world.query::<(&Motion, &UnitState, &Vitals, &Weapon)>().iter(world) {
        for f in [m.pos.x, m.pos.y, m.pos.z, m.vel.x, m.vel.y, v.health, v.suppression, w.cooldown, w.ammo] {
            eat(f.to_bits());
        }
        eat(*s as u32);
        eat(w.target);
    }
    for p in world.query::<&Projectile>().iter(world).filter(|p| p.live) {
        for f in p.pos.to_array() {
            eat(f.to_bits());
        }
    }
    eat(world.resource::<Aircraft>().struck.to_bits());
    for r in &world.resource::<RequestBoard>().all {
        eat(r.state as u32);
        eat(r.written);
    }
    h
}
