//! The request board: what a support pilot sees, tested here from a free camera.

use bevy::prelude::*;
use meltline_sim::{
    Command, CommandLog, TICK_HZ, Tick,
    hq::{Hq, WarEvent, WarLog},
    requests::{AutoSupport, Logistics, Request, RequestBoard, RequestKind, RequestState, Threat},
    terrain::{MAP_HALF, Terrain},
    tuning::Tuning,
    units::{Faction, UnitState},
};

use crate::{
    flight::{SIDE, Ship},
    helped::{Helped, describe},
};

const ROWS: usize = 10;
const NEWS: usize = 5;
const HELPED: usize = 6;
const SIDES: [&str; 2] = ["RED", "BLUE"];
const SPEEDS: [f32; 4] = [1.0, 2.0, 4.0, 8.0];

const PLAIN: Color = Color::srgb(0.88, 0.86, 0.80);
const DIM: Color = Color::srgb(0.60, 0.58, 0.54);
const AMMO: Color = Color::srgb(1.0, 0.72, 0.25);
const MEDIC: Color = Color::srgb(0.45, 0.95, 0.65);
const BAD: Color = Color::srgb(1.0, 0.42, 0.35);

#[derive(Resource)]
struct View {
    side: u8,
    /// The highlighted request. Kept by id, so the highlight follows it as the board reorders.
    selected: Option<u32>,
    speed: usize,
}

#[derive(Component, Clone, Copy, PartialEq)]
enum Line {
    Title,
    Row(usize),
    Detail,
    News(usize),
    Helped(usize),
    Help,
}

pub struct BoardPlugin;

impl Plugin for BoardPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(View { side: 1, selected: None, speed: 0 })
            .add_systems(Startup, spawn_panel)
            .add_systems(Update, (keys, refresh, markers).chain());
    }
}

fn spawn_panel(mut commands: Commands) {
    let panel = Node {
        position_type: PositionType::Absolute,
        right: px(12),
        top: px(12),
        width: px(620),
        padding: UiRect::all(px(12)),
        flex_direction: FlexDirection::Column,
        row_gap: px(3),
        ..default()
    };
    commands.spawn((panel, BackgroundColor(Color::srgba(0.05, 0.05, 0.06, 0.82)))).with_children(|p| {
        let mut line = |line: Line, size: f32, gap: f32| {
            let node = Node { margin: UiRect::top(px(gap)), ..default() };
            p.spawn((line, Text::default(), TextFont::from_font_size(FontSize::Px(size)), TextColor(PLAIN), node));
        };
        line(Line::Title, 17.0, 0.0);
        (0..ROWS).for_each(|i| line(Line::Row(i), 14.0, 0.0));
        line(Line::Detail, 14.0, 8.0);
        (0..NEWS).for_each(|i| line(Line::News(i), 13.0, if i == 0 { 8.0 } else { 0.0 }));
        (0..=HELPED).for_each(|i| line(Line::Helped(i), 13.0, if i == 0 { 10.0 } else { 0.0 }));
        line(Line::Help, 13.0, 8.0);
    });
}

/// 100 m squares, counted from the south-west corner: "grid 18-22".
fn grid(p: Vec2) -> String {
    let cell = ((p + MAP_HALF) / 100.0).floor();
    format!("{:02}-{:02}", cell.x as i32, cell.y as i32)
}

