//! The end of a sortie: what the player did, what it changed, and who was still waiting. A copy of every debrief goes
//! into a text file next to the game, with the numbers needed for tuning.
//!
//! It only claims what can be traced to the player. Comparing the whole battle with a replay without the player would
//! look impressive, but the same battle varies about as much by luck as one pilot changes it. See docs/m4-results.md.

use std::{collections::BTreeMap, fmt::Write as _, io::Write as _, path::PathBuf};

use bevy::prelude::*;
use meltline_sim::{
    SimConfig, TICK_HZ, Tick,
    air::Aircraft,
    hq::{Hq, OrderKind, WarEvent, WarLog},
    requests::{Logistics, RequestBoard, RequestKind, RequestState},
};

use crate::{
    flight::{LOADOUTS, Phase, SIDE, Ship, Tally},
    helped::Helped,
};

/// A request that waited longer than this counts as one nobody got to.
const PATIENCE_SECONDS: f32 = 120.0;
const COMPANIES_SHOWN: usize = 7;
const WAITING_SHOWN: usize = 4;

/// How things stood when the player first lifted off.
#[derive(Clone, Debug)]
struct Start {
    tick: u32,
    tally: Tally,
    struck: f32,
    missiles: u32,
    helped: usize,
    events: usize,
    evacuated: u32,
    boarded: u32,
    dead: [u32; 2],
    line: f32,
}

#[derive(Resource, Default)]
pub struct Sortie {
    start: Option<Start>,
    /// Since the last take-off from base.
    trip: Option<Start>,
    /// The note about the last trip, and the tick it was written.
    pub card: Option<(u32, Vec<Entry>)>,
    /// Times the player has looked at the whole summary.
    pub looks: u32,
    /// What the screen shows. The battle waits while it is there.
    pub shown: Option<Vec<Entry>>,
    trips: u32,
    taken: u32,
    air_ticks: u32,
    landed_ticks: u32,
    loads: Vec<&'static str>,
    was: Option<(Phase, Option<u32>)>,
}

