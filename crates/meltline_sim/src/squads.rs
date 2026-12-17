//! Squads and vehicle platoons: a hierarchical FSM whose state sets goals for the members.
//! Squads act on their company's standing order. In the stress test there are no companies, and every squad's
//! standing order is "take the centre".

use bevy_ecs::prelude::*;
use glam::Vec2;

use crate::{
    Battle, SimConfig, Tick,
    flow::{FlowCache, LANES},
    hq::{Hq, OrderKind, StandingOrder},
    rng::UnitRng,
    units::NO_TARGET,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assault {
    /// Half the squad moves while the other half fires. `mover` is the half on the move.
    Bounding { mover: u8 },
    /// Everyone fires.
    Suppressing,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Defend {
    Holding,
    FallingBack,
}

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SquadState {
    Advance,
    Assault(Assault),
    Defend(Defend),
}

#[derive(Component, Clone)]
pub struct Squad {
    pub id: u32,
    pub first: u32,
    pub size: u32,
    pub lane: usize,
    pub lateral: f32,
    pub company: Option<u32>,
    /// Place in the company's formation, relative to the company's goal.
    pub offset: Vec2,
    pub state_ticks: u32,
    pub centroid: Vec2,
    pub strength: f32,
}

/// What a member needs to know about its squad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SquadOrder {
    Advance,
    Bound(u8),
    Hold,
    FallBack,
}

#[derive(Clone, Copy)]
pub struct SquadBrief {
    pub order: SquadOrder,
    pub centroid: Vec2,
    pub strength: f32,
    pub lane: usize,
    pub lateral: f32,
    pub goal: Option<StandingOrder>,
    pub offset: Vec2,
}

impl SquadBrief {
    #[inline]
    pub fn moves(&self, slot: u8) -> bool {
        match self.order {
            SquadOrder::Advance => true,
            SquadOrder::Bound(half) => slot % 2 == half,
            _ => false,
        }
    }
}

/// Indexed by squad id.
#[derive(Resource, Default)]
pub struct SquadBoard(pub Vec<SquadBrief>);

/// Spreads squads evenly across the lanes, then sideways inside each lane.
pub fn lane_for(index: u32, per_side: u32) -> (usize, f32) {
    let f = (index as f32 + 0.5) / per_side as f32 * LANES as f32;
    let lane = (f as usize).min(LANES - 1);
    (lane, (f - lane as f32 - 0.5) * 420.0)
}

/// What the squad can see of its own position.
struct View {
    contact: bool,
    shock: f32,
    strength: f32,
    ticks: u32,
    roll: f32,
}

/// The fire-and-movement cycle shared by both modes.
fn press(state: SquadState, v: &View) -> SquadState {
    use {Assault::*, Defend::*, SquadState as S};
    match state {
        S::Advance | S::Defend(FallingBack) if v.shock < 0.4 => S::Assault(Suppressing),
        S::Advance | S::Defend(FallingBack) => S::Defend(Holding),
        S::Assault(_) if v.strength < 0.6 || v.shock > 0.6 => S::Defend(Holding),
        S::Assault(Suppressing) if v.ticks > 80 && v.roll < 0.1 => S::Assault(Bounding { mover: 0 }),
        S::Assault(Bounding { mover: 0 }) if v.ticks > 70 => S::Assault(Bounding { mover: 1 }),
        S::Assault(Bounding { .. }) if v.ticks > 70 => S::Assault(Suppressing),
        S::Defend(Holding) if v.ticks > 200 && v.shock < 0.2 && v.strength > 0.8 => S::Assault(Suppressing),
        same => same,
    }
}

/// The stress test's standing order: always go for the centre.
fn free_for_all(state: SquadState, v: &View) -> SquadState {
    use {Defend::*, SquadState as S};
    match state {
        S::Defend(FallingBack) if v.ticks < 240 || (v.strength < 0.6 && v.ticks < 900) => state,
        _ if v.strength < 0.35 => S::Defend(FallingBack),
        _ if !v.contact => S::Advance,
        _ => press(state, v),
    }
}

/// Acting on a company order. `gap` is how far the squad is from its place in the formation.
fn under_orders(state: SquadState, order: OrderKind, gap: f32, v: &View) -> SquadState {
    use {Defend::*, SquadState as S};
    // Wider to leave than to enter, so a squad on its mark does not twitch.
    let arrived = gap < if state == S::Defend(Holding) { 45.0 } else { 18.0 };
    match order {
        OrderKind::Withdraw if !arrived => S::Defend(FallingBack),
        OrderKind::Attack if v.contact && !arrived => press(state, v),
        _ if arrived => S::Defend(Holding),
        // Told to hold somewhere else, and in a fight here: finish this first.
        OrderKind::Hold if v.contact => S::Defend(Holding),
        _ => S::Advance,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn command(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    battle: Res<Battle>,
    hq: Res<Hq>,
    flow: Res<FlowCache>,
    mut board: ResMut<SquadBoard>,
    mut squads: Query<(&mut Squad, &mut SquadState)>,
) {
    for (mut squad, mut state) in &mut squads {
        squad.state_ticks += 1;
        let members = squad.first as usize..(squad.first + squad.size) as usize;

        // Centre the squad on members near its leader, so stragglers do not drag it back.
        let leader = members.clone().find(|&i| battle.alive[i]);
        let (mut sum, mut present, mut alive, mut engaged, mut shock) = (Vec2::ZERO, 0u32, 0u32, 0u32, 0.0);
        if let Some(leader) = leader {
            let l = battle.pos[leader];
            for i in members.filter(|&i| battle.alive[i]) {
                alive += 1;
                let p = battle.pos[i];
                if p.distance_squared(l) < 120.0 * 120.0 {
                    sum += Vec2::new(p.x, p.z);
                    present += 1;
                    engaged += (battle.target[i] != NO_TARGET) as u32;
                    shock += battle.suppression[i];
                }
            }
            squad.centroid = sum / present as f32;
        }
        squad.strength = alive as f32 / squad.size as f32;
        let goal = squad.company.map(|c| hq.companies[c as usize].standing);

        if (tick.0 + squad.id).is_multiple_of(5) && present > 0 {
            let view = View {
                contact: engaged * 3 >= present,
                shock: shock / present as f32,
                strength: squad.strength,
                ticks: squad.state_ticks,
                roll: UnitRng::new(config.seed ^ 0x5C0A_D000, tick.0, squad.id).unit(),
            };
            let next = match goal {
                Some(order) => {
                    let spot = flow.get(order.infantry_field).goal + squad.offset;
                    under_orders(*state, order.kind, squad.centroid.distance(spot), &view)
                }
                None => free_for_all(*state, &view),
            };
            if next != *state {
                *state = next;
                squad.state_ticks = 0;
            }
        }

        board.0[squad.id as usize] = SquadBrief {
            order: match *state {
                SquadState::Advance => SquadOrder::Advance,
                SquadState::Assault(Assault::Bounding { mover }) => SquadOrder::Bound(mover),
                SquadState::Assault(Assault::Suppressing) | SquadState::Defend(Defend::Holding) => SquadOrder::Hold,
                SquadState::Defend(Defend::FallingBack) => SquadOrder::FallBack,
            },
            centroid: squad.centroid,
            strength: squad.strength,
            lane: squad.lane,
            lateral: squad.lateral,
            goal,
            offset: squad.offset,
        };
    }
}
