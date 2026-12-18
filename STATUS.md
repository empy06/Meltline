# Project Meltline: status

18 December 2026. A spiritual successor to Battle Engine Aquila. You fly a support dropship over a large battle that plays out without
you, and choose who to help.

## Where it stands

The prototype has five milestones. Four are built. The last one is waiting for other people to play it.

| Milestone | What it proves | State |
| --- | --- | --- |
| M1 Stress test | 5,000 soldiers and 300 vehicles at 60 fps | **Passed**: about 210 fps at 1440p on Allen's PC |
| M2 Command and requests | The battle asks for help believably, and ignoring it shows | **Passed**: Allen found the requests believable |
| M3 Dropship sortie | A sortie plays start to finish and changes the battle | **Built**: Allen likes the flying and finds the fire intense close up |
| M4 Debrief and playtest | Players can tell what they changed, and the loop is fun | **Built, waiting for playtests** |

## What you can do in the game

- Fly a dropship with weight, fuel and damage, using the keyboard, mouse or a gamepad.
- Take requests from the board. Drop ammunition pods, or land and wait while wounded are carried aboard.
- Dodge rifle fire and homing missiles with decoys, and use the door gun. If you're shot down, you eject and get a new dropship.
- Load, refuel and repair at base. Three AI dropships fly for each side as well.
- See which troops you helped and how they're doing. You get a short note after each trip home, and H shows the whole summary.

## What we have measured

- With an autopilot flying the player's dropship, Blue had **44 fewer dead** on average in 20 minutes: 307 instead of 350, over 24 test
  battles. It made no clear difference to ground won.
- One battle varies a lot by pure luck, by about 100 dead. Single battles prove nothing on their own.

## Next steps

1. **You:** send `dist\Project Meltline test.zip` to one friend first, then to at least four more. Collect their `Questions.txt` and their
   `sorties` folder.
2. **Claude:** tune the game from their answers and write one page of findings.
3. **You decide:** add the walker and gunship, rework the missions, or make the battles smaller.

## Known gaps

- It has only run on Allen's PC. The gamepad hasn't been tried by hand.
- No sound, plain block graphics, and no troops to carry in or out yet.
- The AI dropships can't be shot down.
- Holding ground doesn't depend much on the player yet.

## How to play

Double-click `Play Meltline.bat`. The keys are in `README.md`.

Details for each milestone are in `docs/`. Notes for whoever works on it next are in `HANDOFF.md`.
