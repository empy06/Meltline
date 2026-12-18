//! The request board. A request is written by a company commander, climbs two hops, and arrives describing a situation
//! that may have changed. It is answered by putting supplies on the ground, or seats beside the wounded, at the place
//! it names, which is not always where the company is by then.

use bevy_ecs::prelude::*;
use glam::Vec2;

use crate::{
    SimConfig, Tick,
    hq::{Hq, Mailbox, Message, WarEvent, WarLog, hop, ticks},
    tuning::Tuning,
    units::{Faction, Motion, UnitState, Weapon},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RequestKind {
    /// Ammunition only.
    Resupply,
    Medevac,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Threat {
    Low,
    Medium,
    High,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RequestState {
    AtCompany,
    AtBattalion,
    /// On the board, waiting for a pilot.
    Open,
    /// A flight is on its way.
    Assigned,
    Delivered,
    /// Help came to the place named, and nobody was there to use it.
    Missed,
    /// No longer needed, or nobody left to need it.
    Closed,
    /// The wounded died waiting.
    TooLate,
}

impl RequestState {
    pub fn is_live(self) -> bool {
        matches!(self, Self::AtCompany | Self::AtBattalion | Self::Open | Self::Assigned)
    }
}

/// What a company says about its trouble. True when written, and only then.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Report {
    pub at: Vec2,
    /// Pallets, or wounded.
    pub amount: u32,
    /// 0 to 1.
    pub urgency: f32,
    pub threat: Threat,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub id: u32,
    pub kind: RequestKind,
    pub faction: u8,
    pub company: u32,
    pub report: Report,
    pub written: u32,
    /// The last thing the company sent about this, which may still be on its way.
    sent: (u32, Report),
    /// The player has taken it, so AI pilots leave it alone.
    pub by_player: bool,
    evacuated_before: u32,
    pub on_board: Option<u32>,
    pub closed: Option<u32>,
    pub state: RequestState,
}

impl Request {
    /// Can still be corrected or closed. Once an AI flight has left, it goes where it was told.
    pub fn in_hand(&self) -> bool {
        self.state != RequestState::Assigned || self.by_player
    }
}

/// An AI pilot's trip. Nothing in the sim depends on where the aircraft is, so this is only for showing it.
#[derive(Clone, Copy, Debug)]
pub struct Flight {
    pub faction: u8,
    pub kind: RequestKind,
    pub to: Vec2,
    pub left: u32,
    pub arrives: u32,
}

#[derive(Resource, Default)]
pub struct RequestBoard {
    pub flights: Vec<Flight>,
    /// Indexed by request id.
    pub all: Vec<Request>,
    /// Flights that landed this tick.
    pub arrivals: Vec<u32>,
    unsent: Vec<u32>,
    pub corrections: Vec<(u32, Report)>,
    /// Ticks at which each side's busy pilots are free again.
    busy: [Vec<u32>; 2],
}

impl RequestBoard {
    /// Writes a request, or corrects the one this company already has in the system if things have changed enough.
    #[allow(clippy::too_many_arguments)]
    pub fn ask(
        &mut self,
        tick: u32,
        company: u32,
        faction: u8,
        kind: RequestKind,
        report: Report,
        evacuated: u32,
        log: &mut WarLog,
    ) {
        if let Some(r) = self.all.iter_mut().rev().find(|r| r.company == company && r.kind == kind && r.state.is_live()) {
            let (when, last) = r.sent;
            let changed = report.urgency - last.urgency > 0.2 || report.at.distance(last.at) > 100.0;
            if changed && tick - when > ticks(60.0) && r.in_hand() {
                r.sent = (tick, report);
                self.corrections.push((r.id, report));
            }
            return;
        }
        let id = self.all.len() as u32;
        let state = RequestState::AtCompany;
        self.all.push(Request {
            id,
            kind,
            faction,
            company,
            report,
            written: tick,
            sent: (tick, report),
            by_player: false,
            evacuated_before: evacuated,
            on_board: None,
            closed: None,
            state,
        });
        self.unsent.push(id);
        log.0.push((tick, WarEvent::Requested { id }));
    }

    pub fn send_new(&mut self, _tick: u32, _company: u32, send: impl FnMut(u32)) {
        self.unsent.drain(..).for_each(send);
    }

    /// The company is gone: nobody is waiting any more.
    pub fn abandon(&mut self, tick: u32, company: u32, log: &mut WarLog) {
        for r in self.all.iter_mut().filter(|r| r.company == company && r.state.is_live()) {
            r.state = RequestState::Closed;
            r.closed = Some(tick);
            log.0.push((tick, WarEvent::Closed { id: r.id }));
        }
    }

    /// What a pilot of this side sees, most pressing first. Time spent waiting counts as well as urgency.
    pub fn open(&self, faction: u8) -> Vec<&Request> {
        let mut v: Vec<&Request> = self
            .all
            .iter()
            .filter(|r| r.faction == faction && matches!(r.state, RequestState::Open | RequestState::Assigned))
            .collect();
        // Four minutes on the board weigh as much as the difference between calm and desperate.
        let weight = |r: &Request| r.report.urgency - r.on_board.unwrap_or(0) as f32 / ticks(240.0) as f32;
        v.sort_by(|a, b| weight(b).total_cmp(&weight(a)).then(a.id.cmp(&b.id)));
        v
    }

    pub fn free_pilots(&self, faction: u8, tick: u32, total: u32) -> u32 {
        total.saturating_sub(self.busy[faction as usize].iter().filter(|&&t| t > tick).count() as u32)
    }

    /// The player takes a request, or gives it back.
    pub fn claim(&mut self, id: u32, taken: bool) {
        if let Some(r) = self.all.get_mut(id as usize) {
            match r.state {
                RequestState::Open if taken => (r.state, r.by_player) = (RequestState::Assigned, true),
                RequestState::Assigned if !taken && r.by_player => (r.state, r.by_player) = (RequestState::Open, false),
                _ => {}
            }
        }
    }

    /// The player reports how many wounded they took off.
    pub fn lifted(&mut self, id: u32, count: u32, tick: u32, log: &mut WarLog) {
        if let Some(r) = self.all.get_mut(id as usize).filter(|r| r.state.is_live() && count > 0) {
            r.state = RequestState::Delivered;
            r.closed = Some(tick);
            log.0.push((tick, WarEvent::Delivered { id, amount: count }));
        }
    }

    /// Sends an AI pilot. Returns false if the request is not open or no pilot is free.
    pub fn dispatch(&mut self, id: u32, tick: u32, config: &SimConfig, tuning: &Tuning, mail: &mut Mailbox) -> bool {
        let Some(r) = self.all.get(id as usize).filter(|r| r.state == RequestState::Open) else { return false };
        let (side, kind, to) = (r.faction as usize, r.kind, r.report.at);
        if self.free_pilots(r.faction, tick, tuning.pilots) == 0 {
            return false;
        }
        self.busy[side].retain(|&t| t > tick);
        let flight = hop(config.seed, tick, id ^ 0x1000_0000, tuning.flight_seconds);
        self.busy[side].push(tick + flight + ticks(tuning.turnaround_seconds));
        self.flights.push(Flight { faction: side as u8, kind, to, left: tick, arrives: tick + flight });
        self.all[id as usize].state = RequestState::Assigned;
        mail.send(tick + flight, Message::FlightArrives { id });
        true
    }
}

/// Who answers requests without a player.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct AutoSupport(pub [bool; 2]);

/// Closes requests that sorted themselves out, and lets AI pilots take the most urgent ones.
pub fn manage(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    tuning: Res<Tuning>,
    auto: Res<AutoSupport>,
    hq: Res<Hq>,
    mut board: ResMut<RequestBoard>,
    mut mail: ResMut<Mailbox>,
    mut log: ResMut<WarLog>,
) {
    if !tick.0.is_multiple_of(20) {
        return;
    }
    for r in board.all.iter_mut().filter(|r| r.state.is_live() && r.in_hand()) {
        let s = &hq.companies[r.company as usize].now;
        let settled = match r.kind {
            RequestKind::Resupply => s.ammo > 0.75,
            RequestKind::Medevac => s.wounded == 0,
        };
        if settled {
            let died = r.kind == RequestKind::Medevac && s.evacuated == r.evacuated_before;
            let (state, event) = if died {
                (RequestState::TooLate, WarEvent::TooLate { id: r.id })
            } else {
                (RequestState::Closed, WarEvent::Closed { id: r.id })
            };
            r.state = state;
            r.closed = Some(tick.0);
            log.0.push((tick.0, event));
        }
    }
    let home = ticks(tuning.turnaround_seconds);
    board.flights.retain(|f| f.arrives + home > tick.0);
    for side in 0..2u8 {
        if !auto.0[side as usize] {
            continue;
        }
        let waiting: Vec<u32> =
            board.open(side).iter().filter(|r| r.state == RequestState::Open).map(|r| r.id).collect();
        for id in waiting {
            if !board.dispatch(id, tick.0, &config, &tuning, &mut mail) {
                break;
            }
        }
    }
}

/// Ammunition lying on the ground until someone nearby uses it up.
#[derive(Clone, Copy, Debug)]
pub struct Cache {
    pub at: Vec2,
    pub faction: u8,
    /// Full soldier loads left.
    pub loads: f32,
    pub request: Option<u32>,
    pub used: f32,
    pub dropped: u32,
}

/// Things the outside world has put down this tick, by command or by AI flight.
#[derive(Clone, Copy, Debug)]
pub enum Delivery {
    Supplies { faction: u8, at: Vec2, pallets: u32, request: Option<u32> },
    Seats { faction: u8, at: Vec2, seats: u32, radius: f32, request: Option<u32> },
}

#[derive(Resource, Default)]
pub struct Logistics {
    pub incoming: Vec<Delivery>,
    pub caches: Vec<Cache>,
    pub evacuated: [u32; 2],
    /// Wounded the player's aircraft has taken aboard since the war began.
    pub boarded: u32,
    /// Wounded who died when it went down.
    pub lost_aboard: u32,
    pub loads_used: [f32; 2],
}

/// Lands flights, loads the wounded and hands out ammunition. Serial, in unit-id order.
#[allow(clippy::type_complexity)]
pub fn supply(
    tick: Res<Tick>,
    tuning: Res<Tuning>,
    mut board: ResMut<RequestBoard>,
    mut logistics: ResMut<Logistics>,
    mut log: ResMut<WarLog>,
    mut units: Query<(&Faction, &Motion, &mut UnitState, &mut Weapon, &crate::units::UnitKind)>,
) {
    for id in std::mem::take(&mut board.arrivals) {
        let r = &board.all[id as usize];
        let (faction, at, request) = (r.faction, r.report.at, Some(id));
        logistics.incoming.push(match r.kind {
            RequestKind::Resupply => {
                Delivery::Supplies { faction, at, pallets: tuning.pallets_per_flight, request }
            }
            RequestKind::Medevac => {
                Delivery::Seats { faction, at, seats: tuning.seats_per_flight, radius: tuning.pickup_radius, request }
            },
        });
    }
    let mut settle = |request: Option<u32>, amount: u32| {
        let Some(id) = request else { return };
        let r = &mut board.all[id as usize];
        if r.state.is_live() {
            r.state = if amount > 0 { RequestState::Delivered } else { RequestState::Missed };
            r.closed = Some(tick.0);
            log.0.push((tick.0, if amount > 0 { WarEvent::Delivered { id, amount } } else { WarEvent::Missed { id } }));
        }
    };

    let reach2 = tuning.pickup_radius * tuning.pickup_radius;
    for delivery in std::mem::take(&mut logistics.incoming) {
        match delivery {
            Delivery::Supplies { faction, at, pallets, request } => logistics.caches.push(Cache {
                at,
                faction,
                loads: pallets as f32 * tuning.soldiers_per_pallet,
                request,
                used: 0.0,
                dropped: tick.0,
            }),
            Delivery::Seats { faction, at, seats, radius, request } => {
                let mut lifted = 0;
                for (f, m, mut state, _, _) in &mut units {
                    if lifted == seats {
                        break;
                    }
                    let near = Vec2::new(m.pos.x, m.pos.z).distance_squared(at) < radius * radius;
                    if f.0 == faction && *state == UnitState::Wounded && near {
                        *state = UnitState::Evacuated;
                        lifted += 1;
                    }
                }
                logistics.evacuated[faction as usize] += lifted;
                if request.is_none() {
                    logistics.boarded += lifted;
                }
                settle(request, lifted);
            }
        }
    }

    if !tick.0.is_multiple_of(20) || logistics.caches.is_empty() {
        return;
    }
    let Logistics { caches, loads_used, .. } = &mut *logistics;
    for (f, m, state, mut weapon, kind) in &mut units {
        if weapon.ammo >= 0.8 || state.is_down() {
            continue;
        }
        let p = Vec2::new(m.pos.x, m.pos.z);
        // A vehicle takes as much as five soldiers.
        let size = if kind.is_vehicle() { 5.0 } else { 1.0 };
        for c in caches.iter_mut().filter(|c| c.faction == f.0 && c.loads > 0.0) {
            if p.distance_squared(c.at) < reach2 {
                let take = ((1.0 - weapon.ammo) * size).min(c.loads);
                weapon.ammo += take / size;
                c.loads -= take;
                c.used += take;
                loads_used[f.0 as usize] += take;
                break;
            }
        }
    }
    caches.retain(|c| {
        let (since, gone) = (tick.0 - c.dropped, c.loads <= 0.01);
        // Leave time for the rest of the pods before calling the job done.
        if c.used > 0.0 && (since > ticks(25.0) || gone) || since > ticks(120.0) {
            settle(c.request, (c.used / tuning.soldiers_per_pallet).ceil() as u32);
        }
        // Unused pallets are written off after ten minutes.
        c.loads > 0.01 && tick.0 - c.dropped < ticks(600.0)
    });
}
