//! Company and battalion commanders. Both use utility AI: score a handful of options against the situation, take the
//! best, and record why. Orders go down and requests go up as messages that arrive late.
//!
//! Brigade does not exist yet. A fixed intent per battalion (push or hold) stands in for it.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use glam::Vec2;

use crate::{
    Battle, SimConfig, TICK_HZ, Tick,
    flow::FlowCache,
    requests::{Report, RequestBoard, RequestKind, RequestState, Threat},
    rng::UnitRng,
    terrain::MAP_HALF,
    tuning::Tuning,
    units::{NO_TARGET, UnitKind},
};

pub const COMPANIES_PER_BATTALION: u32 = 5;
pub const SQUADS_PER_COMPANY: u32 = 10;
/// The first three companies of a battalion start in the line, the other two behind it.
const IN_LINE: usize = 3;
const FRONTAGE: f32 = 3600.0;
const RESERVE_DEPTH: f32 = 260.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrderKind {
    Attack,
    Hold,
    Withdraw,
}

#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub kind: OrderKind,
    pub goal: Vec2,
}

/// What squads act on: an order that has finished travelling, with its flow fields ready.
#[derive(Clone, Copy, Debug)]
pub struct StandingOrder {
    pub kind: OrderKind,
    pub goal: Vec2,
    pub infantry_field: u32,
    pub vehicle_field: u32,
}

/// The situation as the company commander sees it, refreshed once a second.
#[derive(Clone, Copy, Debug, Default)]
pub struct Situation {
    pub centre: Vec2,
    /// Fit to fight, as a share of the full company.
    pub strength: f32,
    pub fit: u32,
    /// Average share of a full load. Counts only those fit to fight.
    pub ammo: f32,
    pub wounded: u32,
    pub wounded_at: Vec2,
    pub dead: u32,
    pub evacuated: u32,
    pub shock: f32,
    pub in_contact: f32,
    /// Fighting power close by, vehicles counting for more than soldiers.
    pub friends: f32,
    pub enemies: f32,
    pub morale: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Decision {
    pub tick: u32,
    pub kind: OrderKind,
    /// Attack, hold, withdraw.
    pub scores: [f32; 3],
    pub reason: &'static str,
}

pub struct Company {
    pub faction: u8,
    pub battalion: u32,
    /// 0 to 4, shown as A to E.
    pub letter: u8,
    /// Unit ids, infantry then vehicles.
    pub members: Vec<u32>,
    pub standing: StandingOrder,
    /// The last order to arrive from battalion.
    pub tasking: Order,
    pub now: Situation,
    pub last: Decision,
    /// Set while the company has pulled out on its own initiative, until it is fit to go back.
    pub spent: bool,
    pub wiped_out: bool,
    pending: bool,
}

pub struct Battalion {
    pub faction: u8,
    pub number: u32,
    pub companies: std::ops::Range<u32>,
    pub pushes: bool,
    pub centre_z: f32,
    pub width: f32,
    /// How far forward the line is, on the X axis.
    pub line_x: f32,
    /// Company index holding each place: three in the line, then the reserves.
    pub places: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
pub enum Message {
    /// Battalion to company.
    Tasking { company: u32, order: Order },
    /// Company to its squads.
    Execute { company: u32, order: StandingOrder },
    RequestAtBattalion { id: u32 },
    RequestOnBoard { id: u32 },
    /// The company corrects a request it already sent.
    Amended { id: u32, report: Report },
    FlightArrives { id: u32 },
}

/// Everything in transit, by arrival tick and then by the order it was sent.
#[derive(Resource, Default)]
pub struct Mailbox {
    queue: BTreeMap<(u32, u32), Message>,
    sent: u32,
}

impl Mailbox {
    pub fn send(&mut self, arrives: u32, message: Message) {
        self.queue.insert((arrives, self.sent), message);
        self.sent += 1;
    }

