//! Squads and vehicle platoons: a hierarchical FSM whose state sets goals for the members.
//! Company and battalion commanders arrive in M2; until then every squad's standing order is "take the centre".

use bevy_ecs::prelude::*;
use glam::Vec2;

use crate::{Battle, SimConfig, Tick, flow::LANES, rng::UnitRng, units::NO_TARGET};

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

pub fn command(
    tick: Res<Tick>,
    config: Res<SimConfig>,
    battle: Res<Battle>,
    mut board: ResMut<SquadBoard>,
    mut squads: Query<(&mut Squad, &mut SquadState)>,
) {
    for (mut squad, mut state) in &mut squads {
        squad.state_ticks += 1;
        let members = squad.first as usize..(squad.first + squad.size) as usize;

        // Centre the squad on members near its leader, so reinforcements on the way up do not drag it back.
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

        if (tick.0 + squad.id).is_multiple_of(5) && present > 0 {
            let contact = engaged * 3 >= present;
            let shock = shock / present as f32;
            let t = squad.state_ticks;
            let mut rng = UnitRng::new(config.seed ^ 0x5C0A_D000, tick.0, squad.id);
            use {Assault::*, Defend::*, SquadState as S};
            let next = match *state {
                S::Defend(FallingBack) if t < 240 || (squad.strength < 0.6 && t < 900) => *state,
                _ if squad.strength < 0.35 => S::Defend(FallingBack),
                _ if !contact => S::Advance,
                S::Advance | S::Defend(FallingBack) if shock < 0.4 => S::Assault(Suppressing),
                S::Advance | S::Defend(FallingBack) => S::Defend(Holding),
                S::Assault(_) if squad.strength < 0.6 || shock > 0.6 => S::Defend(Holding),
                S::Assault(Suppressing) if t > 80 && rng.unit() < 0.1 => S::Assault(Bounding { mover: 0 }),
                S::Assault(Bounding { mover: 0 }) if t > 70 => S::Assault(Bounding { mover: 1 }),
                S::Assault(Bounding { .. }) if t > 70 => S::Assault(Suppressing),
                S::Defend(Holding) if t > 200 && shock < 0.2 && squad.strength > 0.8 => S::Assault(Suppressing),
                same => same,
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
        };
    }
}