impl Sortie {
    /// There is something to sum up, and it is not already on screen.
    pub fn can_look(&self) -> bool {
        self.start.is_some() && self.shown.is_none()
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tone {
    Title,
    Lead,
    Head,
    Plain,
    Good,
    Bad,
}

pub type Entry = (Tone, String);

fn dead(hq: &Hq, side: u8) -> u32 {
    hq.companies.iter().filter(|c| c.faction == side).map(|c| c.now.dead).sum()
}

fn line(hq: &Hq) -> f32 {
    let lines: Vec<f32> = hq.battalions.iter().filter(|b| b.faction == SIDE).map(|b| b.line_x).collect();
    lines.iter().sum::<f32>() / lines.len().max(1) as f32
}

fn clock(ticks: u32) -> String {
    let s = (ticks as f64 / TICK_HZ) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn many(n: u32, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// Runs after the aircraft has settled its tick: notices the first take-off and keeps count from there.
#[allow(clippy::too_many_arguments)]
pub fn track(
    tick: Res<Tick>,
    ship: Res<Ship>,
    air: Res<Aircraft>,
    hq: Res<Hq>,
    war: Res<WarLog>,
    logistics: Res<Logistics>,
    helped: Res<Helped>,
    board: Res<RequestBoard>,
    mut sortie: ResMut<Sortie>,
) {
    let snapshot = || Start {
        tick: tick.0,
        tally: ship.tally,
        struck: air.struck,
        missiles: air.missiles_fired,
        helped: helped.list.len(),
        events: war.0.len(),
        evacuated: logistics.evacuated[SIDE as usize],
        boarded: logistics.boarded,
        dead: [dead(&hq, 0), dead(&hq, 1)],
        line: line(&hq),
    };
    let s = &mut *sortie;
    let (phase, task) = s.was.unwrap_or((ship.phase, None));
    s.was = Some((ship.phase, ship.task));
    if s.start.is_none() {
        if ship.phase != Phase::Flying {
            return;
        }
        s.start = Some(snapshot());
        s.trip = Some(snapshot());
        (s.trips, s.air_ticks, s.landed_ticks) = (0, 0, 0);
        // Usually the request is picked before take-off.
        s.taken = ship.task.is_some() as u32;
        s.loads = vec![LOADOUTS[ship.loadout].name];
        return;
    }
    s.taken += (ship.task.is_some() && ship.task != task) as u32;
    match ship.phase {
        Phase::Flying => {
            s.air_ticks += 1;
            if phase == Phase::Landed && near_base(&ship) {
                s.loads.push(LOADOUTS[ship.loadout].name);
                s.trip = Some(snapshot());
            }
        }
        Phase::Landed if ship.on_pad() && phase == Phase::Flying => {
            s.trips += 1;
            if let Some(trip) = &s.trip {
                let (entries, _) = report(s, trip, tick.0, &ship, &air, &hq, &board, &war, &logistics, &helped);
                s.card = Some((tick.0, card(s.trips, &entries)));
            }
        }
        Phase::Landed if ship.on_pad() => {}
        Phase::Landed => s.landed_ticks += 1,
        Phase::Ejected { .. } => {}
    }
}

/// A few lines about one trip: the headline and the companies it helped.
fn card(trip: u32, entries: &[Entry]) -> Vec<Entry> {
    let mut out = vec![(Tone::Title, format!("TRIP {trip} IS HOME"))];
    out.extend(entries.iter().filter(|(t, _)| *t == Tone::Lead).cloned());
    let changed = entries.iter().skip_while(|(t, _)| *t != Tone::Head).skip(1).take_while(|(t, _)| *t != Tone::Head);
    out.extend(changed.filter(|(_, l)| l.contains(": ")).take(3).cloned());
    out
}

fn near_base(ship: &Ship) -> bool {
    ship.now.pos.xz().distance(ship.base.xz()) < crate::flight::PAD_RADIUS
}

/// What the player did for one company over the whole sortie.
struct Deed {
    lifted: u32,
    pods: u32,
    morale: Option<f32>,
    ammo: Option<f32>,
    tick: u32,
}

/// What a company did after the player came, from the war's own record.
fn fate(company: u32, since: u32, hq: &Hq, war: &WarLog) -> (&'static str, Tone) {
    let c = &hq.companies[company as usize];
    let mut fell_back = false;
    let mut returned = false;
    for (_, e) in war.0.iter().filter(|(t, _)| *t >= since) {
        match *e {
            WarEvent::Withdrew { company: who, .. } if who == company => (fell_back, returned) = (true, false),
            WarEvent::Returned { company: who } if who == company => returned = true,
            _ => {}
        }
    }
    match c.standing.kind {
        _ if c.wiped_out => ("It was destroyed later.", Tone::Bad),
        _ if returned => ("It recovered and went back to the line.", Tone::Good),
        _ if fell_back => ("It had to fall back later.", Tone::Bad),
        _ if c.spent => ("It is still recovering behind the line.", Tone::Plain),
        OrderKind::Attack => ("It is attacking.", Tone::Good),
        OrderKind::Hold => ("It is holding its ground.", Tone::Good),
        OrderKind::Withdraw => ("It is moving back.", Tone::Plain),
    }
}

/// The debrief, and the numbers behind it.
#[allow(clippy::too_many_arguments)]
fn report(
    s: &Sortie,
    start: &Start,
    now: u32,
    ship: &Ship,
    air: &Aircraft,
    hq: &Hq,
    board: &RequestBoard,
    war: &WarLog,
    logistics: &Logistics,
    helped: &Helped,
) -> (Vec<Entry>, String) {
    let (a, b) = (start.tally, ship.tally);
    let home = b.brought_home - a.brought_home;
    let pods = b.pods_landed - a.pods_landed;
    let smashed = b.pods_smashed - a.pods_smashed;
    let lost = b.ships_lost - a.ships_lost;
    let lost_aboard = b.lost_aboard - a.lost_aboard;
    let missiles = air.missiles_fired - start.missiles;
    let struck = air.struck - start.struck;
    let boarded = logistics.boarded - start.boarded;
    let others = logistics.evacuated[SIDE as usize] - start.evacuated - boarded;
    let mut out: Vec<Entry> = Vec::new();
    let mut say = |tone: Tone, text: String| out.push((tone, text));

    say(
        Tone::Title,
        format!("YOUR FLYING SO FAR     {}, {}", clock(now - start.tick), many(s.trips, "trip", "trips")),
    );
    say(
        Tone::Lead,
        match (home, pods) {
            (0, 0) => "Nothing reached the troops this time.".into(),
            (0, _) => format!("You landed {} of ammunition.", many(pods, "pod", "pods")),
            (n, _) => format!(
                "You brought {} home alive. Wounded who are left on the field die there.",
                many(n, "wounded soldier", "wounded soldiers")
            ),
        },
    );

    say(Tone::Head, "WHAT YOU CHANGED".into());
    let mut deeds: BTreeMap<u32, Deed> = BTreeMap::new();
    for h in &helped.list[start.helped..] {
        let d = deeds
            .entry(h.company)
            .or_insert(Deed { lifted: 0, pods: 0, morale: None, ammo: None, tick: h.tick });
        match h.kind {
            RequestKind::Medevac => {
                d.lifted += h.lifted;
                d.morale.get_or_insert(h.before.morale);
            }
            RequestKind::Resupply => {
                d.pods += ship.answered.iter().filter(|&&id| id == h.request).count() as u32;
                d.ammo.get_or_insert(h.before.ammo);
            }
        }
    }
    if deeds.is_empty() {
        say(Tone::Plain, "No company's request was answered by you.".into());
    }
    let mut order: Vec<_> = deeds.iter().collect();
    order.sort_by_key(|(id, d)| (std::cmp::Reverse(d.lifted + d.pods * 3), **id));
    for &(&company, d) in order.iter().take(COMPANIES_SHOWN) {
        let c = &hq.companies[company as usize].now;
        let mut text = format!("{}: ", hq.name(company));
        if d.lifted > 0 {
            let _ = write!(text, "{} wounded lifted out. ", d.lifted);
        }
        if d.pods > 0 {
            let _ = write!(text, "{} of ammunition. ", many(d.pods, "pod", "pods"));
        }
        for (what, before, after) in [("Morale", d.morale, c.morale), ("Ammunition", d.ammo, c.ammo)] {
            if let Some(before) = before {
                let _ = write!(text, "{what} {:.0}% before, {:.0}% now. ", before * 100.0, after * 100.0);
            }
        }
        let (then, tone) = fate(company, d.tick, hq, war);
        say(tone, text + then);
    }
    if order.len() > COMPANIES_SHOWN {
        say(Tone::Plain, format!("And {}.", many((order.len() - COMPANIES_SHOWN) as u32, "more company", "more companies")));
    }

    say(Tone::Head, "WHO WAS LEFT WAITING".into());
    let patience = (PATIENCE_SECONDS * TICK_HZ as f32) as u32;
    let mut waited: Vec<(u32, &meltline_sim::requests::Request)> = board
        .all
        .iter()
        .filter(|r| r.faction == SIDE && r.closed.is_none_or(|t| t >= start.tick))
        .filter(|r| matches!(r.state, RequestState::TooLate | RequestState::Missed | RequestState::Open))
        .filter_map(|r| Some((r.closed.unwrap_or(now) - r.on_board?, r)))
        .filter(|(w, r)| *w > patience || r.state != RequestState::Open)
        .collect();
    waited.sort_by_key(|(w, r)| (r.state == RequestState::Open, std::cmp::Reverse(*w), r.id));
    if waited.is_empty() {
        say(Tone::Good, "Nobody waited longer than two minutes.".into());
    }
    let since = &war.0[start.events..];
    let fell_back = |company: u32| {
        since.iter().any(|(_, e)| matches!(e, WarEvent::Withdrew { company: who, .. } if *who == company))
    };
    for (w, r) in waited.iter().take(WAITING_SHOWN) {
        let wanted = if r.kind == RequestKind::Medevac { "MEDEVAC" } else { "ammunition" };
        let end = match r.state {
            RequestState::TooLate => "Its wounded died.",
            RequestState::Missed => "Help went to the wrong place.",
            _ => "Still waiting.",
        };
        let gave = if fell_back(r.company) { " The company fell back." } else { "" };
        say(Tone::Bad, format!("{}: waited {} for {wanted}. {end}{gave}", hq.name(r.company), clock(*w)));
    }
    if waited.len() > WAITING_SHOWN {
        say(Tone::Plain, format!("And {}.", many((waited.len() - WAITING_SHOWN) as u32, "more request", "more requests")));
    }

    say(Tone::Head, "THE BATTLE MEANWHILE".into());
    let died = [dead(hq, 0) - start.dead[0], dead(hq, 1) - start.dead[1]];
    // Blue's rear is at positive x, so a smaller number is ground gained.
    let moved = start.line - line(hq);
    let ground = match moved {
        m if m > 15.0 => format!("Blue's line moved forward {m:.0} m."),
        m if m < -15.0 => format!("Blue's line moved back {:.0} m.", -m),
        _ => "Blue's line did not move.".into(),
    };
    say(Tone::Plain, format!("{} Blue and {} Red soldiers died. {ground}", died[1], died[0]));
    say(Tone::Plain, format!("The other pilots lifted out {others} wounded."));
    let mut cost = format!(
        "{} fired at you. Damage to your dropship, repairs not counted: {:.0}%.",
        many(missiles, "missile was", "missiles were"),
        struck
    );
    if lost > 0 {
        let _ = write!(cost, " You lost {}", many(lost, "dropship", "dropships"));
        if lost_aboard > 0 {
            let _ = write!(cost, " with {lost_aboard} wounded aboard");
        }
        cost.push('.');
    }
    say(if lost > 0 { Tone::Bad } else { Tone::Plain }, cost);

    let seconds = |t: u32| (t as f64 / TICK_HZ) as u32;
    let mut numbers = String::new();
    for (name, value) in [
        ("started at second", seconds(start.tick)),
        ("length in seconds", seconds(now - start.tick)),
        ("seconds in the air", seconds(s.air_ticks)),
        ("seconds on the ground away from base", seconds(s.landed_ticks)),
        ("trips", s.trips),
        ("requests taken", s.taken),
        ("companies helped", deeds.len() as u32),
        ("wounded picked up", boarded),
        ("wounded brought home", home),
        ("wounded lost aboard", lost_aboard),
        ("pods landed", pods),
        ("pods smashed", smashed),
        ("dropships lost", lost),
        ("missiles fired at player", missiles),
        ("damage taken", struck as u32),
        ("requests left waiting", waited.len() as u32),
        ("blue dead", died[1]),
        ("red dead", died[0]),
        ("line moved forward", 0),
    ] {
        let _ = match name {
            "line moved forward" => writeln!(numbers, "{name}: {moved:.0}"),
            _ => writeln!(numbers, "{name}: {value}"),
        };
    }
    let _ = writeln!(numbers, "loads: {}", s.loads.join(", "));
    (out, numbers)
}

/// Where this run of the game writes its sorties.
#[derive(Resource)]
struct Record(PathBuf);

impl Record {
    fn new() -> Self {
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        Self(crate::home().join("sorties").join(format!("sorties-{when}.txt")))
    }

    /// A debrief that cannot be saved is not worth interrupting anyone for.
    fn add(&self, seed: u64, how: &str, entries: &[Entry], numbers: &str) {
        let mut text = format!("=== battle {seed}, {how}\n");
        for (_, line) in entries {
            let _ = writeln!(text, "{line}");
        }
        let _ = write!(text, "--- numbers\n{numbers}\n");
        let saved = std::fs::create_dir_all(self.0.parent().unwrap_or(&self.0)).and_then(|()| {
            std::fs::OpenOptions::new().create(true).append(true).open(&self.0)?.write_all(text.as_bytes())
        });
        if let Err(e) = saved {
            warn!("could not save the sortie to {}: {e}", self.0.display());
        }
    }
}

pub struct DebriefPlugin {
    /// Show the summary by itself once the first trip is home. For pictures.
    pub auto_end: bool,
}

#[derive(Resource)]
struct AutoEnd(bool);

#[derive(Component)]
struct Screen;

impl Plugin for DebriefPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Record::new())
            .insert_resource(AutoEnd(self.auto_end))
            .init_resource::<Sortie>()
            .add_systems(FixedUpdate, track.after(crate::helped::follow))
            .add_systems(Startup, spawn_card)
            .add_systems(Update, (look_or_close, show_card))
            .add_systems(Last, left_early);
    }
}

/// Everything the debrief is worked out from.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Facts<'w> {
    tick: Res<'w, Tick>,
    config: Res<'w, SimConfig>,
    ship: Res<'w, Ship>,
    air: Res<'w, Aircraft>,
    hq: Res<'w, Hq>,
    board: Res<'w, RequestBoard>,
    war: Res<'w, WarLog>,
    logistics: Res<'w, Logistics>,
    helped: Res<'w, Helped>,
}

