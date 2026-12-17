//! `--where`: where each army is along the canyon and how fast it is moving, for tuning the stand-in order of battle.

use bevy_ecs::prelude::*;
use meltline_sim::{flow::LANES, squads::SquadBoard, units::*};

pub fn print_distribution(world: &mut World) {
    let lanes: Vec<usize> = world.resource::<SquadBoard>().0.iter().map(|b| b.lane).collect();
    // [lane][faction] = (count, sum x, sum speed, with target)
    let mut rows = vec![[(0u32, 0.0f32, 0.0f32, 0u32); 2]; LANES];
    for (f, m, s, member, w) in world.query::<(&Faction, &Motion, &UnitState, &Membership, &Weapon)>().iter(world) {
        if *s != UnitState::Dead {
            let r = &mut rows[lanes[member.squad as usize]][f.0 as usize];
            r.0 += 1;
            r.1 += m.pos.x;
            r.2 += m.vel.length();
            r.3 += (w.target != NO_TARGET) as u32;
        }
    }
    for (lane, sides) in rows.iter().enumerate() {
        for (f, (n, x, v, t)) in sides.iter().enumerate() {
            let k = (*n).max(1) as f32;
            println!("lane {lane} side {f}: {n:4} alive, mean x {:6.0}, mean speed {:.2}, with target {t}", x / k, v / k);
        }
    }
}
