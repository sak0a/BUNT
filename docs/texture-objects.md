# Texture objects made in play

A texture object of the title gets its card copy at its first use, on the thread that records the list or writes the view. That creation is a call into the graphics kernel. Two related layers logged single creations of 5 to 59 ms in play, each the longest frame of its seconds. Both used GeForce cards. What it costs on a Radeon card is not known.

## Read the cost first

`texture objects made on the threads that asked` appears in the log of every build, at most every ten seconds, when a texture was made since the last line, and at session end. It needs no switch.

| Field | Meaning |
|---|---|
| `seconds` | Length of the stretch since the last line. Fields starting with `start_` count from the start of the run. |
| `at_first_use` | Made by a thread that records a list or writes a view. |
| `at_a_writes_end`, `at_a_submission` | Made when the title finished writing a texture that a view waited for, or by the next submission. With the switch off these hold the lock of the table of textures. |
| `kinds` | The same creations by size, and `card_written` for targets, depth and unordered access. `to_1_mib` and `to_8_mib` are what the switch can serve. |
| `longest` | The longest one, with what asked for it, its shape and its bytes. |
| `table_waits`, `longest_table_wait_ms` | Threads that found the table's lock taken, and how long they stood. |
| `placed_by_the_title` | Streamed textures cut from D3D12 Memory Allocator's heaps. Not texture objects, and not affected by the switch. |
| `slab` | `off`, or what the switch served. |

Each group gives the count, the bytes, the total time, how many took 1, 4 and 16 ms or more, and the longest. Read the stretches during a drive, not the load before it. If no stretch of a drive has a creation of 4 ms or more, the switch has nothing to win on that machine.

## BUNT_TEXTURE_SLAB

**Off by default.** Restart after changing it.

| Value | Behavior |
|---|---|
| unset or `0` | Every texture object has memory of its own, as before. |
| `1` | Both parts below. |
| `small` | Textures up to 1 MiB are placed in 4 MiB heaps that stay. |
| `ready` | Textures of 4 to 8 MiB each take one of two 8 MiB heaps that stand ready 20 seconds after the world first appears. |

- Only textures that nothing on the card writes are placed. Targets, depth and unordered access textures keep memory of their own.
- The same thread makes the texture at the same moment, in the same layout and with the same castable formats. Only its memory differs.
- Heaps are made and given back by a thread named `texture-heaps`. A texture that finds no room is made as before and counted. Nothing waits.
- A place is used again only after the old texture is gone and the submissions running then have finished.
- A new heap is zeros, as a committed texture is. A place that held another texture is given only to one that is filled whole from the title's memory at its making. If that fill turns out not to cover all of it, the texture is made again on zeros and counted.
- Heaps follow the card's budget. Small heaps stay within twice the textures in them plus 32 MiB. Ready heaps need a budget of 10 GiB, are at most 16 with those in use, and go back first when memory is short.
- With any value on, a texture made at the end of a write is made before the table's lock is taken, not under it.

In the `slab` field, `found no room` and `found none ready` count textures that were committed after all. `made again on zeros` should stay near zero.

## Deciding the default

First read one drive with the switch off. If `at_first_use` shows creations of 4 ms or more of the kinds the switch serves, compare unset with `1` in two ABBA blocks with the same executable, save, route and warm caches. Compare p99, p99.9, the longest frame and frames over 25 and 50 ms. Require the long creations of those kinds to be gone in the `1` runs. Watch card memory, and check signs, decals, interface pictures and vehicles for wrong or stale pictures. An earlier use of shared heaps for buffers (`BUNT_OWNED_SLAB`) froze the GPU on several Radeon cards, so a long session on the target card is required before the default changes.

The heaps still have to be made by the system. While one is being made, another thread's creation may wait for it.

After Tequila d87e27e3 and 86202cf7 (GPL-3.0-or-later). The table's lock follows the finding of Clancy 3d93c85.
