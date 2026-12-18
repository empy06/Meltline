//! The other dropships. The sim only knows when an AI flight leaves and arrives; this draws the trip in between.
//! They cannot be shot at yet.

use bevy::prelude::*;
use meltline_sim::{
    TICK_HZ, Tick,
    requests::{Flight, RequestBoard, RequestKind},
    terrain::Terrain,
};

use crate::{
    cockpit::{DropshipModel, shown},
    flight::{GEAR, find_base},
};

const SHOWN: usize = 12;
const SPEED: f32 = 55.0;
const CRUISE: f32 = 40.0;
/// Seconds at the landing zone after the flight has arrived.
const STAY: f32 = 10.0;
/// Seconds spent coming down, and going back up.
const DESCENT: f32 = 7.0;

#[derive(Component)]
struct WingView(usize);

/// Where each side's dropships come from.
#[derive(Resource)]
struct Bases([Vec3; 2]);

pub struct WingPlugin;

impl Plugin for WingPlugin {
    fn build(&self, app: &mut App) {
        let terrain = app.world().resource::<Terrain>();
        // Beside the player's pad, not on it.
        let beside = |side| {
            let p = find_base(terrain, side) - Vec3::Z * 50.0;
            p.with_y(terrain.height(p.xz()))
        };
        let bases = Bases([beside(0), beside(1)]);
        app.insert_resource(bases).add_systems(PostStartup, spawn).add_systems(Update, fly);
    }
}

fn spawn(mut commands: Commands, model: Res<DropshipModel>) {
    for i in 0..SHOWN {
        commands
            .spawn((WingView(i), Transform::default(), Visibility::Hidden))
            .with_children(|p| model.build(p));
    }
}

/// Height that clears everything near this point of the route, without sudden steps.
fn cruise_height(terrain: &Terrain, from: Vec2, to: Vec2, along: f32) -> f32 {
    let length = from.distance(to).max(1.0);
    let dir = (to - from) / length;
    (-40..=40)
        .map(|i| i as f32 * 20.0)
        .map(|d| terrain.height(from + dir * (along + d).clamp(0.0, length)) - 0.25 * d.abs())
        .fold(f32::MIN, f32::max)
        + CRUISE
}

/// Position and heading at a time in seconds, or `None` while it stands at base.
fn pose(f: &Flight, base: Vec3, terrain: &Terrain, now: f32) -> Option<(Vec3, f32)> {
    let (left, arrives) = (f.left as f32 / TICK_HZ as f32, f.arrives as f32 / TICK_HZ as f32);
    let (from, to) = (base.xz(), f.to);
    let length = from.distance(to).max(1.0);
    let trip = (length / SPEED).min((arrives - left).max(1.0));
    let goes_back = arrives + STAY;
    let share = if now < arrives { 1.0 - (arrives - now) / trip } else { 1.0 - (now - goes_back).max(0.0) / trip };
    if share <= 0.0 {
        return None;
    }
    // Ease in and out, so it does not start or stop dead.
    let eased = share * share * (3.0 - 2.0 * share);
    let p = from.lerp(to, eased);
    let low = if f.kind == RequestKind::Medevac { GEAR } else { 9.0 };
    let lift = |seconds: f32| (seconds / DESCENT).clamp(0.0, 1.0);
    let away = if now < arrives { lift(arrives - now) } else { lift(now - goes_back) };
    let home = lift(share * trip);
    let up = away.min(home);
    let up = up * up * (3.0 - 2.0 * up);
    let ground = terrain.height(p) + if home < away { GEAR } else { low };
    let y = ground + (cruise_height(terrain, from, to, eased * length) - ground) * up;
    let heading = if now < goes_back { to - from } else { from - to };
    Some((Vec3::new(p.x, y, p.y), (-heading.y).atan2(heading.x)))
}

fn fly(
    tick: Res<Tick>,
    fixed: Res<Time<Fixed>>,
    board: Res<RequestBoard>,
    terrain: Res<Terrain>,
    bases: Res<Bases>,
    mut views: Query<(&WingView, &mut Transform, &mut Visibility)>,
) {
    let now = (tick.0 as f32 - 1.0 + fixed.overstep_fraction()) / TICK_HZ as f32;
    for (view, mut transform, mut visible) in &mut views {
        let at = board
            .flights
            .get(view.0)
            .and_then(|f| pose(f, bases.0[f.faction as usize], &terrain, now));
        visible.set_if_neq(shown(at.is_some()));
        if let Some((pos, yaw)) = at {
            *transform = Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flights_are_smooth_and_stay_above_the_ground() {
        let terrain = Terrain::canyon(1);
        for side in 0..2u8 {
            let base = find_base(&terrain, side);
            for z in [-1500.0, 0.0, 1400.0] {
                for kind in [RequestKind::Medevac, RequestKind::Resupply] {
                    let f = Flight { faction: side, kind, to: Vec2::new(170.0, z), left: 0, arrives: 2000 };
                    let mut last: Option<Vec3> = None;
                    for i in 0..4000 {
                        let at = pose(&f, base, &terrain, i as f32 * 0.05).map(|p| p.0);
                        if let (Some(a), Some(b)) = (last, at) {
                            assert!(a.distance(b) < 7.0, "jump of {} m at {i}", a.distance(b));
                        }
                        if let Some(p) = at {
                            assert!(p.y >= terrain.height(p.xz()) + GEAR - 0.01);
                        }
                        last = at;
                    }
                    let there = pose(&f, base, &terrain, 100.0).unwrap().0;
                    assert!(there.xz().distance(f.to) < 1.0);
                }
            }
        }
    }
}
