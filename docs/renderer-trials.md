# Renderer trials

The lighting and scheduling features below run automatically when their prerequisites are met. Leave the switches unset for Auto. To compare one feature, set its switch to `0` and restart, then remove the override and restart for Auto. Keep the hardware and other settings identical. Screen lighting, capture and replay remain manual. No gameplay speedup has been established.

**The launchers send `0` for `JAXE_PREPARE_AHEAD`, `JAXE_TRANSLATE_DEMAND`, `JAXE_TRANSFER_LANES`, `JAXE_COPY_SHARED_BUDGET`, `JAXE_MIP_SAMPLE_SHADER`, `JAXE_SPARSE_UNMAP_BATCH`, `JAXE_RELAY_COPY_QUEUE`, `JAXE_RETAIN_GEOMETRY` and `JAXE_WORLD_LIGHTING`** until a matched Windows A/B exists. To try one, set it in Advanced variables: `auto` for the shader, `16` for the unmap batch, `1` for the others. Removing the override there brings back `0`, not Auto. `JAXE_PREPARE_CONFLICTS` and `JAXE_PAUSE_SPECULATION` do nothing without `JAXE_PREPARE_AHEAD` and `JAXE_TRANSLATE_DEMAND`, so they come and go with them.

## Lighting and ray tracing

Use the [standby and lighting guide](screen-light-and-standby.md) to set up each control run.

| Trial | Prerequisite | What changes |
|---|---|---|
| `JAXE_STANDBY_CHAINS=1` | RT enabled and paused with mixed standby or start-paused | Retire an updateable geometry build together with its in-place updates in the same batch. The next fresh update must rebuild. One-shot geometry, required postbuild output and compaction stay live. |
| `JAXE_WORLD_LIGHTING=1` | RT Off with a compatible Radeon gather pair at any screen lighting tier, including Off | Only a missing specular probe uses the fallback. Material normals and roughness split the weight between sky and bounded local irradiance. Bent-normal visibility and sky coverage estimate enclosure. An eight-sample sky integral fades into short-range probe scattering over the last 12 m. This cannot identify rooms exactly, recover hidden geometry or model shadows inside a volume. Look for `selected RT-off world sky` in the log. An incomplete pair or `JAXE_WORLD_LIGHTING=0` falls back to the standard RT Off repair when available. |
| `JAXE_RETAIN_GEOMETRY=1` | RT standby | Retain up to 256 updateable triangle layouts with at most 64 geometries each. Resume reuses matching descriptions once and requires fresh validated addresses. Retirement clears the entry. |
| `JAXE_PRUNE_EMPTY_RESOLVES=1` | RT Off with lighting pruning | Skip known additional lighting programs only for a zero grid dimension or zero maximum. A positive maximum still requires the regular dependency checks. |
| `JAXE_PRUNE_LIGHTING=1` | RT Off with empty gathers enabled | Check additional known reflection and volume shaders for empty grids or unavailable ray bindings. Positive work that can bind still runs, including writes that clear history. |

Check the same camera at night and in daylight. Move across the shoreline, turn past headlights, enter an interior, then pause and resume RT during streaming. Compare exposure, reflections, movement and the first frame after resume separately.

## Render targets that share memory

The game gives its render targets the same memory where their passes do not overlap. With `JAXE_ALIAS_SHARE=1` their copies on the card share it too. On an RX 9070 XT at 1920x1080 the card had 0.7 GiB less in use at the peak, in both of two matched pairs, at the same frame times.

It is on for every Radeon and for other cards below 16 GB, in both launchers and in the engine alone. GeForce and Arc from 16 GB on get `0` until somebody has measured it there, and so does the older engine for RX 6000 on a card of 16 GB. Your own `JAXE_ALIAS_SHARE=0` under **Advanced** turns it off, as does the fix **Coloured tint on water edges or grass at night**.

