# M4: debrief and playtest

Gate: a decision. Add the walker and gunship, rework the loop, or shrink the scale. It needs outside players, so it is **still open**.

## What is in

![Debrief](img/m4-debrief.png)

- **Debrief.** Each trip home shows a short note for 14 seconds without stopping anything: Allen found a pausing screen after every
  sortie broke the pace. H shows the full summary at any time, pausing the battle. It lists the companies you helped, with their state before and now
  and what they did next, then who was left waiting, then the battle as a whole.
- **Record.** Each debrief is added to a text file in `sorties/`, with the numbers for tuning. Quitting writes the whole game down too.
  Nothing is sent anywhere.
- **A copy to hand out.** `tools/package.ps1` makes `dist/Project Meltline test.zip` with the game, instructions and questions. The other
  PC needs nothing installed.

## Does one pilot change the battle?

Earlier results compared single battles. That was not enough: moving only the place the camera looks at, which should not matter, changed
Blue's dead after 20 minutes from 338 to 446 on the same seed. So the comparison was repeated on 3 seeds with 4 camera positions each,
with three AI pilots working for both sides. 24 battles of 20 minutes:

| Seed | Blue dead, no player | With an autopilot in the player's dropship |
| --- | --- | --- |
| 1 | 389 | 324 |
| 2 | 365 | 304 |
| 3 | 298 | 293 |
| All | 350 | 307 |

Blue had fewer dead in 11 of 12 pairs, and 44 fewer on average. The autopilot brought home 49 to 73 wounded each time. Companies falling back
did not change clearly (6.9 against 6.5), and the line moved by amounts that look like luck.

**One pilot saves lives. One pilot does not visibly win ground.** That is worth deciding on after the playtests.

This is also why the debrief does not say "without you, this many more would have died": a single replay would mostly be showing luck.

## Still to do

- Playtests with five or more people, who have not seen the game. `docs/playtest/Questions.txt` follows the plan's five questions.
- Tuning from their answers and the `sorties` files.
- One page of findings, and the decision.

## Not checked

- The game has only run on Allen's PC.
- The gamepad has not been tried by hand.
- The message for people who start the game from inside the zip.