impl Facts<'_> {
    pub fn report(&self, s: &Sortie) -> Option<(Vec<Entry>, String)> {
        let start = s.start.as_ref()?;
        Some(report(
            s, start, self.tick.0, &self.ship, &self.air, &self.hq, &self.board, &self.war, &self.logistics, &self.helped,
        ))
    }
}

#[allow(clippy::too_many_arguments)]
fn look_or_close(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    pads: Query<&Gamepad>,
    facts: Facts,
    record: Res<Record>,
    mut auto: ResMut<AutoEnd>,
    mut sortie: ResMut<Sortie>,
    mut time: ResMut<Time<Virtual>>,
    screens: Query<Entity, With<Screen>>,
) {
    let asked = keys.just_pressed(KeyCode::KeyH) || pads.iter().any(|p| p.just_pressed(GamepadButton::Start));
    if sortie.shown.is_some() {
        if asked || keys.just_pressed(KeyCode::Enter) {
            sortie.shown = None;
            screens.iter().for_each(|e| commands.entity(e).despawn());
            time.unpause();
        }
        return;
    }
    let auto_now = auto.0 && sortie.trips > 0;
    if !(asked || auto_now) || !sortie.can_look() {
        return;
    }
    auto.0 = false;
    let Some((entries, numbers)) = facts.report(&sortie) else { return };
    record.add(facts.config.seed, &format!("looked at the summary, time {}", sortie.looks + 1), &entries, &numbers);
    show(&mut commands, &entries);
    sortie.looks += 1;
    sortie.shown = Some(entries);
    time.pause();
}

