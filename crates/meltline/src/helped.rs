//! What became of the troops the player helped: the state they were in, the state they are in now, and what they did next.

use std::collections::BTreeMap;

use bevy::prelude::*;
use meltline_sim::{
    TICK_HZ, Tick,
    hq::{Hq, OrderKind, Situation, WarEvent, WarLog},
    requests::{RequestBoard, RequestKind},
};

use crate::flight::{Phase, SIDE, Ship};

/// How long a company's fate is still news to the pilot who helped it.
const CARE_SECONDS: f64 = 600.0;
const THANKS_SECONDS: f64 = 40.0;

#[derive(Clone, Debug)]
pub struct Help {
    pub request: u32,
    pub company: u32,
    pub kind: RequestKind,
    /// Wounded lifted. Pods are counted from the aircraft's own log.
    pub lifted: u32,
    pub tick: u32,
    pub before: Situation,
    thanked: bool,
}

#[derive(Resource, Default)]
pub struct Helped {
    /// Oldest first.
    pub list: Vec<Help>,
    /// Companies close by as they were before the player did anything for them, by request.
    before: BTreeMap<u32, Situation>,
    seen: usize,
}

fn age(tick: u32, since: u32) -> f64 {
    (tick - since) as f64 / TICK_HZ
}

/// Runs after the aircraft has settled its tick.
pub fn follow(
    tick: Res<Tick>,
    hq: Res<Hq>,
    board: Res<RequestBoard>,
    war: Res<WarLog>,
    mut ship: ResMut<Ship>,
    mut helped: ResMut<Helped>,
) {
    let t = tick.0;
    let helped = &mut *helped;
    if ship.phase == Phase::Flying && ship.falling.is_empty() && t.is_multiple_of(10) {
        let here = ship.now.pos.xz();
        for r in board.open(SIDE).iter().filter(|r| r.report.at.distance(here) < 500.0) {
            if !ship.answered.contains(&r.id) {
                helped.before.insert(r.id, hq.companies[r.company as usize].now);
            }
        }
    }

    for &(when, event) in &war.0[helped.seen..] {
        let news = |company: u32, list: &[Help]| {
            list.iter()
                .any(|h| h.company == company && age(when, h.tick) < CARE_SECONDS)
                .then(|| hq.name(company))
        };
        match event {
            WarEvent::Delivered { id, amount } if ship.answered.contains(&id) => {
                let r = &board.all[id as usize];
                let now = hq.companies[r.company as usize].now;
                helped.list.push(Help {
                    request: id,
                    company: r.company,
                    kind: r.kind,
                    lifted: amount,
                    tick: when,
                    before: helped.before.remove(&id).unwrap_or(now),
                    thanked: false,
                });
            }
            WarEvent::Returned { company } => {
                if let Some(name) = news(company, &helped.list) {
                    ship.say(t, format!("{name}, which you helped, is fit to fight and going back to the line."));
                }
            }
            WarEvent::Withdrew { company, reason } => {
                if let Some(name) = news(company, &helped.list) {
                    ship.say(t, format!("{name}, which you helped, has to fall back: {reason}."));
                }
            }
            _ => {}
        }
    }
    helped.seen = war.0.len();

    for h in &mut helped.list {
        if h.thanked || age(t, h.tick) < THANKS_SECONDS {
            continue;
        }
        h.thanked = true;
        let now = hq.companies[h.company as usize].now;
        let name = hq.name(h.company);
        let percent = |x: f32| x * 100.0;
        // Only claim an improvement that is there.
        let words = match h.kind {
            RequestKind::Medevac if now.morale > h.before.morale + 0.02 => format!(
                "{name}: \"Our wounded are out. Thank you.\" Morale {:.0}% to {:.0}%.",
                percent(h.before.morale),
                percent(now.morale)
            ),
            RequestKind::Resupply if now.ammo > h.before.ammo + 0.02 => format!(
                "{name}: \"We can shoot again. Thank you.\" Ammunition {:.0}% to {:.0}%.",
                percent(h.before.ammo),
                percent(now.ammo)
            ),
            _ => format!("{name}: \"Thanks for coming. It is still bad down here.\""),
        };
        ship.say(t, words);
    }
}

/// One line for the panel: who, what the player did, before and now, and what they are doing.
pub fn describe(h: &Help, ship: &Ship, hq: &Hq) -> String {
    let c = &hq.companies[h.company as usize];
    let unit = format!("{} Co {} Bn", (b'A' + c.letter) as char, hq.battalions[c.battalion as usize].number);
    let (did, change) = match h.kind {
        RequestKind::Medevac => {
            (format!("{} lifted out", h.lifted), format!("morale {:.0} to {:.0}%", h.before.morale * 100.0, c.now.morale * 100.0))
        }
        RequestKind::Resupply => {
            let pods = ship.answered.iter().filter(|&&id| id == h.request).count();
            let change = format!("ammo {:.0} to {:.0}%", h.before.ammo * 100.0, c.now.ammo * 100.0);
            (format!("{pods} pods"), change)
        }
    };
    let doing = match c.standing.kind {
        _ if c.wiped_out => "destroyed",
        _ if c.spent => "pulled back",
        OrderKind::Attack => "attacking",
        OrderKind::Hold => "holding",
        OrderKind::Withdraw => "moving back",
    };
    format!("{unit}  {did:<13} {change:<19} {doing}")
}
