# M3: dropship sortie

Gate: a 10 to 20 minute sortie plays start to finish and changes the battle.

**A sortie plays from start to finish. Whether it is fun, and whether the change shows to the pilot, needs a person to fly it.**

![Landing zone](img/m3-landing-zone.png)

## Does one pilot change the battle?

An autopilot flew for Blue for 30 minutes, taking MEDEVAC and resupply requests in turn. Nobody flew for Red in either battle.

| Seed | Blue dead, nobody flying | One pilot | Companies falling back, nobody | One pilot | Line, nobody | One pilot | Wounded brought home |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 673 | 665 | 10 | 15 | 44 | 296 | 34 |
| 2 | 737 | 638 | 12 | 11 | 396 | 0 | 38 |
| 3 | 614 | 402 | 7 | 8 | 374 | 374 | 56 |
| 4 | 568 | 540 | 8 | 8 | 396 | 214 | 45 |

Blue's rear is positive, so a bigger line number is ground lost. Blue had fewer dead on every seed, but by very different amounts. Ground went both ways: better on two
seeds, the same on one, worse on one. So one pilot saves people, and does not reliably decide the battle.

These runs were made before enemy fire was softened slightly. Afterwards, 20 minutes on seed 1 gave 451 dead with a pilot and 519 without.

## What is in

- Flight with weight, fuel, spare lift and crash damage. Keyboard and mouse, or gamepad.
- Ammunition pods: low and slow falls free, higher up a parachute opens and drifts.
- Landing while stretcher-bearers carry wounded in, one every 1.2 seconds.
- Rifle fire, homing missiles, decoys, a door gun, ejecting, and a new dropship after 12 seconds.
- A base to change load, refuel, repair and unload. Requests can be taken on the ground or in the air.
- An answered request lifts that company's morale for eight minutes. This applies to AI pilots too.

## Differences from the plan

- One trip out and back takes about 2 to 3 minutes on this 4 km map. A 10 to 20 minute sortie means several trips or several requests.
- There is no troop bay. Nothing in the prototype asks for troops to be moved yet.
- The flight model is our own and not avian3d. The aircraft only ever touches the ground, so a physics engine had nothing to add yet.
- It does not collide with soldiers, vehicles or buildings.
- There is no sound.

## Checks

- The autopilot lands within 15 m with no damage, in both directions.
- Flying the same way on the same seed gives the same war.
- The gamepad and the mouse have not been tried by hand.

## After Allen flew it

Allen liked it, found it easy to fly with the keyboard and the fire intense close in, but could not tell whether the trips helped,
partly because nobody else seemed to be flying MEDEVAC. Since then:

- The board lists the troops you helped, with their morale or ammunition before and now, and what they are doing. They also report back.
- Three AI dropships fly for each side from the start, and you can see them. They cannot be shot down yet.
- Several pods now count towards one resupply request.

In a 20-minute test on seed 1, with AI pilots working for both sides, Blue had 427 dead without the extra pilot and 336 with one, and
14 company withdrawals against 6. That is one seed.

![Troops you helped](img/m4-troops-you-helped.png)

**Correction, M4:** the 427 against 336 above overstates it, because one battle varies a lot by luck. Over 12 pairs of battles the average is
44 fewer dead. See `m4-results.md`.