/// Quitting in the middle still leaves a record: where people stop is worth knowing.
fn left_early(mut exits: MessageReader<AppExit>, facts: Facts, record: Res<Record>, sortie: Res<Sortie>) {
    if exits.read().next().is_some()
        && let Some((entries, numbers)) = facts.report(&sortie)
    {
        record.add(facts.config.seed, "quit the game", &entries, &numbers);
    }
}

fn show(commands: &mut Commands, entries: &[Entry]) {
    let back = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        flex_direction: FlexDirection::Column,
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    };
    let column = Node { width: percent(62), flex_direction: FlexDirection::Column, ..default() };
    commands
        .spawn((Screen, back, BackgroundColor(Color::srgb(0.05, 0.05, 0.06)), GlobalZIndex(10)))
        .with_child((column, Children::spawn(SpawnIter(lines(entries).into_iter()))));
}

fn lines(entries: &[Entry]) -> Vec<impl Bundle> {
    let end = (Tone::Head, "Press H or Enter to carry on.".to_string());
    entries
        .iter()
        .chain([&end])
        .map(|(tone, text)| {
            let (size, gap) = match tone {
                Tone::Title => (30.0, 0.0),
                Tone::Lead => (22.0, 10.0),
                Tone::Head => (18.0, 24.0),
                _ => (17.0, 6.0),
            };
            let color = colour(*tone);
            (
                Text::new(text.clone()),
                TextFont::from_font_size(FontSize::Px(size)),
                TextColor(color),
                Node { margin: UiRect::top(px(gap)), ..default() },
            )
        })
        .collect()
}