fn clock(ticks: u32) -> String {
    let s = (ticks as f64 / TICK_HZ) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn need(r: &Request) -> String {
    match r.kind {
        RequestKind::Resupply => format!("AMMO {:>2} pallets", r.report.amount),
        RequestKind::Medevac => format!("MEDEVAC {:>2} hurt", r.report.amount),
    }
}

fn colour(kind: RequestKind) -> Color {
    if kind == RequestKind::Resupply { AMMO } else { MEDIC }
}

fn keys(
    input: Res<ButtonInput<KeyCode>>,
    tick: Res<Tick>,
    board: Res<RequestBoard>,
    auto: Res<AutoSupport>,
    terrain: Res<Terrain>,
    mut log: ResMut<CommandLog>,
    mut view: ResMut<View>,
    mut time: ResMut<Time<Virtual>>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
    mut ship: Option<ResMut<crate::flight::Ship>>,
    look: Option<Res<crate::cockpit::Look>>,
    sortie: Option<Res<crate::debrief::Sortie>>,
) {
    // The debrief has its own keys.
    if sortie.is_some_and(|s| s.shown.is_some()) {
        return;
    }
    if input.just_pressed(KeyCode::Tab) {
        view.side = 1 - view.side;
        view.selected = None;
    }
    if input.just_pressed(KeyCode::KeyF) {
        let faction = view.side;
        log.push(tick.0, Command::AutoSupport { faction, on: !auto.0[faction as usize] });
    }
    if input.just_pressed(KeyCode::KeyT) {
        view.speed = (view.speed + 1) % SPEEDS.len();
        time.set_relative_speed(SPEEDS[view.speed]);
    }
    if input.just_pressed(KeyCode::KeyP) {
        if time.is_paused() { time.unpause() } else { time.pause() }
    }

    let ids: Vec<u32> = board.open(view.side).iter().take(ROWS).map(|r| r.id).collect();
    let at = view.selected.and_then(|s| ids.iter().position(|&id| id == s));
    let last = ids.len().saturating_sub(1);
    let moved = if input.just_pressed(KeyCode::ArrowDown) {
        at.map_or(0, |i| (i + 1).min(last))
    } else if input.just_pressed(KeyCode::ArrowUp) {
        at.map_or(0, |i| i.saturating_sub(1))
    } else {
        at.unwrap_or(0)
    };
    view.selected = ids.get(moved).copied();

    let Some(r) = view.selected.map(|id| &board.all[id as usize]) else { return };
    if input.just_pressed(KeyCode::KeyB) {
        log.push(tick.0, Command::Dispatch { request: r.id });
    }
    if input.just_pressed(KeyCode::Enter)
        && let Some(ship) = &mut ship
        && r.faction == crate::flight::SIDE
    {
        let dropped = ship.task.take();
        if let Some(request) = dropped {
            log.push(tick.0, Command::Claim { request, taken: false });
        }
        // Enter on your own task puts it back.
        if dropped != Some(r.id) && r.state == RequestState::Open {
            log.push(tick.0, Command::Claim { request: r.id, taken: true });
            ship.task = Some(r.id);
        }
    }
    if input.just_pressed(KeyCode::KeyG) && look.is_none_or(|l| !l.flying) {
        let p = r.report.at;
        let back = if r.faction == 0 { -1.0 } else { 1.0 };
        let ground = Vec3::new(p.x, terrain.height(p), p.y);
        **camera = Transform::from_translation(ground + Vec3::new(back * 130.0, 60.0, 40.0)).looking_at(ground, Vec3::Y);
    }
}

#[allow(clippy::too_many_arguments)]
fn refresh(
    tick: Res<Tick>,
    view: Res<View>,
    hq: Res<Hq>,
    board: Res<RequestBoard>,
    war: Res<WarLog>,
    auto: Res<AutoSupport>,
    tuning: Res<Tuning>,
    time: Res<Time<Virtual>>,
    units: Query<(&Faction, &UnitState)>,
    ship: Res<Ship>,
    helped: Res<Helped>,
    logistics: Res<Logistics>,
    mut lines: Query<(&Line, &mut Text, &mut TextColor)>,
) {
    let side = view.side;
    let open = board.open(side);
    let news: Vec<(String, Color)> = war
        .0
        .iter()
        .rev()
        .filter_map(|&(t, e)| headline(e, side, &hq, &board).map(|(s, c)| (format!("{:>5}  {s}", clock(t)), c)))
        .take(NEWS)
        .collect();
    for (line, mut text, mut paint) in &mut lines {
        let (new, c) = match *line {
            Line::Title => {
                let (mut fit, mut hurt, mut dead) = (0, 0, 0);
                for (_, s) in units.iter().filter(|u| u.0.0 == side) {
                    match s {
                        UnitState::Wounded => hurt += 1,
                        UnitState::Dead => dead += 1,
                        UnitState::Evacuated => {}
                        _ => fit += 1,
                    }
                }
                let pace = if time.is_paused() { "paused".into() } else { format!("{}x", time.relative_speed()) };
                let title = format!(
                    "{} REQUESTS: {}   {}  {pace}\n{fit} fit, {hurt} wounded on the field, {dead} dead\npilots free {} of {}, answering on their own: {}",
                    SIDES[side as usize], open.len(), clock(tick.0), board.free_pilots(side, tick.0, tuning.pilots), tuning.pilots,
                    if auto.0[side as usize] { "yes" } else { "no" }
                );
                (title, PLAIN)
            }
            Line::Row(0) if open.is_empty() => ("Nothing on the board".into(), DIM),
            Line::Row(i) => match open.get(i) {
                None => (String::new(), DIM),
                Some(r) => {
                    let mark = if view.selected == Some(r.id) { ">" } else { " " };
                    let c = &hq.companies[r.company as usize];
                    let unit = format!("{} Co {} Bn", (b'A' + c.letter) as char, hq.battalions[c.battalion as usize].number);
                    let flying = r.state == RequestState::Assigned;
                    let status = if r.by_player {
                        "YOURS".into()
                    } else if flying { "pilot on the way".into() } else { format!("waiting {}", clock(tick.0 - r.on_board.unwrap_or(tick.0))) };
                    let urgency = match r.report.urgency {
                        u if u > 0.75 => "URGENT",
                        u if u > 0.45 => "soon",
                        _ => "routine",
                    };
                    let row = format!("{mark} {:<16} {unit}  {}  {urgency:<7} {status}", need(r), grid(r.report.at));
                    (row, if flying { DIM } else { colour(r.kind) })
                }
            },
            Line::Detail => match view.selected.map(|id| &board.all[id as usize]) {
                None => (String::new(), DIM),
                Some(r) => {
                    let threat = match r.report.threat {
                        Threat::Low => "low",
                        Threat::Medium => "medium",
                        Threat::High => "high",
                    };
                    let text = format!(
                        "{}: {} at grid {}, enemy threat {threat}.\nFirst reported {} ago.",
                        hq.name(r.company), need(r), grid(r.report.at), clock(tick.0 - r.written)
                    );
                    (text, PLAIN)
                }
            },
            Line::News(i) => news.get(i).cloned().unwrap_or((String::new(), DIM)),
            Line::Helped(_) if side != SIDE => (String::new(), DIM),
            Line::Helped(0) => {
                let mine = logistics.boarded;
                let others = logistics.evacuated[side as usize] - mine;
                let pods = ship.tally.pods_landed;
                (format!("TROOPS YOU HELPED   {mine} wounded and {pods} pods. Other pilots: {others} wounded"), PLAIN)
            }
            Line::Helped(i) => match helped.list.iter().rev().nth(i - 1) {
                None => (String::new(), DIM),
                Some(h) => {
                    let c = &hq.companies[h.company as usize];
                    (describe(h, &ship, &hq), if c.spent || c.wiped_out { BAD } else { colour(h.kind) })
                }
            },
            Line::Help => (
                "Up/Down choose   Enter take it yourself   B send an AI pilot\nF AI pilots answer on their own   Tab other side   T speed   P pause".into(),
                DIM,
            ),
        };
        // Only touch what changed: text layout is not free.
        if text.0 != new {
            text.0 = new;
        }
        paint.set_if_neq(TextColor(c));
    }
}

/// The line the board shows for an event, if this side would hear of it.
fn headline(event: WarEvent, side: u8, hq: &Hq, board: &RequestBoard) -> Option<(String, Color)> {
    let ours = |company: u32| (hq.companies[company as usize].faction == side).then(|| hq.name(company));
    let asked = |id: u32| {
        let r = &board.all[id as usize];
        ours(r.company).map(|name| (name, r.kind))
    };
    Some(match event {
        WarEvent::Withdrew { company, reason } => (format!("{} falls back: {reason}", ours(company)?), BAD),
        WarEvent::WipedOut { company } => (format!("{} no longer exists", ours(company)?), BAD),
        WarEvent::Returned { company } => (format!("{} is fit to fight again", ours(company)?), PLAIN),
        WarEvent::TooLate { id } => (format!("{}: the wounded have died", asked(id)?.0), BAD),
        WarEvent::Missed { id } => (format!("{}: help came to the wrong place", asked(id)?.0), BAD),
        WarEvent::Delivered { id, amount } => match asked(id)? {
            (name, RequestKind::Medevac) => (format!("{name}: {amount} wounded lifted out"), PLAIN),
            (name, RequestKind::Resupply) => (format!("{name}: ammunition has arrived"), PLAIN),
        },
        _ => return None,
    })
}

/// A post of light over every open request, and a box over ammunition on the ground.
fn markers(
    mut gizmos: Gizmos,
    view: Res<View>,
    board: Res<RequestBoard>,
    logistics: Res<Logistics>,
    terrain: Res<Terrain>,
) {
    let ground = |p: Vec2| Vec3::new(p.x, terrain.height(p), p.y);
    let flat = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for r in board.open(view.side) {
        let p = ground(r.report.at);
        let c = colour(r.kind);
        gizmos.line(p, p + Vec3::Y * 90.0, c);
        if view.selected == Some(r.id) {
            gizmos.circle(Isometry3d::new(p + Vec3::Y * 90.0, flat), 12.0, c);
            gizmos.circle(Isometry3d::new(p + Vec3::Y * 2.0, flat), 25.0, c);
        }
    }
    for cache in logistics.caches.iter().filter(|c| c.faction == view.side) {
        gizmos.cube(Transform::from_translation(ground(cache.at) + Vec3::Y * 2.0).with_scale(Vec3::splat(4.0)), AMMO);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use meltline_sim::{SimConfig, SimTick, setup};

    use super::*;

    fn press(world: &mut World, key: KeyCode) {
        let mut input = ButtonInput::default();
        input.press(key);
        world.insert_resource(input);
        world.run_system_once(keys).unwrap();
    }

    #[test]
    fn keys_do_what_the_panel_says() {
        bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        bevy::tasks::AsyncComputeTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let mut world = World::new();
        setup(&mut world, SimConfig { seed: 7, infantry: 1500, vehicles: 100, stress: false }, Tuning::default());
        world.insert_resource(View { side: 1, selected: None, speed: 0 });
        world.init_resource::<Time<Virtual>>();
        let camera = world.spawn((Camera3d::default(), Transform::default())).id();
        while world.resource::<RequestBoard>().open(1).len() < 2 {
            assert!(world.resource::<Tick>().0 < 24_000, "twenty minutes without two requests");
            world.run_schedule(SimTick);
        }
        let ids: Vec<u32> = world.resource::<RequestBoard>().open(1).iter().map(|r| r.id).collect();

        press(&mut world, KeyCode::KeyX);
        assert_eq!(world.resource::<View>().selected, Some(ids[0]));
        press(&mut world, KeyCode::ArrowDown);
        assert_eq!(world.resource::<View>().selected, Some(ids[1]));
        press(&mut world, KeyCode::KeyG);
        let at = world.resource::<RequestBoard>().all[ids[1] as usize].report.at;
        assert!(world.get::<Transform>(camera).unwrap().translation.xz().distance(at) < 200.0);
        press(&mut world, KeyCode::KeyB);
        press(&mut world, KeyCode::KeyF);
        press(&mut world, KeyCode::KeyT);
        press(&mut world, KeyCode::KeyP);
        assert_eq!(world.resource::<Time<Virtual>>().relative_speed(), 2.0);
        assert!(world.resource::<Time<Virtual>>().is_paused());
        world.run_schedule(SimTick);
        assert_eq!(world.resource::<RequestBoard>().all[ids[1] as usize].state, RequestState::Assigned);
        assert!(world.resource::<AutoSupport>().0[1]);
        press(&mut world, KeyCode::Tab);
        assert_eq!(world.resource::<View>().side, 0);
    }
}
