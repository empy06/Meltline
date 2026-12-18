//! The dropship: how it flies, what it carries and what it does for the people on the ground.
//!
//! This runs once per sim tick, outside the sim. The sim only ever hears about it through commands, so a sortie can be
//! replayed from the seed and the command log.

use bevy::prelude::*;
use meltline_sim::{
    Command, CommandLog, TICK_DT, TICK_HZ, Tick,
    air::Aircraft,
    requests::{Logistics, RequestBoard, RequestKind},
    rng::UnitRng,
    terrain::{MAP_HALF, Terrain, canyon_center},
};

/// The player flies for Blue.
pub const SIDE: u8 = 1;
/// Height of the hull's centre when it stands on its gear.
pub const GEAR: f32 = 1.9;
pub const PAD_RADIUS: f32 = 32.0;
pub const TANK: f32 = 2400.0;
pub const FULL_DECOYS: u32 = 6;

const EMPTY: f32 = 8000.0;
const POD: f32 = 450.0;
const CASUALTY: f32 = 100.0;
const MAX_LIFT: f32 = 172_000.0;
const G: f32 = 9.81;
pub const TOP_SPEED: f32 = 75.0;
/// Pods let go lower than this fall free. Higher up, a parachute opens.
const FREE_DROP: f32 = 13.0;
const WIND: Vec3 = Vec3::new(2.5, 0.0, 1.5);
/// Stretcher-bearers bring in wounded from this far around the aircraft, one at a time.
pub const BEARERS: f32 = 120.0;
const SECONDS_PER_CASUALTY: f32 = 1.2;
const SECONDS_TO_NEW_SHIP: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Loadout {
    pub name: &'static str,
    pub pods: u32,
    pub stretchers: u32,
}

pub const LOADOUTS: [Loadout; 3] = [
    Loadout { name: "Supply", pods: 8, stretchers: 0 },
    Loadout { name: "Mixed", pods: 4, stretchers: 10 },
    Loadout { name: "MEDEVAC", pods: 0, stretchers: 20 },
];

