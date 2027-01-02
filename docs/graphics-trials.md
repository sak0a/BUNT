# Graphics performance experiments

Play enables `JAXE_FED_HEAP_HIGH`, `JAXE_GROUP_BARRIER_LISTS` and `JAXE_RECENT_PIPELINES` in the engine. **The launchers send `0` for these three, `JAXE_BATCH_SIGNALS` and `JAXE_SMEM_VEC`** until a matched Windows A/B exists. Set one to `1` in Advanced variables to try it. The other switches in the table are off everywhere. Set one to `1` before launch, then restart without it to restore the usual path. The group setting in [streaming and submission experiments](stream-work.md) remains independent. A gameplay benefit has yet to be verified.

Play also enables `JAXE_BATCH_SIGNALS`, which batches signals and disables adaptive signaling. Set it to `0` to allow adaptive signaling where supported. `JAXE_SMEM_VEC` combines eligible shader memory reads in Play, precompilation and translation. Set it to `0` consistently across commands to disable it. With `1` every shader is translated and prepared again. With `0` the shaders made before the switch had a default stay good.

The profiler measures work. Leave it off when timing the other experiments. The feed heap trial needs confirmation under physical memory pressure. Prior barrier grouping runs found no folded inputs on the test route. Recent pipeline hints and Windows priority showed regressions in some trials. Use separate comparisons to evaluate their impact.

