# M1 stress test results, 17 December 2026

**Gate: 5,000 infantry and 300 vehicles fight at 60 fps on the target PC. Passed. Allen chose this PC as the baseline on 17 December 2026.**

Ryzen 5 3600 (6 cores), Radeon RX 9070 XT, 32 GB, Windows 11, 2560 x 1440, 4x MSAA, sun shadows, release build.
Each run warms up for 40 s, then records 60 s along a fixed camera path: ground level, landing height, whole battle in view.
Another program was using roughly a third of the CPU throughout, so a quiet machine should do a little better.

## Frame times, vsync off

The 60 fps budget is 16.67 ms.

| Run | Average | p50 | p99 | Worst | Frames over budget |
| --- | --- | --- | --- | --- | --- |
| Gate, run A | 206 fps | 4.67 ms | 7.85 ms | 55.15 ms | 9 of 12,382 |
| Gate, run B | 214 fps | 4.59 ms | 7.09 ms | 8.91 ms | 0 of 12,813 |
| Gate, run C | 213 fps | 4.58 ms | 7.29 ms | 10.10 ms | 0 of 12,761 |
| 2x units (10,000 + 600) | 199 fps | 4.78 ms | 8.90 ms | 21.58 ms | 1 of 11,917 |
| 4x units (20,000 + 1,200) | 159 fps | 5.30 ms | 14.97 ms | 75.15 ms | 43 of 9,538 |

An earlier gate run is not in the table: 186 fps average, p99 16.77 ms, 116 of 11,134 frames over budget, most of them in one
stretch. A run using the other infantry path (Auto B below) had a similar stretch, while other programs peaked at 87% of
the CPU. That is the likely cause of the earlier one too, but background load was not being logged yet.

With vsync on, two runs held 60.0 and 59.9 fps on the 60 Hz display, with 0 and 2 frames over 33 ms. A third vsync run,
in `bench/vsync.csv`, shows regular 30 to 60 ms hitches. They did not recur in the two runs made without the script's
GPU counter queries, so the script now skips those for vsync.

At least 5,023 infantry and 307 vehicles were alive at every one-second check in the 1x runs. On average 3,190 units had a
target and about 3,050 rounds were in the air. Casualties are replaced 80 m behind their squad after 5 s, to hold the count steady.

## Where the time goes

- **Simulation:** 1.9 ms per tick (p99 under 3 ms), 20 ticks per second. At 4x units it is 7.3 ms, which lands in a single frame and
  is what causes most of the long frames there. Spreading a tick over several frames would be the first fix.
- **GPU:** about 0.5 ms per frame from Bevy's timestamps, and 9 to 21% busy according to Windows with vsync off. The frame rate is limited by the CPU.
- **Bevy's own per-frame work** (extract, prepare, submit) is most of the remaining 4.5 ms. A trace showed no Meltline
  system outside the sim above 0.3 ms.

## Infantry drawing

| Method | 1x, p50 | 4x, p50 | 4x, average |
| --- | --- | --- | --- |
| One mesh, one draw call (kept) | 4.6 to 4.7 ms | 5.30 ms | 159 fps |
| One entity per soldier, Bevy batching | 5.4 to 5.6 ms | 8.62 ms | 101 fps |

## What this does not cover

- Other PCs. Allen would like systems from about 2020 onwards to work, but none has been tested. A weaker CPU matters far more than a weaker GPU.
- Commanders, requests and command delay (M2), the tiltrotor and its physics (M3), audio and UI are not built.
- Art is greybox. Infantry cast no shadows, sprites have no mipmaps (distant soldiers shimmer), and there is no smoke.
- Flow fields are built once at startup for fixed destinations. Moving objectives will need rebuilding in the background.
- From M0: there is no CI, no save snapshots, and the 10 s incremental build gate was not measured. Full release builds take 5 to 6 minutes.
- The PC's Visual C++ install has no linker or Windows SDK, so builds use the GNU toolchain. `dynamic_linking` is untested there.