Up to 2027.01.01.1 cards of 16 GB and more did not share, for players had seen coloured dots at the water's edge and on wet grass. The targets most likely behind them have memory of their own now (`JAXE_ALIAS_OWN`). Aiming and the focus view are another matter: two other ports saw blocks there with shared targets, the switch for that (`JAXE_ALIAS_ZERO_DISCARD=read`) is off, and nobody has looked at it here.

| Switch | What changes |
|---|---|
| `JAXE_ALIAS_OWN` | Which kinds of targets get memory of their own. By default `known`, the few that the game reads where it wrote nothing: R11G11B10 (`26`), R8G8 with one level (`49x1`, the water's edges) and 16-bit float RGBA with four levels (`10x4`, light on skin). They cost some 50 MB of what sharing saves. `26` is how it was up to 2027.01.01.1. Your own list is a DXGI format number for each kind, with `x` and the levels if they matter. `0` is the buffers. |
| `JAXE_ALIAS_ZERO_DISCARD=read` | A trial, off by default, should blocks show while you aim. A target that the game drops and takes into use only to read is cleared first, as the console does. `1` clears every dropped target that shaders may read, which costs far more. |

To compare other values, look at the water's edge and at wet grass at noon and at night, aim in and out, look at a face close by, and change the render size, before you compare frame times. The log says once a placement what the targets take apart and shared (`laid out on the host`) and which kinds there are (`by format x levels`).

## Long frames when aiming

What the game loads and draws goes by distance, and when the camera zooms in it stretches those distances by as much as it magnifies. For the first ten frames of an aim it looks another 80 metres or so farther, and takes that back at once. On another port an RX 9070 XT had its longest frame at 39 ms with this and at 23 without, in one clip each. Nothing was measured here yet, so all of it is off.

| `JAXE_AIM_RANGE` | What changes | What it costs |
|---|---|---|
| `margin` | Nothing more is looked for in the first ten frames | Finer detail comes with the zoom and not ahead of it. What is there while you aim is the game's choice |
| `less` | That, and an aim over the shoulder looks no farther than without aiming. Through a scope it looks farther, by 1.31 times less than the game does | Things in the distance are up to 1.31 times as coarse on the screen while you aim |
| `count` | Nothing. The log counts the aims, as it does with the other two | |

To compare them, stand where you see far, hold a rifle and do not touch the controller. Start a build with the `bench` feature (only that writes the performance log) with `JAXE_INPUT_LIVE=C:\ab\aim.txt;JAXE_PERF_LOG=1;JAXE_AIM_RANGE=count`, then let this aim for half of every second:

```powershell
1..30 | ForEach-Object { foreach ($v in 1, 0) { Add-Content C:\ab\aim.txt "trigger l $v"; Start-Sleep -Milliseconds 500 } }
```

Delete the file before the next start, for what stands in it is played again. Do the same with `margin` and `less`, at the same place, and with a pistol and a scoped rifle. `aim range: in the last aim the game looked ... times as far` has to come after the first and every tenth aim, or nobody aimed. Compare the frames over 25 ms and the longest ones in the performance log, and look at houses, people and cars in the distance while you aim.

## Shader loops

A translated loop whose end depends on data is left after 128 rounds in a pixel shader, 256 in a vertex or mesh shader and 4,096 in a compute shader or in a loop that works through the values of a wave, so that one that never ends does not hang the graphics card. The game's own longer loops are cut there too.

| Trial | What changes |
|---|---|
| `JAXE_LOOP_REPORT=1` | The log names each loop that was stopped so, with its program and place, once. Search for `loop report`. A line with 0 loops after a session means that none was cut in it. Pixel shaders with such a loop may lose early depth tests, so do not measure with it. |
| `JAXE_SHADER_LOOP_LIMIT=<rounds>` | One limit for every stage, for example `65536`. If a scene then loses the graphics card, a loop in it never ends. |

Either one makes Jaxe translate every shader again under a key of its own. The ordinary translations stay. Prepare the shaders with the same switch set before you play.

## Scheduling and streaming

| Trial | Prerequisite | What changes |
|---|---|---|
| `JAXE_TRANSLATE_DEMAND=1` | Recorded lists with worker translation | During a submitted-list drain, unrelated workers yield at the next chunk boundary. Overlapping drains can make progress together. |
| `JAXE_PREPARE_AHEAD=1` | Submit ahead active | A helper indexes copies and writes for the next detached batch. The ordered worker still checks dependencies, waits and submits. Held lists and late tails use ordinary planning. |
| `JAXE_TRANSFER_LANES=1` | Large host copies | CPU staging can use one helper per direction at 4 MiB or more. Both halves finish before the original operation returns. GPU queue selection and mandatory copy budgets stay unchanged. |
| `JAXE_PAUSE_SPECULATION=1` | Recorded lists and translation demand | Pause speculative chunks during a blocked submission or a large refresh. Required streams can still drain. |
| `JAXE_PREPARE_CONFLICTS=1` | Detached batch preparation and late copies | Index overlapping destinations and later reads before submission. Live writes, ownership and fences are checked at submission. Dense or oversized batches use the usual scan. |
| `JAXE_RELAY_COPY_QUEUE=1` | Asynchronous card readback and separate queues | Use a dedicated buffer COPY list between graphics signals and waits. Later compute waits for completion. Single-queue mode or failed initialization keeps the graphics list. Uploads and texture moves keep their existing ordering. |
| `JAXE_MIP_SAMPLE_SHADER=wide` or `JAXE_MIP_SAMPLE_SHADER=<hashes>` | An eligible translated pixel shader and view residency | Auto and `wide` target four validated programs. Use `df939974040ca239` for the previous single program, one to eight comma-separated 16-digit hex hashes for a local override or `0` to disable. Disabling sampler feedback or view residency, or keeping all mip bands, disables the counters. Look for `counting explicit-LOD pixel samples`. Executed unguarded 2D reads requesting LOD below 1 increment a private per-heap counter. A recent hit grants three base grace windows for a fine texture, compared with two for a recent descriptor alone. The usual cap and pressure trim apply. |
| `JAXE_PRESENT_WAIT_MS=<0 to 100>` | `values_passed` or `fences_passed` above 0 in the log's `shortcuts since the start` line | A present waits this long at most for the waits its queue stands at, as the console's does. Without it the queue runs past them at once, so the frame can be drawn from data that is not written yet. Off by default because the title's thread stands meanwhile, except for the pictures of a loading screen: theirs wait for up to 12 ms, before the next one is due. `0` waits for none. Compare `met`, `unmet` and `most_us` in the `presents that waited for their queue` line, and the frame times. |
| `JAXE_SPARSE_UNMAP_BATCH=16` | Streamed geometry or ray tracing structures no longer used | At most this many unmaps go into one submission, and the rest waits for the next. `0` is no limit. Memory pressure lifts the limit. |
| `JAXE_SPLIT_WHOLE=1` | A driver that takes 524,280 groups or more in one dispatch. The log's `card answers` line says how many | Compute work that may pass 65,535 groups runs in one piece, as the game made it. Without it that is a check of the call, a wait and up to eight pieces each. Look for `dispatches run whole`, with `whole=true`. A driver that takes fewer keeps the pieces. The check also left out calls of over a million groups, which this no longer does. Compare frame times, then look at the lower edge of the picture for black or smeared tiles. `JAXE_GROUP_COUNTS=1` names any program that asks for more than the card runs. |
| `JAXE_INDIRECT_GUARD=1`, `=2` | A card that is lost, above all while a place loads | Compute work whose size the card reads from memory is looked at first. A call of more than 1,048,576 groups is left out, which no picture needs. `=2` looks at draws and mesh work too: over 8,388,607 vertices an instance or 67,108,864 in all. Each look is a small dispatch, a wait and a change of pipeline, so `=2` costs a lot in a city. Look for `indirect guard: left out`, which names the program and what it asked for. `let run` names one that was large and within the limits. The last line of a run says how many were left out and how many looked at. |
| `JAXE_WINDOW_GUARD=0` | Lit windows of far buildings missing at night | On by default. The card reads from memory how many of these windows to draw. Each such number is looked at first, and a draw of more than 4,194,304 vertices is left out: a card was lost in one while a save loaded. Nor are these windows drawn while the game has stopped working out which of them are in view, as they would be drawn from old or foreign places. `0` draws them in both cases, and `records` has the look at the number alone. Look for `distant windows: left out`, which gives the numbers, and for `drawn without their culling`. The last line of a run says how many draws were left out and how large the largest was. |
| `JAXE_QUEUE_WRITEBACK=0` | RX 9000, where it is on. `1` has it on any card | These cards read how much an indirect call is to do past the cache in which compute leaves that number. Where the game has no barrier between the two, one is added. Look for `indirect calls, by the end of the run`: `waits_behind_compute` are the gaps the game left, and `waits_first_of_a_list` one a list, as a precaution. Up to 32 of the gaps are named. Compare frame times, since each is a wait for compute. |

Counters report requests before sampler filtering. They cannot establish the exact physical mip fetched. Missing observations never force eviction. The counters cost four bytes per title slot per view heap plus CPU tracking and may introduce atomic contention. Check frame times and memory pressure with the same route and prepared caches.

## Card memory

This saves memory of the card and changes nothing in the picture. It is off. Every 10 seconds the log says what each pool holds and what no pool names. Where the automatic memory management is off, set `JAXE_VRAM_TRACE=1` for that.

With `JAXE_VRAM_TRACE=1`, and without it on a card that is full, a line `texture heaps:` follows. It has the bytes taken in each heap of streamed textures, those of them that are only kept in case they come back, and the largest free range. From that it says how many MB of heaps could go back to the system whole if their textures were moved into the others. Nothing is moved.

| Trial | Prerequisite | What changes |
|---|---|---|
| `JAXE_RT_COMPACT=1` | Ray tracing, not under Wine | The structures the game loads ready-made are copied into the bytes they need, a few a frame, once the card has built them. RX 6000 cards of 4 to 12 GB have it already. An RX 9000 and an RTX 50 were lost with earlier forms of these copies in other ports, so watch those for a stopped card. Search for `prebuilt structures compacted`. Its `copied_on_compute` says how many were copied on the compute queue, where that RX 9000 was lost, and `built_on_the_other_queue` how many were built on the other one. `0` turns it off everywhere. |

## Replay one screen lighting pass

With a supported SDR screen lighting tier active, set `JAXE_CAPTURE_LIGHT_AT` to a presentation frame number and `JAXE_CAPTURE_LIGHT` to a new local file. The file is created only if the lighting pass runs on that frame. Existing files are never replaced. Wait for `screen lighting capture saved`, then run `jaxe replay-light <file>`.

The capture holds scene pixels, depth, camera parameters and expected output before separate interface planes. Replay runs the built-in shader on D3D12 and checks every output byte. The first mismatch reports pixel coordinates and channel. Use the same device and shader revision for exact comparisons. Add `--restore-depth` to run the built-in depth-plane draw before dispatch. It consumes normalized depth and checks the restored depth bits against the capture. This reconstructs the receiver depth from the saved plane. Arbitrary scene draw lists, materials and shader bindings are outside the file format.

## Choose a saved route

Before launching, place UTF-8 `.txt` files in the `routes` subdirectory of the active history directory. Use one `x y z` waypoint per line. Blank lines and lines starting with `#` are ignored. Use 3–512 distinct consecutive points in world bounds, files up to 64 KiB and names up to 26 characters before the extension. F10 Quick lists up to 16 valid routes from the first 256 directory entries after the built-in forward and reverse loops. Selecting a route stores a snapshot for the next benchmark. An explicit `JAXE_STREET_ROUTE` takes precedence.

## Limit automated test steps

Run `python -B tools/regression_batch.py <directory> --timeout 900` for a 15-minute limit per suite. The default is 1,800 seconds. On timeout, inspect the log, then repeat with `--resume` and a longer limit to retry the interrupted step and retain successful steps.
