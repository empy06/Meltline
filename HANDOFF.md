# Handoff

For whoever picks this up next, person or Claude. Read `STATUS.md` first, then the plan and `docs/m4-results.md`.

## The owner

Allen (GitHub `empy06`) is making this mainly for themself. Selling it would be a plus, and it need not be high fidelity. Allen is not
technical:

- Explain things in plain words. Give them something to double-click, not commands to type.
- Ask before running anything long or full-screen on their PC, and say how long it will take. They use the PC while work goes on.
- Commit only when Allen says so. Ask before every push to GitHub.

## Sources

- Plan: https://claude.ai/artifact/TKwxDECwLExxp6kMUyS1z9 (scope, milestones, gates, crates, risks).
- The GDD came from Allen in the project chat. The dropship replaces the GDD's tiltrotor.
- `docs/m1-results.md` to `docs/m4-results.md`: what each milestone measured, and what wasn't checked.
- Repository: https://github.com/empy06/Meltline. `main` holds everything.

## Decisions so far

- The baseline PC is Allen's own: Ryzen 5 3600, RX 9070 XT, 1440p.
- Resupply is ammunition only. Allen may ask for replacement troops later.
- Third-person chase camera, greybox graphics.
- Flight physics are our own code in `crates/meltline/src/flight.rs`, not avian3d. The aircraft only touches the ground, so a physics engine
  had nothing to add yet.
- Pacing matters to Allen. Nothing should stop the game between trips: the trip note doesn't pause, and only the full summary on H does.
- The summary only claims what can be traced to the player. It doesn't compare against a replay without them, because luck is as big as
  one pilot's effect.

## Building it

- Windows, Rust 1.100.1 with the **windows-gnu** toolchain under `D:\Gamedev\Tools` (the MSVC setup lacks a linker). `CARGO_HOME` is
  `D:\Gamedev\Tools\cargo`. There's no Python. Git Bash has perl, sed and awk.
- Bevy is pinned at **0.20.1**. Upgrade only between milestones.
- A release build of the game takes 4 to 8 minutes, and the headless runner under 1 minute.
- Other Rust projects may be building on the same PC. Leave their processes alone, and check for `meltline.exe` before starting the game,
  in case Allen is playing.

| Command | What it does |
| --- | --- |
| `cargo test --release --workspace` | All tests, about 2 minutes. Includes same-seed-same-war checks and a 20-minute flown battle |
| `cargo test --release -p meltline one_pilot_on_several_seeds -- --ignored --nocapture` | 24 battles with and without a pilot, about 15 minutes |
| `cargo run --release -p meltline_headless -- --luck 5 --seed 1 --war 20` | How much one battle varies by luck |
| `cargo run --release -p meltline_headless -- --war 30 --support blue --log` | A whole battle with no player, with every event printed |
| `meltline.exe --skip 5 --autopilot --debrief --frames N --shot FILE.png` | Flies a trip itself and saves a picture after N frames |
| `tools\package.ps1` | Builds `dist\Project Meltline test.zip` for playtesters |
| `tools\bench.ps1` | The M1 frame-rate benchmark. It takes the whole PC, so ask Allen first |

## How the code is laid out

- `crates/meltline_sim`: the war, headless, on `bevy_ecs` only. It runs at 20 ticks a second and is deterministic: the same seed and the
  same `CommandLog` give the same war on any number of threads. The outside world acts only through `Command`s. Keep it that way.
  Every parallel system writes only to its own unit, shared totals are serial, and random numbers come from `UnitRng::new(seed, tick, id)`.
- `crates/meltline`: the game. `flight.rs` is the dropship, `cockpit.rs` handles input, camera and instruments, `board.rs` the requests
  panel, `helped.rs` tracks the troops you helped, `wing.rs` draws the AI dropships, and `debrief.rs` holds the trip note, the summary and
  the `sorties/` records.
- `crates/meltline_headless`: timing, whole-battle reports and the luck check.
- `assets/tuning.ron`: every combat and support number, including enemy fire on the dropship, pilots per side, and morale relief.

## Open work

1. Playtests with five or more people who haven't seen the game. Questions are in `docs/playtest/Questions.txt` and follow the plan's
   pass criteria. Allen sends the zip.
2. Tune from their answers and their `sorties/*.txt` files, then write one page of findings and put the M4 decision to Allen.
3. Smaller known gaps: the AI dropships can't be shot down, there's no troop bay, the gamepad hasn't been tried by hand, the
   "extract the zip first" message is untested, and the debrief picture in `docs/img` shows the older full-screen version.
