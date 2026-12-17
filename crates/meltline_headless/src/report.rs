//! `--war MINUTES`: plays the battle with no player and prints what the commanders did and asked for.
//! `--support none|red|blue|both` chooses whose requests AI pilots answer. `--log` prints every event.

use bevy_ecs::prelude::*;
use meltline_sim::{
    Command, CommandLog, SimTick, TICK_HZ, Tick,
    hq::{Hq, WarEvent, WarLog},
    requests::{Logistics, Request, RequestBoard, RequestKind, RequestState},
    units::{Faction, UnitState},
};

const SIDES: [&str; 2] = ["Red", "Blue"];

fn clock(tick: u32) -> String {
    let s = tick as f64 / TICK_HZ;
    format!("{:02}:{:02}", s as u32 / 60, s as u32 % 60)
}

fn describe(r: &Request) -> String {
    let what = match r.kind {
        RequestKind::Resupply => format!("resupply, {} pallets", r.report.amount),
        RequestKind::Medevac => format!("MEDEVAC, {} wounded", r.report.amount),
    };
    format!("{what} at ({:.0}, {:.0}), urgency {:.2}, threat {:?}", r.report.at.x, r.report.at.y, r.report.urgency, r.report.threat)
}

pub fn play(world: &mut World, minutes: f32, support: &str, log: bool) {
    for faction in 0..2u8 {
        let on = support == "both" || support.eq_ignore_ascii_case(SIDES[faction as usize]);
        world.resource_mut::<CommandLog>().push(0, Command::AutoSupport { faction, on });
    }
    let total = (minutes * 60.0 * TICK_HZ as f32) as u32;
    println!("minute | side | fit wounded evacuated dead | ammo  morale | companies in line/spent/gone | live requests | mean line x");
    let mut seen = 0;
    while world.resource::<Tick>().0 < total {
        world.run_schedule(SimTick);
        let tick = world.resource::<Tick>().0;
        if log {
            let events = world.resource::<WarLog>().0[seen..].to_vec();
            seen += events.len();
            let (hq, board) = (world.resource::<Hq>(), world.resource::<RequestBoard>());
            for (t, e) in events {
                let who = |c: u32| format!("{} {}", SIDES[hq.companies[c as usize].faction as usize], hq.name(c));
                let req = |id: u32| &board.all[id as usize];
                let text = match e {
                    WarEvent::Requested { id } => format!("#{id} {} asks for {}", who(req(id).company), describe(req(id))),
                    WarEvent::OnBoard { id } => format!("#{id} reaches the board after {}", clock(t - req(id).written)),
                    WarEvent::Delivered { id, amount } => format!("#{id} answered ({amount}) for {}", who(req(id).company)),
                    WarEvent::Missed { id } => format!("#{id} MISSED: nobody at the place it named"),
                    WarEvent::Closed { id } => format!("#{id} closed, no longer needed"),
                    WarEvent::TooLate { id } => format!("#{id} TOO LATE: the wounded of {} have died", who(req(id).company)),
                    WarEvent::Amended { id } => format!("#{id} updated by {}: {}", who(req(id).company), describe(req(id))),
                    WarEvent::Withdrew { company, reason } => format!("{} FALLS BACK: {reason}", who(company)),
                    WarEvent::Returned { company } => format!("{} is fit to return", who(company)),
                    WarEvent::WipedOut { company } => format!("{} NO LONGER EXISTS", who(company)),
                    WarEvent::LineMoved { battalion, to } => {
                        let b = &hq.battalions[battalion as usize];
                        format!("{} battalion {} moves its line to x {to:.0}", SIDES[b.faction as usize], b.number)
                    }
                };
                println!("{}  {text}", clock(t));
            }
        }
        if tick.is_multiple_of(60 * TICK_HZ as u32 * 3) {
            status(world, tick);
        }
    }
    summary(world);
}

fn status(world: &mut World, tick: u32) {
    let mut counts = [[0u32; 4]; 2];
    for (f, s) in world.query::<(&Faction, &UnitState)>().iter(world) {
        let i = match s {
            UnitState::Wounded => 1,
            UnitState::Evacuated => 2,
            UnitState::Dead => 3,
            _ => 0,
        };
        counts[f.0 as usize][i] += 1;
    }
    let (hq, board) = (world.resource::<Hq>(), world.resource::<RequestBoard>());
    for f in 0..2 {
        let mine: Vec<_> = hq.companies.iter().filter(|c| c.faction as usize == f).collect();
        let able: Vec<_> = mine.iter().filter(|c| !c.wiped_out).collect();
        let n = able.len().max(1) as f32;
        let ammo = able.iter().map(|c| c.now.ammo).sum::<f32>() / n;
        let morale = able.iter().map(|c| c.now.morale).sum::<f32>() / n;
        let spent = able.iter().filter(|c| c.spent).count();
        let live = board.all.iter().filter(|r| r.faction as usize == f && r.state.is_live()).count();
        let lines: Vec<f32> = hq.battalions.iter().filter(|b| b.faction as usize == f).map(|b| b.line_x).collect();
        let [fit, wounded, evacuated, dead] = counts[f];
        println!(
            "{} {:4} | {fit:4} {wounded:4} {evacuated:4} {dead:4} | {ammo:.2} {morale:.2} | {:2} {spent:2} {:2} | {live:2} | {:.0}",
            clock(tick), SIDES[f], able.len() - spent, mine.len() - able.len(), lines.iter().sum::<f32>() / lines.len() as f32
        );
    }
}

fn summary(world: &mut World) {
    let (hq, board, war, logistics) = (
        world.resource::<Hq>(),
        world.resource::<RequestBoard>(),
        world.resource::<WarLog>(),
        world.resource::<Logistics>(),
    );
    println!("--- summary");
    for f in 0..2u8 {
        for kind in [RequestKind::Resupply, RequestKind::Medevac] {
            let all: Vec<&Request> = board.all.iter().filter(|r| r.faction == f && r.kind == kind).collect();
            let count = |s: RequestState| all.iter().filter(|r| r.state == s).count();
            let mut climb: Vec<u32> = all.iter().filter_map(|r| r.on_board.map(|b| b - r.written)).collect();
            climb.sort_unstable();
            println!(
                "{:4} {kind:?}: {} written, {} answered, {} missed, {} too late, {} closed, {} still waiting. Median climb to the board {}",
                SIDES[f as usize], all.len(), count(RequestState::Delivered), count(RequestState::Missed),
                count(RequestState::TooLate),
                count(RequestState::Closed), all.iter().filter(|r| r.state.is_live()).count(),
                climb.get(climb.len() / 2).map_or("-".into(), |&t| clock(t))
            );
        }
        let side = |c: u32| hq.companies[c as usize].faction == f;
        let mut reasons = std::collections::BTreeMap::new();
        let (mut gone, mut back) = (0, 0);
        for (_, e) in &war.0 {
            match *e {
                WarEvent::Withdrew { company, reason } if side(company) => *reasons.entry(reason).or_insert(0) += 1,
                WarEvent::WipedOut { company } if side(company) => gone += 1,
                WarEvent::Returned { company } if side(company) => back += 1,
                _ => {}
            }
        }
        println!(
            "{:4} companies: fell back {reasons:?}, returned {back}, destroyed {gone}; evacuated {}, soldier loads of ammunition used {:.0}",
            SIDES[f as usize], logistics.evacuated[f as usize], logistics.loads_used[f as usize]
        );
    }
}