/// Presses H, then runs the system that listens for it. Records go to a temporary folder.
#[cfg(test)]
pub fn press_h(world: &mut World) -> PathBuf {
    use bevy::ecs::system::RunSystemOnce;
    let file = std::env::temp_dir().join(format!("meltline-test-{}", std::process::id())).join("sorties.txt");
    world.insert_resource(Record(file.clone()));
    world.insert_resource(AutoEnd(false));
    world.init_resource::<Time<Virtual>>();
    let mut keys = ButtonInput::default();
    keys.press(KeyCode::KeyH);
    world.insert_resource(keys);
    world.run_system_once(look_or_close).unwrap();
    file
}

fn colour(tone: Tone) -> Color {
    match tone {
        Tone::Title | Tone::Lead => Color::srgb(0.95, 0.94, 0.90),
        Tone::Head => Color::srgb(1.0, 0.80, 0.40),
        Tone::Plain => Color::srgb(0.88, 0.86, 0.80),
        Tone::Good => Color::srgb(0.45, 0.95, 0.65),
        Tone::Bad => Color::srgb(1.0, 0.50, 0.42),
    }
}

#[derive(Component)]
struct CardLine(usize);

const CARD_PANEL: usize = usize::MAX;
const CARD_LINES: usize = 5;
const CARD_SECONDS: f32 = 14.0;