| Switch | Effect and verification |
|---|---|
| `JAXE_FED_HEAP_HIGH` | Request HIGH for the dedicated graphics feed heap on both the directly mapped and staged paths. Other heaps keep their priorities. Check the last `graphics heap residency request` before the selected upload path. The log gives bytes, D3D12 heap type, requested priority and the API outcome. A successful call cannot guarantee residency. `JAXE_RESIDENCY_PRIORITY=0` still takes precedence. |
| `JAXE_UAV_OS_PRIORITY` | Keep the OS priority on the dedicated committed UAV buffers made by `Host::uav_buffer` and committed UAV textures without render-target or depth flags in the title texture path. Placed objects, the graphics feed and target priorities are unchanged. Compare independently under physical pressure and check texture arrival and displaced allocations. |
| `JAXE_NOTED_PROFILE` | With recorded lists, report per-frame counts and bytes for indexed draws, direct compute dispatches and all chunks. Time the submitting thread in successful replay attempts, condition-variable waits including lock reacquisition, and everything else inside submission draining. Workers overlap these measurements. Keep this instrumentation out of scored runs. |
| `JAXE_GROUP_BARRIER_LISTS` | In automatic barrier folding, adjacent eligible barrier-only lists of the same kind can share a prelude even when their barriers stay separate. Existing transition and full-wait rules still apply. The report counts folded inputs and preludes containing title barriers. Keep `JAXE_BARRIER_BATCHES` enabled, leave `JAXE_FOLD_BARRIER_LISTS` unset and check DRED and capture exclusions. |
| `JAXE_RECENT_PIPELINES` | Record up to 2,048 ready pipeline samples, once per pipeline per 120 frames, in the cache writer. On the next Play, `recent-order-v1.txt` breaks ties among adjacent peers with the same warm, resident, usage and compute classification. Graphics waits still take precedence. An invalid file or absent key leaves the original order intact. `JAXE_WARM_MANIFEST=0` disables the experiment. No cache deletion is necessary. |
| `JAXE_PIPELINE_ASK_AHEAD` | Ask the workers for a pipeline that is not made yet when a command list binds it, ahead of its first draw. Draws wait for it as before, so nothing is dropped. It has no effect where the title's watchdog is not fed. Compare `stood_ms` and `asked_at_bind` in the `pipelines first needed in play` line. |
| `JAXE_PRELOAD_THREADS_HELD` | [More pipeline workers](shader-workers.md#more-workers-while-nobody-plays) while the menu is held and behind the loading screen, not in play. `auto` or a number. The launchers already send it for **Compile Shaders**. Compare the time from the start to `the title gets its input`, `ms` in `the title's render phase preload wait ended`, and `workers` and `in_play` in `host pipeline workers: started`. |
| `JAXE_KNOWN_DRAWN_FIRST` | At the first start in a new cache folder, make the 4,700 pipelines first that the title is known to draw, ahead of the 80,000 it only creates. Nothing else is made or kept in memory because of it, apart from the quad mask variants on the list. Once this PC has drawn something, its own lists lead. Compare `compiled`, `stood_ms` and `over_100ms` in `pipelines first needed in play` on the first drive after emptying a **copy** of the cache folder. `those the title is known to draw are made or begun` says when they were ready. With `2` the menu and the loading screen also wait for these, the PC's own drawn ones and the compute pipelines alone, and not for up to two minutes each for whatever is next. The rest is made behind play, as before. Compare the time to the world as well, `left_for_play` in `the title gets its input` and `ms` in `the title's render phase preload wait ended`. |
| `JAXE_PREPARE_NEW` | Compile Shaders on a PC where the title has not been in its world yet. Without the switch there is nothing to prepare then, as the list comes from earlier runs. With it the engine takes the list it has in it (`known-pipelines.bin`: shader hashes and states, no shader) and finds the shaders in the player's own `shaders.rpf` by their hash. First come the shaders and pipelines the title is known to use (`JAXE_KNOWN_DRAWN_FIRST=2`, which this implies), then all others. It can be stopped at any time and goes on where it was. BUNT then offers it where the last session will be, until it is through or the game was played. Another version of the title has other shaders: what is not found is left out (`the title's shaders are found in its own files` says how many) and made at the title's first start, as without the switch. Nothing is written but pipelines and translations, and once the title was in its world its own list is taken alone. In an **empty** cache folder compare the time to `ready to play` and to `done:`, then `left_for_play`, `compiled`, `stood_ms` and `over_100ms` of the first drive, with those of a first start without it. |
| `JAXE_LOAD_TICKS` | **On by default.** Behind a loading screen, begin a picture only when no frame limit would hold it back, and answer the title's loading ticks in between. `JAXE_LOADING_FPS`, `JAXE_BACKGROUND_FPS` and the player's own limit then leave pictures out and do not slow the loading down. Once the screen is gone the log says `loading screen: gone`, with the seconds it stood and its pictures. `report` only writes that line, `0` changes nothing. With both, `JAXE_LOADING_FPS` has no effect. |
| `JAXE_LOAD_POLLS` | While the title loads, its main thread looks again after half a millisecond in place of the 1.5 to 2 that its sleeps of one take: for the answer to a loading tick and for its streaming. Compare `tick_wait_ms`, `streaming_wait_ms` and `s` in `loading screen: gone`, and the time to the world, from the same save. |
| `JAXE_LOAD_WAITS` | Counts only, in any build, and changes nothing. Once a loading screen is gone, `what the title's main thread waited for` says how long it stood for the press that starts the game (`press_ms`, of which `input_held_ms` while the layer made pipelines), and how the load from then on divides up: `pipelines_ms` for room to create another pipeline, `render_ms` for the render thread's answer to a tick, `jobs_ms`, `streaming_ms`, `other_ms` and `ran_ms`. The next line lists the longest waits by the title's functions. `the title built its render phases` says how long that took, and for how much of it a creation of a pipeline was under way in the layer (`busy_ms`). |
| `JAXE_PRECOMPILE_ALL` | Have **Compile Shaders** create every pipeline it lists. Those with a good blob are loaded, the others compiled and their blobs replaced. **On by default with AMD's driver**, where a blob only refers to what the driver keeps itself: on an RX 9070 XT it found 2,305 of 88,614 that the driver no longer had, in 170 seconds, and the drive after it compiled none of them in the world. `0` turns it off. With other drivers it is off: the pass goes over a graphics pipeline as soon as a file with its blob is there, also after a driver update or with a cache folder from another PC, where that file is worth nothing. The launchers set `1` when the player agrees to prepare shaders after a driver update. Compare a second pass with and without it: the seconds in its last line, `done:`, and `refused`, `create_with_blob` and `create_without` in the line `pipeline blobs since the start` at the end of the compiler's log. |
| `JAXE_PIPELINE_PACK` | On AMD, keep the blobs of all pipelines in one more file, `pipelines/blobs.pack`, and read it into memory once at the start, on a thread of its own. A pipeline first drawn in play then opens no file. The small files stay complete and are used for whatever the pack lacks. It holds about 1 KB for each pipeline, at most 256 MB, until memory runs short. With less than 24 GB of memory `1` does nothing. A number from 16 to 1024 in its place is the most MB it may hold on any PC. **Compile Shaders** completes it, or the menu does in the background. Compare `loaded` and `from_pack` in the `pipelines first needed in play` line, and the `pipeline pack` lines. Delete the file to be rid of it. |
| `JAXE_DRIVER_CACHE_FILL` | On AMD, create 96 of the pipelines passed over at the start from their blobs once the menu is ready. If the driver compiles them instead of loading them, its own cache is gone, and the rest is created again in the background. In play two workers take part, none while the title waits for a pipeline. `driver-fill-v1.txt` ends this for a driver that lost everything twice. Look for `driver cache:` lines. |

The existing `JAXE_COMPACT_INDEXED` setting stays on by default with recorded lists. Direct indexed draws occupy 40 bytes, or 56 bytes with `JAXE_COMPACT_INDEXED=0`. Keep this choice fixed between runs. The warm state tool includes the optional recent history file when isolating or restoring pipeline state.

## PS5 Pro detail defaults

Select **Graphics → Expert → Console profile → PS5 Pro** and restart. Enhanced detail
turns on automatically for eligible desktops. Leaving the console on **Auto**
keeps the normal automatic selection. Series X and Series S keep their own
settings. To keep PS5 Pro with its standard detail, enter `JAXE_PRO_DETAIL=0`
in Advanced variables and restart. Remove the entry to restore automatic detail.

The launcher checks for at least 16 GB dedicated video memory and 24 GB installed
RAM (23 GB reported) on recognized RX 6000, 7000 and 9000, GeForce RTX and Intel Arc
desktops. It skips enhanced detail on unknown adapters, with RT off, in generic
or benchmark mode and with the fallback engine. Setting `JAXE_PRO_DETAIL=1`
still requires a compatible desktop and an explicit PS5 Pro selection.

Enhanced detail combines High volumetrics and texture streaming with Ultra car
paint reflections and High GI. It also sets the people and prop texture limits
to Ultra, the weapon limit to High and variable rate shading to Off.
Explicit choices take priority. Selecting Low or Medium GI prevents automatic
Ultra reflections. An explicit Ultra pick still requires High GI. Glass and
water retain their separate controls. This uses Jaxe's existing filters.

Compare the same wet road, moving lights and busy streets after a restart.
Check frame times, memory pressure, texture arrival and motion artifacts.
The [Vodka quality preset](https://git.gtahub.st/github/git.vodka.build--skuza--vodka/src/tag/v0.9.1/CHANGELOG.md)
motivated this comparison. Its costs and image quality in Jaxe are unverified.

## Headlights on concrete

Upscaler texture bias and concrete protection are on by default in the engine. **The launchers send `JAXE_UPSCALER_BIAS=0` and `JAXE_ROAD_GRADIENTS=auto`**, the earlier rendering, until a matched Windows A/B exists. Set `JAXE_UPSCALER_BIAS=1` in the Advanced field to try both: the launchers send `JAXE_ROAD_GRADIENTS=protected` with it.

The road shader calculates texture gradients before the material branches and skips extra sharpening on four concrete normal maps. It keeps the primary bias and leaves colour, masks and detail on their original sampler. A full heap falls back to the original sampler. A replacement pixel shader controls its own sampling.

| Comparison | Advanced field |
|---|---|
| The engine's default | `JAXE_UPSCALER_BIAS=1` |
| Sharpening with the earlier AMD gradient pass | `JAXE_UPSCALER_BIAS=1;JAXE_ROAD_GRADIENTS=auto` |
| Earlier rendering, which the launchers send | Remove both overrides |

Restart after each change. `JAXE_UPSCALER_BIAS=0` alone drops the secondary bias across materials. `JAXE_ROAD_GRADIENTS=0` disables the entire road pass. The legacy value `1` keeps the same AMD-only behaviour as `auto`.

Compare on the same dry bridge at night. Park under a streetlamp, move slowly and stop again. Look for repeating curved bands, dark specks, softened markings and crawling reflections. Extra sharpening can increase shimmer or gloss on asphalt, wet surfaces and skin.

For a separate shadow check, a nonzero constant depth bias is rescaled when 16-bit depth with stencil is hosted in 24 bits. That is on here. Native depth formats, slope and clamp stay unchanged. Compare contact shadows on several surfaces and check for visible gaps between objects and their shadows. `JAXE_D16_BIAS=0` and a restart bring back the unscaled bias.

The road trial draws on the [Vodka bridge report](https://git.gtahub.st/github/skuza-oss--vodka/issues/4431) and [Prosecco's separate road sampler](https://git.gtahub.st/prosseco/Prosecco/releases/tag/v7.5.0). [LARP More Better](https://github.com/larp-more-better/larp-more-better/releases/tag/v0.8.1) credits Beer for the shadow correction.

## Finer textures at speed

**Off.** From 100 km/h on the game lets no texture become finer while you drive, so the road and the houses ahead stay as coarse as they were from afar. `JAXE_FINER_AT_SPEED=1` in the Advanced field and a restart lift that rule. The usual texture distances, the texture detail and the levels left out under memory pressure stay.

It costs reads and video memory. Hustler AMD, where the change is from, reports a quarter more reads and 70 MiB on its flight through the city. BUNT has not measured it. Tequila and Mandy keep the game's rule unless asked, and LarpCity lifts it only while reads are on time.

Compare laps in a car at 150 km/h. Look at the road and the houses ahead, then at the frames over 25 ms, at `reads` and `avg_ms` in `storage waits`, and at the card's memory. If `reads` is no higher, the rule was not at work on that route.

## Textures behind a branch on a GeForce

A texture read without a level takes it from how its coordinates change across four pixels. Where only some of the four run the read, a Radeon still has that change, and a GeForce has none and takes the finest level. The road's layers, decals, skin and cloth then show grain and glitter along their edges, most of all at night and far away.

On an NVIDIA card each such read now gets its change from above the branch. `JAXE_QUAD_GRADIENTS=0` in the Advanced field brings the earlier picture back, `1` turns it on for any card. Each change prepares the pixel shaders with such reads once more, no others. The log counts them as `levels_mended_in` (shaders prepared in this run) and `levels_mended` (their reads). On Linux a GeForce may be shown to the game as a Radeon, then it needs the `1`.

| | |
|---|---|
| Place | A wide asphalt road with markings and cracks at night, parked with the headlights on, camera low behind the car. No rain |
| Look at | The road between 10 and 40 metres, standing still and then at walking pace, in the performance mode of the upscaler, where it shows most |
| Then | Skin and cloth of a person three metres away under the same lamp |
| Compare | The same save with `0` and with nothing set: two screenshots standing still, one short clip moving, and the card's frame time after a minute |

What it costs on a GeForce and what it changes in the game is not measured yet. Mandy, where the idea is from, measured the fault and its end on an RTX 4070 with a test texture.

## Far windows at night

The game notes the material of each pixel as a number in a 16-bit depth. No PC has that depth with a stencil, so one of 24 bits stands in, and there each number comes back a little low. Three programs cut it to a whole number: those of the far windows and of the far lamps. They then take the material before the right one, and a whole skyline has the same cold white.

`JAXE_NIGHT_WINDOWS=1` in the Advanced field reads the nearest number. It is off by default: a player saw it mended on an RTX 5090 in another port, on a Radeon nobody has looked. Only these three pixel programs are prepared once more, for each change of the switch.

Whether a card has the fault at all, in a second and with no game running:

```powershell
cargo test -p jaxe-gpu --lib which_materials_come_back_from_the_cards_depth -- --ignored --nocapture
```

## Offline route analysis

Run `python -B tools/flyby_legs.py CAPTURE legs.csv` with Python 3.11 or later. Use a completed one-lap, constant-speed, detached six-waypoint route. The capture directory must contain `tp-log.txt`, `foreground.csv` with `unix,active` samples, `logs/engine.log` and exactly one `logs/perf-*.csv` with per-frame `present_us` intervals. The output path must be new.

Each leg includes complete telemetry intervals assigned by midpoint. The final `interior` row combines those intervals, excluding partial rows at lap boundaries. Leg boundaries are approximate. FPS, percentiles and hitch counts use the captured frame times. Focus counts and submission helpers use their own timestamps. Check coverage, camera motion, compiler activity, effective cap and clock data separately before interpreting a comparison.

## Checks

Use the same build and effective settings across a comparison. Check the real upload route and physical memory budget. Separate diagnostics from timings, compare full routes and dense scenes, and inspect motion and dropped draws. For pipeline ordering compare resuming the same save and entering a different region. Confirm that the cache writer produced a valid file before measuring the next startup.

Run `cargo test --locked -p jaxe-gpu --lib` first. The additional tests below require a fresh process for each configuration. Use the full case name with `cargo test --locked -p jaxe-gpu --lib -- --ignored --exact <case>`.

| Case | Configurations |
|---|---|
| `residency::tests::driver_accepts_dedicated_heap_and_keeps_unrelated_objects_separate` | D3D12 with normal priorities, HIGH, HIGH with the global override off, and the OS priority trial alone |
| `list::noted::tests::indexed_method_reaches_recording_hook_and_drains_real_list` | D3D12 with recorded lists on. Try both profiler values with compact draws unset, off and on. |
| `host::fold_barrier_tests::automatic_folding_keeps_ordinary_closes_and_requires_a_boundary` | D3D12 with automatic folding, grouping off and on |
| `pipeline::warm::sampled_windows_survive_writer_flush_and_respect_manifest_disable` | Both settings unset, then recent pipelines on with and without the warm manifest |

The residency experiment was motivated by [Baphomet’s dedicated heap change in Darner](https://git.gtahub.st/TrustNo1/Darner/commit/f53993eb34c1686741852e162f8040ba3357820a). The command recording and recent-use comparisons draw on [Hustler’s renderer notes](https://git.gtahub.st/skodar/CoinTosser/src/commit/9defafee4e0b46765a5570410f801e10ba3e9fa3/docs/PC_RENDER.md). All switches operate within Jaxe’s existing renderer.

## GPU work reduction

All five GPU work reductions run by default when eligible. Set `JAXE_GPU_WORK_REDUCTION=0` and restart to disable the group. Individual settings take precedence. Set one to `0` to disable just that feature, or to `1` with the group off to test it alone. Remove overrides and restart to restore the defaults. The selected RT mode, resolution, sample counts and frame limit stay unchanged. Gameplay performance and visual parity remain unverified.

| Switch | Work affected | Limits and controls |
| --- | --- | --- |
| `JAXE_BATCH_STATIC_BLAS` | Check the latest build for each destination within a rehydration batch. Reuse an identical immutable triangle recipe across unrelated jobs. Also request the existing packed-index bounds check. | Requires frame work and static reuse. Updates and top-level jobs break the matching window. The existing allocation, write and completion checks still apply to cross-call reuse. Explicit `JAXE_RT_EXACT_PACKED_REUSE` takes precedence. |
| `JAXE_GROUP_TRANSITIONS` | Merge matching ordered groups of two to eight texture transitions through COMMON. Avoid duplicate UAV barriers after decoding RT inputs and between independent instance writes. | Keep repeated array writes, split barriers, global scopes, incompatible groups, device guards and explicit RT serialization ordered. Texture joins require barrier folding. |
| `JAXE_VOLUME_WORK` | Short-circuit definite tile classifications and reduce integer extrema within 32-lane waves in four water volume programs. | Requires the matching bundled shader variants. Keep the selected shader when the DXIL digest or resource bindings differ. The tiled local-light shader consumes the tile lists and retains its full lighting algorithm. |
| `JAXE_EMPTY_GRIDS` | Skip direct compute and mesh grids with zero work and draws with no vertices, indices or instances before binding. | Preserve graphics queries and capture boundaries. Never infer GPU-generated indirect counts. |
| `JAXE_NO_PIXELS` | `count` counts the draws whose every scissor is empty (`no_pixel_draws` in the GPU work totals), `1` leaves them out too, direct and indirect. Off. | No pixel can come of them. Recorded where a stage before the pixels stores something, where a query is open, while the HUD-free picture is looked for and in diagnostics builds. Whether the title has any is not known. |
| `JAXE_LIGHTING_SCHEDULE` | Keep the native five recording threads when Auto would expand the pool and hardware compute is enabled. Combine two dependencies on the same compute fence at the stronger value. | With this switch at `0`, active RT Off contact lighting can still retain native lists on Auto if the group is enabled. Manual recording counts and queue restrictions win. Pipeline compilation workers are separate. A profile already using native recording may see no scheduling change. |

### Adaptive upload signals

Hardware compute uses adaptive upload signals by default once the compute queue has started. Eligible uploads share the next graphics signal. Mixed uploads still execute separately. When compute actually waits on a shared signal, the next eight eligible submissions signal their uploads earlier. Title waits, copy dependencies and resource checks still apply.

**The launchers send `JAXE_DYNAMIC_ASYNC=0`** until a matched Windows A/B exists. Set `JAXE_DYNAMIC_ASYNC=1` in Advanced variables to try it.

Set `JAXE_DYNAMIC_ASYNC=0` and restart to restore the previous signal policy. Remove the override and restart to restore the default. This policy requires `JAXE_LIGHTING_SCHEDULE`, folded uploads and layer coalescing. A single queue, legacy barriers or explicit signal batching disables it. Dedicated card checks retain their original ordering.

Compare `fold_candidates`, `upload_signals_saved`, `shared_upload_waits` and `early_uploads` over the same interval. Only `shared_upload_waits` triggers the eight-submission response. The broader `upload_waits` count includes waits on dedicated upload signals. Fewer signals alone do not establish lower GPU load.

Search the info log for **GPU work reduction totals**. Counters are cumulative. Compare deltas over the same gameplay interval. `packed_inputs` reports policy. `volume_dispatches` counts recorded dispatches using the selected variant. `coalesced_waits` counts combined dependency requests, including fences that might already have completed. A zero delta gives no evidence that the route exercised that change.

For a performance comparison keep both arms uncapped, match RT and resolution, and collect GPU time per frame with valid clock coverage. Check moving reflections, water, shadows and missing geometry separately. A reduction in sustained utilization requires comparing at the same delivered frame rate. A higher uncapped frame rate alone cannot establish that reduction.

## Diagnosing GPU eligibility

Set `JAXE_GPU_WORK_TRACE=1` before launch for cumulative **GPU eligibility totals**. Leave it unset for timing runs. Use deltas within a single gameplay interval. These counters measure decisions and requests. They cannot establish GPU time saved.

- **Barriers**. `BARRIER_COMMANDS` counts calls that arrive after a list has become ineligible. Other recording gates identify global barriers, single textures, unsupported sizes, scope or layout restrictions, duplicate resources and disabled folding. Compare `BARRIER_GROUP` with `GROUP_FOLDED` to see which groups reach the submission prelude. Recording and submission counts can differ on replay. A group can still fail if its neighbor has a different size or global scope, or if any ordered transition fails to match. `group_transitions` counts textures joined. Stage narrowing is independent.
- **BLAS**. `BLAS_NO_DEST` means no current destination. `BLAS_NO_RECIPE` means a mapping exists with no usable retained record. Neither proves redundant work. Check `static_saved` and `static_restored` in the GPU work report for recovery activity. Restores also count toward `static_reuse`.
- **Admission and eviction**. Compare `static_saved` with `static_restored`. Stale inputs, a busy registry, a busy cache or insufficient headroom increment the corresponding `BLAS_RETIRE_*` counter. `BLAS_SLAB_SWITCH` counts admissions that displaced slabs and `BLAS_SLAB_EVICTED` counts their victims. `BLAS_CAPACITY` counts FIFO evictions. `BLAS_PRESSURE_EVICTED` counts records trimmed on a budget drop.
- **Recovery**. Missing inputs, a different recipe on the same inputs, a pending owner or an unavailable cache increment `BLAS_NOT_RETAINED`, `BLAS_DIFFERENT_RECIPE`, `BLAS_HELD` or `BLAS_LOOKUP_LOCKED`. For missing inputs only, `BLAS_SEEN_INPUTS` and its subset `BLAS_SEEN_RECIPE` estimate earlier matches from best-effort fingerprints. Trace history resets every 16,384 recorded admissions. Fingerprints never authorize reuse.
- **Reuse distance**. `BLAS_MISS_LT64`, `BLAS_MISS_LT128`, `BLAS_MISS_LT512` and `BLAS_MISS_OLDER` partition those recipe matches by 0–63, 64–127, 128–511 and 512+ intervening admissions. A previous copy may already have been consumed. `BLAS_HISTORY_BUSY` counts skipped observations.
- **Policy replay**. In a bench build with recovery and tracing enabled, `JAXE_LOG=info,jaxe_blas_replay=debug` adds per-admission and matching lookup events. The tag is the first matching admission number in the current history window. Reset the model when the sequence restarts. Replay estimates which recipes would remain available. It cannot check ownership, completion or GPU correctness. Leave this verbose filter off for timings.
- **Submission**. `BARRIER_FLAGS` and `BARRIER_NARROW` divide scope rejections by flags or sync masks. `BARRIER_COMMON_MISSING` overlaps these when a texture lacks a common layout. `MIP_STAGED_BYTES` counts detiled row bytes including pitch padding. `MIP_REGIONS` counts recorded upload regions. Neither indicates an early event upload or completed GPU work.
- **BC7**. Compare `ROW_EVICTED`, `ROW_PROMOTED`, `ROW_PROTECTED_HITS` and `ROW_RACED` with existing hits and misses. A raced insertion found its key already present after decoding. Protected hits overlap total hits.
- **Uploads**. `AHEAD_EVENTS` counts drains with event textures. `AHEAD_MIPS_ALONE` means only the mip path had upload work. `AHEAD_EMPTY` includes drains containing only copies or view changes. `ahead_upload_bytes` excludes mip bytes even when `ahead_mip_only` records overlap. Sending a ready event prefix requires a later pending read.
- **Queue waits**. A shared dependency and a higher unreported texture dependency on the same compute fence produce `BOTH_STRONGER`. A weaker second dependency produces `BOTH_COVERED`. Compare with `SHARED_ONLY` and `UNTOLD_ONLY`. Host ordering requests split into `WAIT_ZERO`, `WAIT_COVERED`, `WAIT_COMPLETE` and `WAIT_ISSUED`. Copy-queue writer waits have their own counters.

### GPU reuse defaults

All four optimizations below default on when eligible. Set an individual switch to `0` before launch to disable it. Remove the override and restart to restore the default. Diagnostic tracing stays off unless you set `JAXE_GPU_WORK_TRACE=1`. Gameplay gains remain unverified.

| Switch | Scope | What to verify |
| --- | --- | --- |
| `JAXE_STATIC_BLAS_PAIR` | Validate both placed inputs together. On contention, classify decoder slots outside the lock and try once more without waiting. | Compare `PAIR_BUSY` and `PAIR_RECOVERED` with `PAIR_VALID`, `PAIR_REJECTED` and recorded builds. |
| `JAXE_STATIC_BLAS_RECOVER` | Recover completed immutable geometry at a vacant destination with matching inputs and full recipe, exclusive ownership and no pending compaction reference. Keep up to 128 records within 2 MiB of position ranges, at most 32 KiB each across up to 64 position chunks. On slab turnover, prefer sparse older slabs and expire that preference after 128 admissions. Allow one 4 MiB slab per 64 MiB of reported headroom, capped at 16 slabs. Unknown headroom allows one slab. Backing costs can exceed live range sizes. | Repeat traversal and compare recorded builds, memory pressure, image quality and GPU health. |
| `JAXE_BC7_PROTECT` | Protect reused rows from one-pass traffic within the existing 64 MiB and 512-entry cache. At most half the bytes and entries get protection. | Compare total misses, detile time, upload cost and image detail under pressure. |
| `JAXE_COPY_WRITER_DEDUP` | Avoid a repeated copy-queue wait only after a successful wait for that exact host fence at the same or a higher value. Direct graphics uploads bypass this path. | Compare `WRITER_WAITS`, `WRITER_REPEATS` and `WRITER_SKIPPED` on a copy workload. Check cross-queue ordering and device health. |

## Ray-traced shadows of the PS5 Pro

**Graphics → Quality → Ray tracing → PS5 Pro**, or `JAXE_RAY_TRACING=pro` in Advanced switches, lets the sun, lamps and far lamps cast their shadows by rays at the levels the game's own preset for the PS5 Pro has. It sets three of the game's settings and nothing else: `rt_directional_shadows` and `rt_local_shadows` to high, `rt_lod_light_shadows` to on. They go before the settings file, which stays as it is, and F10 shows them as set from outside. Without the variable, or with ray tracing off, the game gets what it got before. It counts from the next start.

What **Console profile → PS5 Pro** does besides is left out: High global illumination, more detail, and shadow maps of the sun at Low. On a PS5 Pro the maps only have to show what the rays leave out. Here they stay as the quality level has them, so the picture can only gain by them, but memory and time go to both.

`JAXE_RAY_TRACING=finest` adds High global illumination and puts its light probes 16 pixels apart, where the game has 32: four times as many. In a picture so large that a ray could not name every probe the game's own distance stays. The log says which, in lines that begin with `light probes:`. Nobody has compared its picture yet.

Neither was measured yet. Compare with the same save, hour and weather, and look at hair in a low sun, parked cars, streets with many lamps, fog outdoors and mirrors.
