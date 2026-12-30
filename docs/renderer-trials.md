# Renderer trials

Performance paths below start on Auto. Compare one row at a time by setting its switch to `0` and restarting, then remove the override to restore Auto. The world lighting experiment and captures still require explicit selection. Keep the same prerequisites in both runs. No gameplay speedup has been established.

**The launchers send `0` for `JAXE_PREPARE_AHEAD`, `JAXE_TRANSLATE_DEMAND`, `JAXE_TRANSFER_LANES`, `JAXE_COPY_SHARED_BUDGET`, `JAXE_MIP_SAMPLE_SHADER` and `JAXE_SPARSE_UNMAP_BATCH`** until a matched Windows A/B exists. To try one, set it in Advanced variables: `auto` for the shader, `16` for the unmap batch, `1` for the others. Removing the override there brings back `0`, not Auto.

## Lighting and ray tracing

Use the [standby and lighting guide](screen-light-and-standby.md) to set up each control run.

| Trial | Prerequisite | What changes |
|---|---|---|
| `JAXE_STANDBY_CHAINS=1` | RT enabled and paused with mixed standby or start-paused | Retire an updateable geometry build together with its in-place updates in the same batch. The next fresh update must rebuild. One-shot geometry, required postbuild output and compaction stay live. |
| `JAXE_WORLD_LIGHTING=1` | RT Off, experimental lighting High, compatible Radeon indirect lighting pair | When a probe is missing, upward reflections can sample the world sky. Eight samples along the camera ray estimate atmospheric scattering. Hidden objects and local volumetric shadows remain unavailable. Look for `selected RT-off world sky` in the log. An incomplete pair falls back to normal selection. |
| `JAXE_PRUNE_LIGHTING=1` | RT Off with empty gathers enabled | Check additional known reflection and volume shaders for empty grids or unavailable ray bindings. Positive work that can bind still runs, including writes that clear history. |

Check the same camera at night and in daylight. Move across the shoreline, turn past headlights, enter an interior, then pause and resume RT during streaming. Compare exposure, reflections, movement and the first frame after resume separately.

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
| `JAXE_MIP_SAMPLE_SHADER=<16 hex digits>` | An eligible translated pixel shader and view residency | Auto targets one validated program. Set a hash for a local override or `0` to disable. Disabling sampler feedback or view residency, or keeping all mip bands, disables the counters. Look for `counting explicit-LOD pixel samples`. Executed unguarded 2D reads requesting LOD below 1 increment a private per-heap counter. A recent hit grants three base grace windows for a fine texture, compared with two for a recent descriptor alone. The usual cap and pressure trim apply. |
| `JAXE_PRESENT_WAIT_MS=<1 to 100>` | `values_passed` or `fences_passed` above 0 in the log's `shortcuts since the start` line | A present waits this long at most for the waits its queue stands at, as the console's does. Without it the queue runs past them at once, so the frame can be drawn from data that is not written yet. Off by default because the title's thread stands meanwhile. Compare `met`, `unmet` and `most_us` in the `presents that waited for their queue` line, and the frame times. |
| `JAXE_SPARSE_UNMAP_BATCH=16` | Streamed geometry or ray tracing structures no longer used | At most this many unmaps go into one submission, and the rest waits for the next. `0` is no limit. Memory pressure lifts the limit. |

Counters report requests before sampler filtering. They cannot establish the exact physical mip fetched. Missing observations never force eviction. The counters cost four bytes per title slot per view heap plus CPU tracking and may introduce atomic contention. Check frame times and memory pressure with the same route and prepared caches.

## Replay one screen lighting pass

With a supported SDR screen lighting tier active, set `JAXE_CAPTURE_LIGHT_AT` to a presentation frame number and `JAXE_CAPTURE_LIGHT` to a new local file. The file is created only if the lighting pass runs on that frame. Existing files are never replaced. Wait for `screen lighting capture saved`, then run `jaxe replay-light <file>`.

The capture holds scene pixels, depth, camera parameters and expected output before separate interface planes. Replay runs the built-in shader on D3D12 and checks every output byte. The first mismatch reports pixel coordinates and channel. Use the same device and shader revision for exact comparisons. This covers one dispatch. Earlier draws and other passes still require separate capture tools.
