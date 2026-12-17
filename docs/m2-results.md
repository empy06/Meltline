# M2: command and requests

Gate: with no player, the battle produces believable requests, and neglecting them shows.

**Passed.** Neglect shows on every seed tried, and Allen played it on 17 December 2026 and found the requests believable.

![Request board](img/m2-request-board.png)

## Does neglect show?

Seeds 1 to 4, 30 minutes, 5,000 infantry and 300 vehicles. In each battle AI pilots answered one side's requests and nobody
answered the other's. Each row is one side of one seed: helped in one battle, ignored in the other.

| Seed, side | Dead, helped | Dead, ignored | Companies falling back, helped | Ignored | Average line, helped | Ignored |
| --- | --- | --- | --- | --- | --- | --- |
| 1 Red | 537 | 1241 | 14 | 17 | -6 | -208 |
| 1 Blue | 247 | 755 | 4 | 14 | 66 | 374 |
| 2 Red | 507 | 1178 | 14 | 16 | -248 | -1362 |
| 2 Blue | 264 | 812 | 5 | 12 | -44 | 396 |
| 3 Red | 396 | 903 | 9 | 14 | 0 | -578 |
| 3 Blue | 290 | 825 | 3 | 16 | -44 | 428 |
| 4 Red | 327 | 844 | 6 | 11 | -88 | -150 |
| 4 Blue | 326 | 625 | 6 | 9 | 0 | 396 |

Lines are metres on the east-west axis. Red's rear is negative and Blue's is positive, so further from 0 towards its own rear
means ground lost. When a side is ignored its enemy is being helped, so the gap includes both effects.

Dead does not include wounded who were lifted out. Those do not come back to the battle.

## One ignored company (seed 1)

A Company, 3rd Battalion, Blue:

- 2:32 asks for MEDEVAC, 5 wounded
- 4:01 corrects the request: 19 wounded
- 4:37 falls back, morale broken by losses
- 18:40 the last of its wounded have died

## How it works

- Company commanders think every 5 seconds and battalion commanders every 20. They score attack, hold and withdraw.
- Orders take 15 to 40 seconds to reach a company and 3 to 8 more to reach squads. Requests take about 75 to 90 seconds to reach the board.
- A request describes the situation when it was written. The company can correct it, but the correction is late too.
- Resupply is ammunition only. There are no replacements.
- The commanders add about 0.02 ms to a tick. A whole tick averages 1.2 ms on 5 threads.

## Checks

- Same seed and same commands give the same war, tick by tick, over nine minutes. The result is identical on 1, 5 and 12 threads.
- Only requests that were sent a pilot get answered.
- The board's keys are tested by simulated key presses, not by hand.

## Known limits

- Brigade does not exist. Each battalion has a fixed intent, push or hold.
- Pilots are timers: no aircraft are drawn and they cannot be shot down.
- Commanders read enemy strength within 420 m directly. There is no scouting or fog of war yet.
- Nearly every first request is a MEDEVAC for five wounded, because that is the threshold.
- The M1 frame-rate benchmark was not repeated with the board on screen.
