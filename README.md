# Project Meltline

Prototype workspace. Rust, Bevy 0.20.1 (pinned until the next milestone boundary).

| Crate | What it is |
| --- | --- |
| `crates/meltline_sim` | The war: units, squads, commanders, support requests, flow fields, projectiles. Depends on `bevy_ecs`, not on the engine |
| `crates/meltline_headless` | Runs the sim without a window, for timing and tests |
| `crates/meltline` | The Bevy game: the battle from a free camera, with the request board |

## Run it

```powershell
cargo run --release -p meltline
```

Or double-click `Play Meltline.bat`, which starts five minutes into the battle.

You fly a dropship for Blue. Take a request from the board, load for it at base, then drop ammunition or land and pick up the
wounded. `--skip 5` plays the first five minutes before the window opens, which is when requests start to pile up.

| Keys | What they do |
| --- | --- |
| W / S, A / D, Q / E | Forward and back, turn, slide sideways |
| Space / left Ctrl | Up and down |
| Mouse | Look around, after clicking in the window. Esc lets the mouse go |
| Left mouse | Door gun |
| R, X | Drop an ammunition pod, release decoys |
| Up / Down, Enter | Choose a request, take it or put it back |
| B, F | Send an AI pilot to the chosen request, let AI pilots answer on their own |
| 1, 2, 3, V | At base: supply, mixed or MEDEVAC load, full or half tank |
| H | Everything you have changed so far. Pauses the game |
| C | Free camera and back |
| T, P | Speed up time, pause |

A gamepad works too: left stick to fly, triggers for up and down, right stick to look, right bumper for the gun, A to drop a
pod, B for decoys, Start for the summary.

A short note appears after each trip home. Every summary, and the whole game when you quit, is also written to a text file in `sorties/`.

## Hand it to someone

`tools/package.ps1` builds `dist/Project Meltline test.zip`, with instructions and questions for playtesters.

```powershell
cargo run --release -p meltline_headless
```

```powershell
cargo test --release -p meltline_sim
```

`--infantry N --vehicles N --seed N` work on both programs. `--stress` runs the M1 stress test instead: no
commanders, endless ammunition, and casualties are replaced.
Combat numbers are in `assets/tuning.ron`.

```powershell
cargo run --release -p meltline_headless -- --war 30 --support blue --log
```

plays thirty minutes with no player and prints what the commanders did and asked for. `--support none|red|blue|both` chooses
whose requests AI pilots answer.

## Measure it

`tools/bench.ps1` flies a fixed camera path at several unit counts and writes per-frame CSVs to `bench/`.
Close other heavy programs first. To see where a frame goes, build with `--features chrome` (writes `trace-*.json`
for ui.perfetto.dev) or `--features tracy` (needs the Tracy GUI).

## How the sim stays deterministic

Each tick starts by copying unit state into dense arrays. Parallel systems read those arrays and write only their own
unit, and anything that touches shared totals runs serially in a fixed order. Random numbers come from a ChaCha stream
keyed by seed, tick and unit id. The outside world only acts through `CommandLog`. The result is the same on any number
of threads. Rendering uses separate view entities, so drawing the war cannot change it.

## Sprites

`assets/sprites/soldier.png` is a placeholder rendered from boxes:

```powershell
blender --background --factory-startup --python tools/render_soldier.py -- assets/sprites/soldier.png
```

## Judge a change to the battle

One battle varies a lot by luck, so never compare two single runs.

```powershell
cargo run --release -p meltline_headless -- --luck 5 --seed 1 --war 20
```

shows how much. The ignored test `one_pilot_on_several_seeds` compares battles with and without a pilot (about 15 minutes).
