# Trying BUNT on a GeForce RTX card

This page is for players with a GeForce RTX card. We have no such card here. People saw the faults below on theirs with other versions of this engine. Our mends for them are **already on**, but for the last one. We need somebody to look.

You need about an hour. Half of it is the PC at work with shaders. Your saves and settings stay as they are.

## Before you start

1. In the launcher press **Tools → Compile Shaders** and wait until it is done. Many shaders are made again, once.
2. Keep your usual settings. **Ray tracing on** and **FSR on** show the most.
3. Write down your card, its memory, the driver version and your monitor's resolution.

## Look at six places

Change nothing yet. Go to each place and look for a minute. Write down which rows look right.

| | Where | What would be wrong | Switch to try |
|---|---|---|---|
| 1 | By day, in a street with trees, palms and parked cars. Turn the camera slowly. Then look at the furniture in a house | Things that are black or grey, or flash. Red leaves | `JAXE_NVIDIA_USER_ZERO=0` |
| 2 | By day in full sun, on open ground and roads | Small dark squares that flicker | `JAXE_NVIDIA_SPLIT_LOOPS=0` |
| 3 | By day, at the shadow of a building or a bridge, near and far | No shadow at all, or square holes in it | `JAXE_NVIDIA_SHADERS=0` |
| 4 | The same places, at the edge of a shadow. Also under trees and at fences | Edges like a staircase. Whole dark squares | `JAXE_NVIDIA_SHADOW_PAIRS=0` |
| 5 | By day, fences, leaves and walls in the sun | A pattern of dark squares on something the sun shines on | `JAXE_NVIDIA_SPLIT_FMA=0` |
| 6 | At night, on the ground under a street lamp | Black dots that flicker | `JAXE_NVIDIA_LAMP_DOTS=1` |

**If all six look right, you are done.** Tell us so. It is the most useful answer.

## Only for a row that looks wrong

1. Press **Ctrl + F1** at that moment. It sets a mark in the log. Take a screenshot.
2. Close the game. In the launcher open **System → Advanced switches** and type the switch from that row.
3. Press **Tools → Compile Shaders** again. Without it things are missing for a while, and that looks like the fault.
4. Go to the same place, at the same time of day. Is it the same, better or worse?
5. Take the switch out and press **Compile Shaders** once more.

In rows 1 to 5 the switch turns our mend **off**. Better without it means the mend is itself the fault. The same means it does not help. In row 6 the switch turns the mend **on**. It is off at first, as it also takes the finest shadows under lamps away.

If the game is worse than your last version all over, try `JAXE_NVIDIA_PICTURE=0` in the same way. It turns everything on this page off.

## What to send

- The ZIP from **Support & Updates → Save Logs**, made right after you played. It has a line `NVIDIA: the picture's mends for this card` that names what was on.
- Which rows look right. For the others the screenshots, and what the switch changed.
- Your card, driver, resolution and settings, and the frame rate if it changed. A little less can be normal: some shadows may be drawn for the first time.

Have a look into the ZIP before you post it in public. If the game closes by itself, send the ZIP all the same and say what you did last.