/// What the pilot is asking for. Held controls are refreshed every frame; the rest stay set until a tick uses them.
#[derive(Resource, Default, Clone, Debug)]
pub struct Controls {
    pub forward: f32,
    pub slide: f32,
    pub turn: f32,
    pub climb: f32,
    pub fire: bool,
    /// Where the door gun points.
    pub aim: Vec3,
    pub drop_pod: bool,
    pub decoys: bool,
    pub loadout: Option<usize>,
    pub half_tank: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Flying,
    Landed,
    /// Shot down or crashed. The pilot is out, and a new aircraft is ready at this tick.
    Ejected { until: u32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub pos: Vec3,
    pub yaw: f32,
    /// Nose down and right side down, in radians. Only for show.
    pub pitch: f32,
    pub roll: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Pod {
    pub pos: Vec3,
    pub prev: Vec3,
    pub vel: Vec3,
    pub chute: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Tally {
    pub pods_landed: u32,
    pub pods_smashed: u32,
    pub brought_home: u32,
    pub lost_aboard: u32,
    pub ships_lost: u32,
}

#[derive(Resource, Debug)]
pub struct Ship {
    pub now: Pose,
    pub before: Pose,
    pub vel: Vec3,
    pub phase: Phase,
    pub fuel: f32,
    pub hull: f32,
    pub pods: u32,
    pub aboard: u32,
    pub decoys: u32,
    pub loadout: usize,
    pub half_tank: bool,
    pub base: Vec3,
    /// The request the player has taken.
    pub task: Option<u32>,
    pub falling: Vec<Pod>,
    /// Requests the player has answered, once for every pod or rescue.
    pub answered: Vec<u32>,
    pub tally: Tally,
    /// The last thing that happened, and when.
    pub message: (String, u32),
    lifted_here: u32,
    struck_seen: f32,
    boarded_seen: u32,
    next_casualty: u32,
    next_decoys: u32,
}

fn flat(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// The flattest ground on the canyon floor well behind the line.
pub fn find_base(terrain: &Terrain, side: u8) -> Vec3 {
    let x = if side == 0 { -1760.0 } else { 1760.0 };
    let centre = Vec2::new(x, canyon_center(x));
    let rough = |p: Vec2| {
        (0..12).map(|i| terrain.slope(p + Vec2::from_angle(i as f32 * 0.52) * 22.0)).fold(terrain.slope(p), f32::max)
    };
    let spot = (0..400)
        .map(|i| centre + Vec2::new(((i % 20) as f32 - 10.0) * 12.0, ((i / 20) as f32 - 10.0) * 30.0))
        .min_by(|a, b| rough(*a).total_cmp(&rough(*b)))
        .unwrap_or(centre);
    Vec3::new(spot.x, terrain.height(spot), spot.y)
}

impl Ship {
    pub fn at_base(terrain: &Terrain) -> Self {
        let base = find_base(terrain, SIDE);
        let pose = Pose { pos: base + Vec3::Y * GEAR, yaw: std::f32::consts::PI, pitch: 0.0, roll: 0.0 };
        Self {
            now: pose,
            before: pose,
            vel: Vec3::ZERO,
            phase: Phase::Landed,
            fuel: TANK,
            hull: 100.0,
            pods: LOADOUTS[1].pods,
            aboard: 0,
            decoys: FULL_DECOYS,
            loadout: 1,
            half_tank: false,
            base,
            task: None,
            falling: Vec::new(),
            answered: Vec::new(),
            tally: Tally::default(),
            message: (String::new(), 0),
            lifted_here: 0,
            struck_seen: 0.0,
            boarded_seen: 0,
            next_casualty: 0,
            next_decoys: 0,
        }
    }

    pub fn mass(&self) -> f32 {
        EMPTY + self.fuel + self.pods as f32 * POD + self.aboard as f32 * CASUALTY
    }

    /// Lift to spare when hovering, as a share of the weight.
    pub fn spare_lift(&self) -> f32 {
        MAX_LIFT / (self.mass() * G) - 1.0
    }

    pub fn stretchers(&self) -> u32 {
        LOADOUTS[self.loadout].stretchers
    }

    pub fn forward(&self) -> Vec3 {
        Quat::from_rotation_y(self.now.yaw) * Vec3::X
    }

    /// Height of the gear above the ground.
    pub fn altitude(&self, terrain: &Terrain) -> f32 {
        self.now.pos.y - GEAR - terrain.height(flat(self.now.pos))
    }

    /// Will hit the ground hard within three seconds if nothing changes.
    pub fn about_to_crash(&self, terrain: &Terrain) -> bool {
        self.phase == Phase::Flying
            && self.vel.length() > 14.0
            && (1..=12).any(|i| {
                let p = self.now.pos + self.vel * i as f32 * 0.25;
                p.y - GEAR < terrain.height(flat(p))
            })
    }

    pub fn on_pad(&self) -> bool {
        self.phase == Phase::Landed && flat(self.now.pos).distance(flat(self.base)) < PAD_RADIUS
    }

    pub fn lost(&self) -> bool {
        matches!(self.phase, Phase::Ejected { .. })
    }

    pub fn say(&mut self, tick: u32, text: impl Into<String>) {
        self.message = (text.into(), tick);
    }

    /// One tick of flight. The controls ask for a velocity, and weight and lift decide how fast it comes.
    fn fly(&mut self, c: &Controls, terrain: &Terrain) {
        self.before = self.now;
        let dt = TICK_DT;
        let mass = self.mass();
        let lifting = c.climb > 0.05;
        if self.phase == Phase::Landed && !(lifting && self.fuel > 0.0) {
            self.vel = Vec3::ZERO;
            self.fuel = (self.fuel - 0.3 * dt).max(0.0);
            (self.now.pitch, self.now.roll) = (self.now.pitch * 0.8, self.now.roll * 0.8);
            return;
        }
        self.phase = Phase::Flying;

        self.now.yaw -= c.turn * 1.4 * dt;
        let (ahead, right) = (self.forward(), Quat::from_rotation_y(self.now.yaw) * Vec3::Z);
        let powered = self.fuel > 0.0;
        let top = if c.forward > 0.0 { TOP_SPEED } else { 22.0 };
        let level = Vec3::new(self.vel.x, 0.0, self.vel.z);
        let want = ahead * c.forward * top + right * c.slide * 20.0;
        let push = if powered { ((want - level) * 1.1).clamp_length_max(95_000.0 / mass) } else { Vec3::ZERO };

        // Out of fuel, the last of the thrust only slows the fall.
        let available = if powered { MAX_LIFT } else { MAX_LIFT * 0.35 };
        // No climbing far above the plateau.
        let ceiling = ((420.0 - self.now.pos.y) / 40.0).clamp(-1.0, 1.0);
        let rate = if c.climb > 0.0 { 14.0 } else { 11.0 };
        let want_up = if powered { (c.climb * rate).min(14.0 * ceiling) } else { 0.0 };
        let lift = (mass * (G + (want_up - self.vel.y) * 2.0)).clamp(0.0, available);
        let drag = self.vel * self.vel.length() * 0.0006;
        self.vel += (push + Vec3::Y * (lift / mass - G) - drag) * dt;
        self.now.pos += self.vel * dt;
        if powered {
            self.fuel = (self.fuel - (1.0 + 2.6 * lift / MAX_LIFT) * dt).max(0.0);
        }

        let lean = |a: f32| (a / 16.0).clamp(-0.5, 0.5);
        let pitch = lean(push.dot(ahead)) * 0.8 + self.vel.dot(ahead) / TOP_SPEED * 0.15;
        let roll = lean(push.dot(right)) + c.turn * level.length() / TOP_SPEED * 0.5;
        self.now.pitch += (pitch - self.now.pitch) * 0.15;
        self.now.roll += (roll - self.now.roll) * 0.15;

        let edge = MAP_HALF - 60.0;
        for axis in [0, 2] {
            if self.now.pos[axis].abs() > edge {
                self.now.pos[axis] = self.now.pos[axis].clamp(-edge, edge);
                self.vel[axis] = 0.0;
            }
        }
        let here = flat(self.now.pos);
        let floor = terrain.height(here) + GEAR;
        if self.now.pos.y <= floor {
            let normal = terrain.normal(here);
            let into = (-self.vel.dot(normal)).max(0.0);
            let along = self.vel + normal * into;
            self.hull -= (into - 5.0).max(0.0) * 7.0 + (along.length() - 9.0).max(0.0) * 0.5;
            self.now.pos.y = floor;
            self.vel = along * 0.8;
            if !lifting && self.vel.length() < 4.0 {
                self.vel = Vec3::ZERO;
                self.phase = Phase::Landed;
            }
        }
    }

    /// Everything the ground crew does while the dropship stands on the pad.
    fn service(&mut self, c: &Controls, tick: u32) {
        if let Some(half) = c.half_tank {
            self.half_tank = half;
        }
        // Stretchers cannot be taken out from under the wounded.
        if let Some(l) = c.loadout.filter(|_| self.aboard == 0) {
            self.loadout = l;
        }
        if tick.is_multiple_of(8) && self.aboard > 0 {
            self.aboard -= 1;
            self.tally.brought_home += 1;
            if self.aboard == 0 {
                let home = self.tally.brought_home;
                self.say(tick, format!("All wounded are off. You have brought {home} home."));
            }
        }
        // The crew swaps pods one at a time.
        let pods = LOADOUTS[self.loadout].pods;
        if tick.is_multiple_of(10) && self.pods != pods {
            self.pods = if self.pods < pods { self.pods + 1 } else { self.pods - 1 };
        }
        let full = if self.half_tank { TANK * 0.5 } else { TANK };
        self.fuel += (full - self.fuel).clamp(-150.0 * TICK_DT, 150.0 * TICK_DT);
        self.hull = (self.hull + 6.0 * TICK_DT).min(100.0);
        self.decoys = FULL_DECOYS;
        self.lifted_here = 0;
    }

    fn drop_falling_pods(&mut self, tick: u32, terrain: &Terrain, board: &RequestBoard, log: &mut CommandLog) {
        for mut p in std::mem::take(&mut self.falling) {
            p.prev = p.pos;
            if p.chute {
                p.vel += (WIND - Vec3::Y * 6.0 - p.vel) * 0.08;
            } else {
                p.vel.y -= G * TICK_DT;
            }
            p.pos += p.vel * TICK_DT;
            let at = flat(p.pos);
            if p.pos.y > terrain.height(at) + 0.7 {
                self.falling.push(p);
                continue;
            }
            if !p.chute && p.vel.length() > 24.0 {
                self.tally.pods_smashed += 1;
                self.say(tick, "That pod hit too hard and broke open. Drop it lower and slower, or from higher up.");
                continue;
            }
            let request = self.request_near(board, RequestKind::Resupply, at, 200.0);
            self.answered.extend(request);
            log.push(tick, Command::DropSupplies { faction: SIDE, at, pallets: 1, request });
            self.tally.pods_landed += 1;
            self.say(
                tick,
                if request.is_some() {
                    "Ammunition is on the ground where they asked for it."
                } else {
                    "The pod landed, but nobody nearby is asking for ammunition."
                },
            );
        }
    }

    /// The player's own request if it is close enough, otherwise the closest one on the board.
    fn request_near(&self, board: &RequestBoard, kind: RequestKind, at: Vec2, within: f32) -> Option<u32> {
        board
            .all
            .iter()
            .filter(|r| r.faction == SIDE && r.kind == kind && r.on_board.is_some())
            .filter(|r| r.state.is_live() && r.in_hand() && r.report.at.distance(at) < within)
            .min_by_key(|r| (Some(r.id) != self.task, r.report.at.distance(at) as u32))
            .map(|r| r.id)
    }

    /// A fresh aircraft on the pad. What the pilot has done so far is kept.
    fn replace(&mut self, tick: u32, terrain: &Terrain) {
        let fresh = Self::at_base(terrain);
        *self = Self {
            pods: LOADOUTS[self.loadout].pods,
            loadout: self.loadout,
            half_tank: self.half_tank,
            falling: std::mem::take(&mut self.falling),
            answered: std::mem::take(&mut self.answered),
            tally: self.tally,
            struck_seen: self.struck_seen,
            boarded_seen: self.boarded_seen,
            ..fresh
        };
        self.say(tick, "A new dropship is ready.");
    }
}

/// Before the sim tick: fly, then tell the sim what happened.
pub fn step(
    tick: Res<Tick>,
    terrain: Res<Terrain>,
    board: Res<RequestBoard>,
    mut ship: ResMut<Ship>,
    mut controls: ResMut<Controls>,
    mut log: ResMut<CommandLog>,
) {
    let t = tick.0;
    let c = controls.clone();
    (controls.drop_pod, controls.decoys, controls.loadout, controls.half_tank) = (false, false, None, None);
    let ship = &mut *ship;

    ship.drop_falling_pods(t, &terrain, &board, &mut log);
    if let Phase::Ejected { until } = ship.phase {
        ship.before = ship.now;
        if t >= until {
            ship.replace(t, &terrain);
        }
        return;
    }

    let was_landed = ship.phase == Phase::Landed;
    ship.fly(&c, &terrain);
    if was_landed && ship.phase == Phase::Flying && ship.lifted_here > 0 {
        let count = std::mem::take(&mut ship.lifted_here);
        if let Some(request) = ship.request_near(&board, RequestKind::Medevac, flat(ship.now.pos), 300.0) {
            ship.answered.push(request);
            log.push(t, Command::ReportLifted { request, count });
        }
    }
    if ship.on_pad() {
        ship.service(&c, t);
    } else if ship.phase == Phase::Landed && ship.aboard < ship.stretchers() && t >= ship.next_casualty {
        ship.next_casualty = t + (SECONDS_PER_CASUALTY * TICK_HZ as f32) as u32;
        log.push(t, Command::LiftWounded { faction: SIDE, at: flat(ship.now.pos), seats: 1, radius: BEARERS });
    }

    if c.drop_pod && ship.pods > 0 && !ship.on_pad() {
        ship.pods -= 1;
        let pos = ship.now.pos - Vec3::Y * 1.2 - ship.forward() * 3.0;
        ship.falling.push(Pod { pos, prev: pos, vel: ship.vel, chute: ship.altitude(&terrain) > FREE_DROP });
    }
    // The sim has to know where the aircraft is before anything can come from it.
    log.push(t, Command::Aircraft { faction: SIDE, pos: ship.now.pos, vel: ship.vel });
    if c.decoys && ship.decoys > 0 && t >= ship.next_decoys && !ship.on_pad() {
        ship.decoys -= 1;
        ship.next_decoys = t + 10;
        log.push(t, Command::Decoys);
    }
    if c.fire && !ship.on_pad() && c.aim != Vec3::ZERO {
        let mut rng = UnitRng::new(0xD00_26, t, 0);
        let shake = Vec3::new(rng.bell(), rng.bell(), rng.bell()) * 0.008;
        let vel = (c.aim + shake).normalize() * 520.0 + ship.vel;
        log.push(t, Command::DoorGun { from: ship.now.pos - Vec3::Y * 0.8, vel });
    }
}

/// After the sim tick: damage, who came aboard, and whether the aircraft is still there.
pub fn settle(
    tick: Res<Tick>,
    air: Res<Aircraft>,
    logistics: Res<Logistics>,
    board: Res<RequestBoard>,
    mut ship: ResMut<Ship>,
    mut log: ResMut<CommandLog>,
) {
    let t = tick.0;
    let ship = &mut *ship;
    let hits = air.struck - ship.struck_seen;
    ship.struck_seen = air.struck;
    let came = logistics.boarded - ship.boarded_seen;
    ship.boarded_seen = logistics.boarded;
    if ship.task.is_some_and(|id| !board.all[id as usize].state.is_live()) {
        ship.task = None;
    }
    if ship.lost() {
        return;
    }
    ship.hull -= hits;
    ship.aboard += came;
    ship.lifted_here += came;
    if came > 0 && ship.aboard == ship.stretchers() {
        ship.say(t, "Every stretcher is full. Get them home.");
    }
    if ship.hull <= 0.0 {
        ship.hull = 0.0;
        ship.tally.ships_lost += 1;
        ship.tally.lost_aboard += ship.aboard;
        log.push(t, Command::AircraftLost { wounded: ship.aboard });
        if let Some(request) = ship.task.take() {
            log.push(t, Command::Claim { request, taken: false });
        }
        let lost = if ship.aboard > 0 { format!(" {} wounded were aboard.", ship.aboard) } else { String::new() };
        ship.say(t, format!("The dropship is lost. You ejected.{lost}"));
        (ship.aboard, ship.lifted_here, ship.pods, ship.vel) = (0, 0, 0, Vec3::ZERO);
        ship.phase = Phase::Ejected { until: t + (SECONDS_TO_NEW_SHIP * TICK_HZ as f32) as u32 };
    }
}

/// Flies to a point at a steady height and lands there. Used by the tests and by `--autopilot`.
pub fn autopilot(ship: &Ship, terrain: &Terrain, goal: Vec2) -> Controls {
    let here = flat(ship.now.pos);
    let to = goal - here;
    let distance = to.length();
    let mut c = Controls::default();
    let altitude = ship.altitude(terrain);
    if distance < 9.0 {
        c.climb = if altitude > 14.0 { -0.8 } else { -0.25 };
        return c;
    }
    let bearing = (-to.y).atan2(to.x);
    let pi = std::f32::consts::PI;
    let off = (bearing - ship.now.yaw + pi).rem_euclid(2.0 * pi) - pi;
    c.turn = (-off * 2.0).clamp(-1.0, 1.0);
    // Climb early enough to clear the ground ahead, and slow down if that takes more than the aircraft has.
    let speed = ship.vel.xz().length().max(10.0);
    let ahead = flat(ship.forward());
    let needed = (0..40)
        .map(|i| i as f32 * 25.0)
        .take_while(|&d| d < distance)
        .map(|d| (terrain.height(here + ahead * d) + 35.0 - ship.now.pos.y) / (d / speed).max(1.0))
        .fold(f32::MIN, f32::max);
    c.climb = if ship.phase == Phase::Landed { 1.0 } else { (needed / 10.0).clamp(-1.0, 1.0) };
    if off.abs() < 0.4 && altitude > 8.0 {
        let brake = if needed > 11.0 { 0.15 } else { 1.0 };
        c.forward = ((distance - 4.0) / 190.0).clamp(0.03, brake);
    }
    c
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use meltline_sim::{
        SimConfig, SimTick,
        hq::{Hq, WarEvent, WarLog},
        requests::RequestState,
        setup,
        tuning::Tuning,
        units::{Faction, UnitState},
        world_hash,
    };

    use super::*;

    fn world(seed: u64, infantry: u32, vehicles: u32) -> World {
        bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut world = World::new();
        setup(&mut world, SimConfig { seed, infantry, vehicles, stress: false }, Tuning::default());
        let ship = Ship::at_base(world.resource::<Terrain>());
        world.insert_resource(ship);
        world.init_resource::<Controls>();
        world.init_resource::<crate::helped::Helped>();
        world.init_resource::<crate::debrief::Sortie>();
        world
    }

    fn tick(world: &mut World, controls: Controls) {
        world.insert_resource(controls);
        world.run_system_once(step).unwrap();
        world.run_schedule(SimTick);
        world.run_system_once(settle).unwrap();
        world.run_system_once(crate::helped::follow).unwrap();
        world.run_system_once(crate::debrief::track).unwrap();
    }

    fn fly_to(world: &mut World, goal: Vec2) -> Controls {
        autopilot(world.resource::<Ship>(), world.resource::<Terrain>(), goal)
    }

    #[test]
    fn flies_out_lands_softly_and_comes_back() {
        let mut world = world(1, 100, 0);
        let goal = Vec2::new(700.0, canyon_center(700.0) + 60.0);
        for goal in [goal, world.resource::<Ship>().base.xz()] {
            for _ in 0..20 {
                tick(&mut world, Controls { climb: 1.0, ..default() });
            }
            let mut ticks = 0;
            while world.resource::<Ship>().phase != Phase::Landed {
                let c = fly_to(&mut world, goal);
                tick(&mut world, c);
                ticks += 1;
                assert!(ticks < 2400, "no landing in two minutes: {:?}", world.resource::<Ship>());
            }
            let ship = world.resource::<Ship>();
            assert!(ship.now.pos.xz().distance(goal) < 15.0);
            assert_eq!(ship.hull, 100.0);
            println!("landed after {:.0} s, fuel {:.0}", ticks as f32 * TICK_DT, ship.fuel);
        }
        assert!(world.resource::<Ship>().on_pad());

        // Landing at base leaves a note about the trip, and the battle goes on.
        let card = &world.resource::<crate::debrief::Sortie>().card.as_ref().unwrap().1;
        assert_eq!(card[0].1, "TRIP 1 IS HOME");
        assert!(card.iter().any(|(_, l)| l.contains("wounded") || l.contains("Nothing")), "{card:?}");
        // H shows the whole summary, stops the battle and writes it down. H again goes back to flying.
        let file = crate::debrief::press_h(&mut world);
        assert!(world.resource::<crate::debrief::Sortie>().shown.is_some());
        assert!(world.resource::<Time<Virtual>>().is_paused());
        assert!(std::fs::read_to_string(&file).unwrap().contains("trips: 1\n"));
        crate::debrief::press_h(&mut world);
        assert!(world.resource::<crate::debrief::Sortie>().shown.is_none());
        assert!(!world.resource::<Time<Virtual>>().is_paused());
        crate::debrief::press_h(&mut world);
        assert_eq!(world.resource::<crate::debrief::Sortie>().looks, 2, "it can be looked at again");
        crate::debrief::press_h(&mut world);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn weight_costs_lift_and_crashing_costs_the_aircraft() {
        let mut world = world(1, 100, 0);
        let mut heavy = Ship::at_base(world.resource::<Terrain>());
        heavy.pods = 8;
        let full = heavy.spare_lift();
        (heavy.pods, heavy.fuel) = (0, 400.0);
        assert!(full > 0.1 && heavy.spare_lift() > full * 2.0, "{full} {}", heavy.spare_lift());

        let mut ship = world.resource_mut::<Ship>();
        ship.now.pos.y += 200.0;
        (ship.phase, ship.fuel) = (Phase::Flying, 0.0);
        for _ in 0..600 {
            tick(&mut world, Controls { climb: 1.0, ..default() });
        }
        assert_eq!(world.resource::<Ship>().tally.ships_lost, 1);
        assert_eq!(world.resource::<Ship>().hull, 100.0, "a new aircraft is waiting");
    }

    struct Outcome {
        dead: u32,
        fell_back: usize,
        line: f32,
        tally: Tally,
        helped: Vec<String>,
        debrief: Vec<crate::debrief::Entry>,
        numbers: String,
        hash: u64,
    }

    /// Plays Blue's side of a whole battle the way a player would: take the top request, load for it, go, come back.
    fn battle(seed: u64, luck: u32, minutes: u32, flying: bool, talk: bool) -> Outcome {
        let mut world = world(seed, 5000, 300);
        // Where the player looks should not matter, but it changes who thinks when, and so who gets lucky.
        let focus = Vec2::new(1700.0 - 500.0 * luck as f32, 70.0 * luck as f32);
        world.resource_mut::<CommandLog>().push(0, Command::SetFocus(focus));
        // AI pilots work for both sides, as they do in the game.
        for faction in 0..2 {
            world.resource_mut::<CommandLog>().push(0, Command::AutoSupport { faction, on: true });
        }
        let mut waited = 0;
        let mut hull = 100.0;
        while world.resource::<Tick>().0 < minutes * 1200 {
            if !flying {
                world.run_schedule(SimTick);
                continue;
            }
            let t = world.resource::<Tick>().0;
            let ship = world.resource::<Ship>();
            let board = world.resource::<RequestBoard>();
            let kind = ship.task.map(|id| board.all[id as usize].kind);
            let mut c;
            let before = ship.phase;
            if ship.on_pad() {
                c = Controls::default();
                if kind.is_none() && ship.aboard == 0 {
                    // Turn and turn about, so both jobs get done.
                    let open = || board.open(SIDE).into_iter().filter(|r| r.state == RequestState::Open);
                    let wanted = if ship.loadout == 2 { RequestKind::Resupply } else { RequestKind::Medevac };
                    let next = open().find(|r| r.kind == wanted).or_else(|| open().next()).map(|r| (r.id, r.kind));
                    if let Some((request, kind)) = next {
                        c.loadout = Some(if kind == RequestKind::Resupply { 0 } else { 2 });
                        world.resource_mut::<Ship>().task = Some(request);
                        world.resource_mut::<CommandLog>().push(t, Command::Claim { request, taken: true });
                    }
                } else {
                    let ready = ship.pods == LOADOUTS[ship.loadout].pods && ship.fuel > TANK * 0.7 && ship.hull > 80.0;
                    c.climb = (ready && ship.aboard == 0) as i32 as f32;
                }
                waited = 0;
            } else {
                let goal = ship.task.map(|id| board.all[id as usize].report.at);
                let full = ship.aboard > 0 && ship.aboard == ship.stretchers();
                let hurt = ship.hull < 45.0;
                match goal.filter(|_| !full && !hurt) {
                    Some(at) if kind == Some(RequestKind::Medevac) => {
                        c = autopilot(ship, world.resource::<Terrain>(), at);
                        if ship.phase == Phase::Landed {
                            waited += 1;
                            c = Controls { climb: (waited > 500) as i32 as f32, ..default() };
                        }
                    }
                    Some(at) if ship.pods > 0 => {
                        c = autopilot(ship, world.resource::<Terrain>(), at);
                        let close = ship.now.pos.xz().distance(at) < 40.0;
                        c.climb = c.climb.max(if close { 0.0 } else { -1.0 });
                        c.drop_pod = close && t % 20 == 0;
                    }
                    _ => c = autopilot(ship, world.resource::<Terrain>(), ship.base.xz()),
                }
                c.decoys = t % 200 == 0 && world.resource::<Aircraft>().missiles_fired > 0;
            }
            tick(&mut world, c);
            let ship = world.resource::<Ship>();
            if talk && (ship.phase != before || (hull - ship.hull) > 20.0 || (ship.message.1 == t && t > 0)) {
                println!(
                    "{:>5.0}s {:?} at ({:.0}, {:.0}) hull {:.0} fuel {:.0} pods {} aboard {} task {:?} {}",
                    t as f32 * TICK_DT, ship.phase, ship.now.pos.x, ship.now.pos.z, ship.hull, ship.fuel, ship.pods, ship.aboard,
                    ship.task, if ship.message.1 == t { ship.message.0.as_str() } else { "" }
                );
                hull = ship.hull;
            }
            hull = hull.max(ship.hull);
        }
        let debrief = |facts: crate::debrief::Facts, s: Res<crate::debrief::Sortie>| facts.report(&s).unwrap_or_default();
        let (debrief, numbers) = world.run_system_once(debrief).unwrap();
        let dead = world
            .query::<(&Faction, &UnitState)>()
            .iter(&world)
            .filter(|(f, s)| f.0 == SIDE && **s == UnitState::Dead)
            .count() as u32;
        let hash = world_hash(&mut world);
        let hq = world.resource::<Hq>();
        let fell_back = world
            .resource::<WarLog>()
            .0
            .iter()
            .filter(|(_, e)| matches!(e, WarEvent::Withdrew { company, .. } if hq.companies[*company as usize].faction == SIDE))
            .count();
        let lines: Vec<f32> = hq.battalions.iter().filter(|b| b.faction == SIDE).map(|b| b.line_x).collect();
        let line = lines.iter().sum::<f32>() / lines.len() as f32;
        let ship = world.resource::<Ship>();
        let helped = world.resource::<crate::helped::Helped>().list.iter().map(|h| crate::helped::describe(h, ship, hq)).collect();
        Outcome { dead, fell_back, line, tally: ship.tally, helped, debrief, numbers, hash }
    }

    /// Slow. Run by name with `--ignored --nocapture` after changing how the battle or the aircraft works.
    #[test]
    #[ignore]
    fn one_pilot_on_several_seeds() {
        for (seed, luck) in (1..=3).flat_map(|s| (0..4).map(move |l| (s, l))) {
            for flying in [false, true] {
                let o = battle(seed, luck, 20, flying, false);
                println!("seed {seed} luck {luck} flying {flying}: {} dead, {} withdrawals, line {:.0}, {:?}", o.dead, o.fell_back, o.line, o.tally);
            }
        }
    }

    /// The gate: a sortie plays from start to finish and the battle is different for it.
    #[test]
    fn one_pilot_changes_the_battle() {
        let alone = battle(1, 0, 20, false, false);
        let helped = battle(1, 0, 20, true, true);
        let again = battle(1, 0, 20, true, false);
        println!("nobody flying: {} dead, {} withdrawals, line {:.0}", alone.dead, alone.fell_back, alone.line);
        println!("one pilot: {} dead, {} withdrawals, line {:.0}, {:?}", helped.dead, helped.fell_back, helped.line, helped.tally);
        helped.helped.iter().for_each(|h| println!("    {h}"));
        helped.debrief.iter().for_each(|(tone, text)| println!("  {tone:?}: {text}"));
        println!("{}", helped.numbers);
        // The pilot lifts off at once, so the debrief has to agree with the running totals.
        assert!(helped.numbers.contains(&format!("wounded brought home: {}\n", helped.tally.brought_home)));
        assert!(helped.numbers.contains(&format!("pods landed: {}\n", helped.tally.pods_landed)));
        assert!(helped.debrief.iter().any(|(_, l)| l.contains("wounded lifted out")));
        assert!(alone.debrief.is_empty());
        assert!(helped.tally.brought_home > 20);
        assert!(helped.dead < alone.dead);
        assert!(!helped.helped.is_empty());
        assert_eq!(helped.hash, again.hash, "flying the same way gives the same war");
    }
}
