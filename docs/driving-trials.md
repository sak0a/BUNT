# Driving trials

**Off by default,** in the engine and with both launchers, which send `JAXE_DRIVING_TRIALS=0`. Jaxe has them on. None of them has a matched comparison yet.

To try some, write their names into **Advanced switches**, for example `JAXE_DRIVING_TRIALS=barriers,reads`, and restart. Use one name at a time to compare. `all` turns every one on. Names are lowercase, and unknown ones do nothing.

| Name | What changes | What to check |
|---|---|---|
| `detail` | After three camera samples in a row at 28 m/s or faster, textures at a middle distance are asked for one level finer. It ends below 22 m/s, at a cut or without samples. A manual reduction, pressure and less than 512 MiB of known room on the card stop it. | The road while driving, the time until a texture sharpens, frames over 25 ms when it begins and ends. The nearest and the farthest textures stay as they are. |
| `barriers` | After a full barrier and compute work alone on a graphics list, a read by a pixel or vertex shader waits for compute only. Which shader waits and what it reads stay. | Graphics waits, lists with mixed work, indirect draws. |
| `blas` | With at least 512 MiB of room, static ray tracing meshes of up to 128 KiB of positions (32 before) may come back from the cache instead of being built again. The limits of the cache stay, so large ones can push out small ones. | Rebuilds, steady reflections. |
| `history` | The upscaler begins anew when the camera moved 64 m or more between two frames. | A change of place against a steady drive. Fine detail can be missing for a moment. |
| `reads` | A read of a texture goes first if the game has asked whether it is done. At most two pass before the next turn, and the order of the game's urgent reads stays. | The time from request to picture, the age of the other reads. |
| `predict` | While pipelines are prepared, up to 32 used ones with the shaders of one that was waited for 8 ms or more come right after it. | Start, waits at the first use. |
| `memory` | Room for a texture heap counts as used from the decision on, not only when the heap is there. Automatic pools grow later. | Cards with 6 and 8 GB under pressure, and one with much room. |

`detail` and `history` read the camera where FSR, DLSS or XeSS begins. Without one of them they do nothing.

## What Jaxe has besides

- `radeon` leaves out a texture read of no weight in the two final gathers. Not here: it needs the `dxc` part of `JAXE_RDNA4`, which lost an RX 9070 XT, and one of the two programs takes 0.3 ms a frame in all.
- `trees` raises the quality of trees and of their distant stand-ins. Not here: it costs the card time. **F10 → Untested** has both as settings, **Tree quality** and **Imposter quality**.
