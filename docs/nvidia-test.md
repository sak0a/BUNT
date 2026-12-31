# Trying BUNT on a GeForce RTX card

This page is for players with a GeForce RTX card. We have no such card here. The mends below come from people who saw these faults on theirs, and from reading the code. We need somebody to look.

You need about 30 minutes. Your saves and settings stay as they are.

## Before you start

- The first start prepares many shaders again. That happens once.
- Keep your usual settings. **Ray tracing on** and **FSR on** show the most.
- Write down your card, its memory, the driver version and your monitor's resolution.

## What to look at

| | Where | What would be wrong | Switch that turns our mend off |
|---|---|---|---|
| 1 | By day, in a street with trees, palms and parked cars. Turn the camera slowly. Then look at the furniture in a house | Things that are black or grey, or flash. Red leaves | `JAXE_NVIDIA_USER_ZERO=0` |
| 2 | By day in full sun, on open ground and roads | Small dark squares that flicker | `JAXE_NVIDIA_SPLIT_LOOPS=0` |
| 3 | By day, at the shadow of a building or a bridge, near and far | No shadow at all, or square holes in it | `JAXE_NVIDIA_SHADERS=0` |
| 4 | The same places, at the edge of a shadow | Edges like a staircase. Whole dark squares | `JAXE_NVIDIA_SHADOW_PAIRS=0` |
| 5 | By day, sunlit walls and cars | A wall in the sun with a pattern of dark squares | `JAXE_NVIDIA_SPLIT_FMA=0` |
| 6 | At night, on the ground under a street lamp | Black dots that flicker | `JAXE_NVIDIA_LAMP_DOTS=0` |

If all six look right, tell us that too. It is the most useful answer.

## If something looks wrong

1. Press **Ctrl + F1** at that moment. It sets a mark in the log. Take a screenshot.
2. Close the game. In the launcher open **System → Advanced switches** and type the switch from that row.
3. Start again and go to the same place. Is it the same, better or worse?
4. Take the switch out again.

If the game is worse than your last version all over, use `JAXE_NVIDIA_PICTURE=0`. It turns all six off at once. A switch only changes the shaders it is for, so the next start may prepare some of them.

**Speed:** stand still in one place for a minute with the panel on **F1**. Do the same with `JAXE_NVIDIA_PICTURE=0`. Send us both numbers.

## What to send

- The ZIP from **Support & Updates → Save Logs**, made right after you played. It has a line that begins with `NVIDIA: the picture's mends` and names what was on.
- The screenshots, and for each: which row, and what the switch changed.
- Your card, driver, resolution and settings.

Have a look into the ZIP before you post it in public. If the game closes by itself, send the ZIP all the same and say what you did last.