    fn pop_due(&mut self, tick: u32) -> Option<Message> {
        let entry = self.queue.first_entry()?;
        (entry.key().0 <= tick).then(|| entry.remove())
    }
}

pub fn ticks(seconds: f32) -> u32 {
    (seconds * TICK_HZ as f32) as u32
}

/// One hop along the chain of command, in ticks.
pub fn hop(seed: u64, tick: u32, salt: u32, range: (f32, f32)) -> u32 {
    ticks(UnitRng::new(seed ^ 0xC0_44A4D, tick, salt).range(range.0, range.1))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum WarEvent {
    Requested { id: u32 },
    OnBoard { id: u32 },
    Delivered { id: u32, amount: u32 },
    /// Help arrived and found nobody: the request had gone stale.
    Missed { id: u32 },
    Closed { id: u32 },
    /// The wounded died before anyone came.
    TooLate { id: u32 },
    /// A newer report replaced the one on the board.
    Amended { id: u32 },
    Withdrew { company: u32, reason: &'static str },
    Returned { company: u32 },
    WipedOut { company: u32 },
    LineMoved { battalion: u32, to: f32 },
}

#[derive(Resource, Default)]
pub struct WarLog(pub Vec<(u32, WarEvent)>);

#[derive(Resource, Default)]
pub struct Hq {
    pub companies: Vec<Company>,
    pub battalions: Vec<Battalion>,
}

impl Hq {
    /// "B Company, 3rd Battalion"
    pub fn name(&self, company: u32) -> String {
        let c = &self.companies[company as usize];
        let n = self.battalions[c.battalion as usize].number;
        let suffix = ["th", "st", "nd", "rd"].get(n as usize).unwrap_or(&"th");
        format!("{} Company, {n}{suffix} Battalion", (b'A' + c.letter) as char)
    }
}

impl Battalion {
    fn back(&self) -> f32 {
        if self.faction == 0 { -1.0 } else { 1.0 }
    }

    fn place(&self, i: usize) -> Vec2 {
        let (x, across) = if i < IN_LINE {
            (self.line_x, (i as f32 + 0.5) / IN_LINE as f32 - 0.5)
        } else {
            (self.line_x + self.back() * RESERVE_DEPTH, (i - IN_LINE) as f32 * 0.4 - 0.2)
        };
        let edge = MAP_HALF - 120.0;
        Vec2::new(x.clamp(-edge, edge), self.centre_z + across * self.width)
    }
}

/// Where a squad or platoon stands relative to its company's goal. `back` is the direction of its own rear.
pub fn formation(index: u32, vehicle: bool, back: f32) -> Vec2 {
    if vehicle {
        Vec2::new(back * 75.0, index as f32 * 90.0 - 45.0)
    } else {
        Vec2::new(back * (index / 5) as f32 * 35.0, ((index % 5) as f32 - 2.0) * 44.0)
    }
}

/// Lays out companies and battalions, and gives each its starting order. Returns nothing for squads to do yet.
pub fn form_up(flow: &mut FlowCache, squads_per_side: u32) -> Hq {
    let mut hq = Hq::default();
    let per_side = squads_per_side.div_ceil(SQUADS_PER_COMPANY).max(1);
    let battalions = per_side.div_ceil(COMPANIES_PER_BATTALION);
    let width = FRONTAGE / battalions as f32;
    for faction in 0..2u8 {
        for b in 0..battalions {
            let first = faction as u32 * per_side + b * COMPANIES_PER_BATTALION;
            let count = COMPANIES_PER_BATTALION.min(per_side - b * COMPANIES_PER_BATTALION);
            let battalion = Battalion {
                faction,
                number: b + 1,
                companies: first..first + count,
                // Alternate, so most pushes run into a battalion that is holding.
                pushes: b % 2 == faction as u32,
                centre_z: (b as f32 + 0.5) * width - FRONTAGE * 0.5,
                width,
                line_x: if faction == 0 { -330.0 } else { 330.0 },
                places: (first..first + count).collect(),
            };
            for i in 0..count {
                let goal = battalion.place(i as usize);
                let order = Order { kind: OrderKind::Hold, goal };
                let standing = StandingOrder {
                    kind: order.kind,
                    goal,
                    infantry_field: flow.request(goal, false),
                    vehicle_field: flow.request(goal, true),
                };
                flow.finish(standing.infantry_field);
                flow.finish(standing.vehicle_field);
                hq.companies.push(Company {
                    faction,
                    battalion: hq.battalions.len() as u32,
                    letter: i as u8,
                    members: Vec::new(),
                    standing,
                    tasking: order,
                    now: Situation::default(),
                    last: Decision { tick: 0, kind: OrderKind::Hold, scores: [0.0; 3], reason: "in position" },
                    spent: false,
                    wiped_out: false,
                    pending: false,
                });
            }
            hq.battalions.push(battalion);
        }
    }
    hq
}

/// Delivers messages whose delay is up.
pub fn deliver(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut mail: ResMut<Mailbox>,
    mut hq: ResMut<Hq>,
    mut flow: ResMut<FlowCache>,
    mut board: ResMut<RequestBoard>,
    mut log: ResMut<WarLog>,
) {
    while let Some(message) = mail.pop_due(tick.0) {
        match message {
            Message::Tasking { company, order } => hq.companies[company as usize].tasking = order,
            Message::Execute { company, order } => {
                flow.finish(order.infantry_field);
                flow.finish(order.vehicle_field);
                let c = &mut hq.companies[company as usize];
                c.standing = order;
                c.pending = false;
            }
            Message::RequestAtBattalion { id } => {
                let r = &mut board.all[id as usize];
                if r.state == RequestState::AtCompany {
                    r.state = RequestState::AtBattalion;
                    // Battalion passes urgent requests on faster.
                    let (a, b) = tuning.board_delay;
                    let haste = 1.0 - 0.5 * r.report.urgency;
                    let wait = hop(config.seed, tick.0, id ^ 0x8000_0000, (a * haste, b * haste));
                    mail.send(tick.0 + wait, Message::RequestOnBoard { id });
                }
            }
            Message::RequestOnBoard { id } => {
                let r = &mut board.all[id as usize];
                if r.state == RequestState::AtBattalion {
                    r.state = RequestState::Open;
                    r.on_board = Some(tick.0);
                    log.0.push((tick.0, WarEvent::OnBoard { id }));
                }
            }
            Message::Amended { id, report } => {
                let r = &mut board.all[id as usize];
                if r.state.is_live() && r.in_hand() {
                    r.report = report;
                    log.0.push((tick.0, WarEvent::Amended { id }));
                }
            }
            Message::FlightArrives { id } => board.arrivals.push(id),
        }
    }
}

/// Refreshes every company's view of itself, once a second, a twentieth of the companies at a time.
pub fn assess(
    tick: Res<Tick>,
    tuning: Res<Tuning>,
    battle: Res<Battle>,
    board: Res<RequestBoard>,
    mut hq: ResMut<Hq>,
) {
    for (i, c) in hq.companies.iter_mut().enumerate() {
        if c.wiped_out || !(tick.0 + i as u32).is_multiple_of(20) && tick.0 != 0 {
            continue;
        }
        let mut s = Situation::default();
        let (mut sum, mut wounded_sum, mut contact, mut unit_count) = (Vec2::ZERO, Vec2::ZERO, 0, 0u32);
        for &m in &c.members {
            let m = m as usize;
            let p = Vec2::new(battle.pos[m].x, battle.pos[m].z);
            unit_count += 1;
            if battle.alive[m] {
                s.fit += 1;
                sum += p;
                s.ammo += battle.ammo[m];
                s.shock += battle.suppression[m];
                contact += (battle.target[m] != NO_TARGET) as u32;
            } else if battle.wounded[m] {
                s.wounded += 1;
                wounded_sum += p;
            } else if battle.evacuated[m] {
                s.evacuated += 1;
            } else {
                s.dead += 1;
            }
        }
        let fit = s.fit.max(1) as f32;
        s.centre = if s.fit > 0 { sum / fit } else { c.now.centre };
        s.strength = s.fit as f32 / unit_count.max(1) as f32;
        s.ammo /= fit;
        s.shock /= fit;
        s.in_contact = contact as f32 / fit;
        s.wounded_at = if s.wounded > 0 { wounded_sum / s.wounded as f32 } else { s.centre };
        let reach = Vec2::splat(420.0);
        let power = |f: u8| {
            let mut total = 0.0;
            battle.side(f).for_each_in_box(s.centre - reach, s.centre + reach, |e| {
                total += match battle.kind[e.id as usize] {
                    UnitKind::Tank => 8.0,
                    UnitKind::Carrier => 4.0,
                    _ => 1.0,
                };
            });
            total
        };
        s.friends = power(c.faction);
        s.enemies = power(1 - c.faction);
        // Seeing your wounded left lying there costs more than the loss itself.
        let lying = s.wounded as f32 / unit_count.max(1) as f32;
        let losses = 1.0 - s.strength;
        // Help that came is remembered for a while.
        let last = board.all.iter().filter(|r| r.company == i as u32 && r.state == RequestState::Delivered).filter_map(|r| r.closed).max();
        let relief = last.map_or(0.0, |t| 1.0 - ramp((tick.0 - t) as f32, 0.0, ticks(tuning.relief_seconds) as f32));
        s.morale = (1.0 - 0.8 * losses - 0.8 * lying - 0.2 * s.shock - if s.ammo < 0.15 { 0.2 } else { 0.0 }
            + tuning.relief_morale * relief)
            .clamp(0.0, 1.0);
        c.now = s;
    }
}

/// 0 at or below `lo`, 1 at or above `hi`.
fn ramp(x: f32, lo: f32, hi: f32) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Company commanders think every five seconds, staggered.
pub fn company_command(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut hq: ResMut<Hq>,
    mut flow: ResMut<FlowCache>,
    mut mail: ResMut<Mailbox>,
    mut board: ResMut<RequestBoard>,
    mut log: ResMut<WarLog>,
) {
    for (i, c) in hq.companies.iter_mut().enumerate() {
        let i = i as u32;
        if c.wiped_out || tick.0 < 20 || !(tick.0 + i * 7).is_multiple_of(100) {
            continue;
        }
        let s = c.now;
        if s.fit < 5 {
            c.wiped_out = true;
            log.0.push((tick.0, WarEvent::WipedOut { company: i }));
            board.abandon(tick.0, i, &mut log);
            continue;
        }

        // Ask for help first: what a company needs does not depend on what it decides to do next.
        let threat = match s.enemies {
            e if e < 8.0 => Threat::Low,
            e if e < s.friends * 0.7 => Threat::Medium,
            _ => Threat::High,
        };
        if s.ammo < tuning.resupply_below {
            let urgency = (1.0 - ramp(s.ammo, 0.05, tuning.resupply_below)) * 0.7 + 0.3 * ramp(s.in_contact, 0.1, 0.5);
            let pallets = ((1.0 - s.ammo) * s.fit as f32 / tuning.soldiers_per_pallet).ceil() as u32;
            let report = Report { at: s.centre, amount: pallets, urgency, threat };
            board.ask(tick.0, i, c.faction, RequestKind::Resupply, report, s.evacuated, &mut log);
        }
        if s.wounded >= tuning.medevac_from {
            let urgency = 0.35 + 0.65 * ramp(s.wounded as f32, tuning.medevac_from as f32, 25.0);
            let report = Report { at: s.wounded_at, amount: s.wounded, urgency, threat };
            board.ask(tick.0, i, c.faction, RequestKind::Medevac, report, s.evacuated, &mut log);
        }
        board.send_new(tick.0, i, |id| {
            let wait = hop(config.seed, tick.0, id, tuning.battalion_delay);
            mail.send(tick.0 + wait, Message::RequestAtBattalion { id });
        });
        for (id, report) in board.corrections.drain(..) {
            let wait = hop(config.seed, tick.0, id ^ 0x0800_0000, tuning.battalion_delay);
            mail.send(tick.0 + wait, Message::Amended { id, report });
        }

        if c.pending {
            continue;
        }
        // Choose between carrying out the battalion's order, staying put and pulling back.
        let odds = s.friends / (s.friends + s.enemies).max(1.0);
        let ordered = c.tasking.kind;
        let attack = if ordered == OrderKind::Attack { 0.75 } else { 0.1 }
            * ramp(s.ammo, 0.15, 0.4)
            * ramp(s.strength, 0.3, 0.6)
            * (0.5 + 0.5 * ramp(odds, 0.3, 0.55))
            * ramp(s.morale, 0.25, 0.5);
        let hold = 0.45 * (0.5 + 0.5 * ramp(s.morale, 0.2, 0.5));
        let pressed = ramp(s.enemies, 5.0, 40.0);
        let reasons = [
            ((1.0 - ramp(s.ammo, 0.08, 0.2)) * (0.4 + 0.6 * pressed), "out of ammunition"),
            ((1.0 - ramp(s.morale, 0.2, 0.42)) * (0.4 + 0.6 * pressed), "morale broken by losses"),
            ((1.0 - ramp(odds, 0.15, 0.32)) * pressed * 0.8, "outnumbered"),
        ];
        let worst = reasons.iter().fold((0.0, ""), |a, b| if b.0 > a.0 { *b } else { a });
        let withdraw = if ordered == OrderKind::Withdraw { 0.8f32 } else { 0.0 }.max(worst.0);
        let scores = [attack, hold, withdraw];

        if c.spent {
            // Stay back until the company is worth sending forward again.
            if s.ammo > 0.6 && s.morale > 0.45 && s.strength > 0.45 {
                c.spent = false;
                log.0.push((tick.0, WarEvent::Returned { company: i }));
            }
            continue;
        }

        let back = if c.faction == 0 { -1.0 } else { 1.0 };
        let (order, reason) = if withdraw > hold.max(attack) {
            if ordered == OrderKind::Withdraw && worst.0 < 0.5 {
                (c.tasking, "ordered back")
            } else {
                c.spent = true;
                log.0.push((tick.0, WarEvent::Withdrew { company: i, reason: worst.1 }));
                let x = (s.centre.x + back * tuning.withdraw_distance).clamp(-MAP_HALF + 150.0, MAP_HALF - 150.0);
                (Order { kind: OrderKind::Withdraw, goal: Vec2::new(x, s.centre.y) }, worst.1)
            }
        } else if attack > hold {
            (c.tasking, "ordered to attack")
        } else if ordered == OrderKind::Attack {
            (Order { kind: OrderKind::Hold, goal: s.centre }, "not strong enough to attack")
        } else {
            (Order { kind: OrderKind::Hold, goal: c.tasking.goal }, "holding")
        };
        c.last = Decision { tick: tick.0, kind: order.kind, scores, reason };
        if order.kind != c.standing.kind || order.goal.distance(c.standing.goal) > 60.0 {
            let order = StandingOrder {
                kind: order.kind,
                goal: order.goal,
                infantry_field: flow.request(order.goal, false),
                vehicle_field: flow.request(order.goal, true),
            };
            c.pending = true;
            let wait = hop(config.seed, tick.0, i ^ 0x4000_0000, tuning.squad_delay).max(2);
            mail.send(tick.0 + wait, Message::Execute { company: i, order });
        }
    }
}

/// Battalion commanders think every 20 seconds: swap spent companies for reserves, then move the line or keep it.
pub fn battalion_command(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    mut hq: ResMut<Hq>,
    mut mail: ResMut<Mailbox>,
    mut log: ResMut<WarLog>,
) {
    let Hq { companies, battalions } = &mut *hq;
    for (n, b) in battalions.iter_mut().enumerate() {
        if tick.0 < 20 || !(tick.0 + n as u32 * 37).is_multiple_of(400) {
            continue;
        }
        let fit = |c: u32| !companies[c as usize].spent && !companies[c as usize].wiped_out;
        for front in 0..IN_LINE.min(b.places.len()) {
            if !fit(b.places[front])
                && let Some(reserve) = (IN_LINE..b.places.len()).find(|&r| fit(b.places[r]))
            {
                b.places.swap(front, reserve);
            }
        }
        let line = &b.places[..IN_LINE.min(b.places.len())];
        let ready = line.iter().filter(|&&c| fit(c)).count() as f32 / line.len().max(1) as f32;
        let mean = |f: fn(&Situation) -> f32| {
            line.iter().map(|&c| f(&companies[c as usize].now)).sum::<f32>() / line.len().max(1) as f32
        };
        let (friends, enemies) = (mean(|s| s.friends), mean(|s| s.enemies));
        let odds = friends / (friends + enemies).max(1.0);
        let ammo = mean(|s| s.ammo);
        // Do not order the next bound until most of the line has caught up with the last one.
        let caught_up = line
            .iter()
            .filter(|&&c| fit(c))
            .all(|&c| (companies[c as usize].now.centre.x - b.line_x) * b.back() < 130.0);
        let unopposed = 1.0 - ramp(enemies, 3.0, 25.0);

        let push = if b.pushes { 0.65 } else { 0.25 + 0.35 * unopposed }
            * ready
            * ramp(ammo, 0.2, 0.5)
            * (0.4 + 0.6 * ramp(odds, 0.35, 0.6))
            * if caught_up { 1.0 } else { 0.0 };
        let hold = 0.4;
        let pull_back = (1.0 - ready) * 0.7 * ramp(enemies, 5.0, 40.0);

        let kind = if pull_back > push.max(hold) {
            b.line_x += b.back() * 160.0;
            OrderKind::Withdraw
        } else if push > hold {
            b.line_x -= b.back() * 110.0;
            OrderKind::Attack
        } else {
            OrderKind::Hold
        };
        b.line_x = b.line_x.clamp(-MAP_HALF + 400.0, MAP_HALF - 400.0);
        if kind != OrderKind::Hold {
            log.0.push((tick.0, WarEvent::LineMoved { battalion: n as u32, to: b.line_x }));
        }
        for (i, &c) in b.places.iter().enumerate() {
            let goal = b.place(i);
            // A standing attack order stays an attack while the line is still short of it.
            let was = companies[c as usize].tasking;
            let kind = if kind == OrderKind::Hold && was.kind == OrderKind::Attack && was.goal.distance(goal) < 1.0 {
                OrderKind::Attack
            } else if i >= IN_LINE && kind == OrderKind::Attack {
                OrderKind::Hold
            } else {
                kind
            };
            if kind != was.kind || goal.distance(was.goal) > 1.0 {
                let wait = hop(config.seed, tick.0, c ^ 0x2000_0000, tuning.company_delay);
                mail.send(tick.0 + wait, Message::Tasking { company: c, order: Order { kind, goal } });
            }
        }
    }
}