fn spawn_card(mut commands: Commands) {
    let panel = Node {
        position_type: PositionType::Absolute,
        left: px(16),
        top: percent(30),
        max_width: percent(40),
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(10)),
        ..default()
    };
    let shade = BackgroundColor(Color::srgba(0.05, 0.05, 0.06, 0.75));
    commands.spawn((CardLine(CARD_PANEL), panel, shade, Visibility::Hidden)).with_children(|p| {
        for i in 0..CARD_LINES {
            let size = if i == 0 { 18.0 } else { 15.0 };
            p.spawn((CardLine(i), Text::default(), TextFont::from_font_size(FontSize::Px(size)), TextColor(Color::WHITE)));
        }
    });
}

/// The note about the last trip, for a few seconds. The battle carries on underneath.
fn show_card(
    tick: Res<Tick>,
    sortie: Res<Sortie>,
    mut lines: Query<(&CardLine, &mut Visibility, Option<&mut Text>, Option<&mut TextColor>)>,
) {
    let fresh = sortie
        .card
        .as_ref()
        .filter(|(t, _)| (tick.0 - t) as f32 / (TICK_HZ as f32) < CARD_SECONDS && sortie.shown.is_none());
    for (line, mut visible, text, color) in &mut lines {
        if line.0 == CARD_PANEL {
            visible.set_if_neq(crate::cockpit::shown(fresh.is_some()));
            continue;
        }
        let entry = fresh.and_then(|(_, e)| e.get(line.0));
        if let (Some(mut text), Some(mut color)) = (text, color) {
            let new = entry.map_or(String::new(), |(_, l)| l.clone());
            if text.0 != new {
                text.0 = new;
            }
            color.set_if_neq(TextColor(entry.map_or(Color::WHITE, |(t, _)| colour(*t))));
        }
    }
}
