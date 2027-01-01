# Streaming and submission experiments

All eleven experiments are **enabled by default** on eligible workloads. No launch settings are required. Hardware checks and existing feature overrides still apply.

To disable the group, set `JAXE_STREAM_WORK=0` and restart. A specific switch overrides the group. Set it to `0` to disable just that path or `1` to keep it enabled with the group off. Clear individual overrides when testing a full rollback. Remove all overrides and restart to restore the normal defaults.

| Switch | Where it runs and how it falls back |
| --- | --- |
| `JAXE_RECLAIM_TEXTURES` | The sweep inspects up to 32 placed objects per frame. An idle end of the registry schedules the next scan eight frames later. A title remap requests an earlier retry. Only fully unmapped, unshared, CPU-filled copies can retire. Live descriptors, permanent borrows, pooled objects, twins, locks and host writes prevent reclamation. The next use recreates the copy. |
| `JAXE_COPY_FIRST_USE` | Fresh texture-event COPY batches can pass empty lists and unrelated tracked barriers. A deferred COPY-only batch opens no graphics list until a consumer needs transitions. A matching texture, a potential bindless reader, a refresh or an unbind forces publication. Pending batches also drain after two frames or at 32 batches on the next send. The allocator and source buffers stay alive through the graphics fence. Requires the dedicated texture queue. |
| `JAXE_DESCRIPTOR_RANGES` | Dynamic heaps with at least 4,096 usable slots hand out 64-slot ranges for requests up to 32 slots. Threads share 32 independently locked lanes. A worker returns an undersized tail before refilling. Under pressure the heap recovers unused tails across lanes and remembers failed contiguous sizes until a release. Issued slots still retire with their lists. |
| `JAXE_STORAGE_LANES` | Enqueue stages requests and statuses per DirectStorage queue. Each queue indexes its destination ranges once and keeps them protected through completion or cancellation. Submission, capacity waits, cancellation and completion still serialize with the scheduler. |
| `JAXE_UPLOAD_BUDGET` | Fresh texture events share a 32 MiB per-frame and 64 MiB outstanding COPY limit. A completed COPY fence returns outstanding credit. An over-limit drain uses graphics so required uploads still run. These limits apply only to dedicated texture COPY traffic. |
| `JAXE_BARRIER_BATCHES` | Consecutive single-texture barriers can join through COMMON when range, resource, access and full sync match. Global scopes, discard, undefined layouts and round trips stay separate. Automatic folding looks for eligible texture pairs or consecutive full waits and keeps ordinary list closes on recording workers. Set `JAXE_FOLD_BARRIER_LISTS=1` for full prelude folding with deferred closes, or `0` for no folding. |
| `JAXE_PAGE_SHARDS` and `JAXE_BATCH_ALIASES` | GPU page lookups use 16 shards with an epoch check during remaps. OS mapping changes keep their existing writer lock. Contiguous aliases share a protection call with individual retries on failure. The two switches are independent. |
| `JAXE_FRAME_GATE` | The first nonempty title submission after a native frame signal checks the oldest frame allowed by the existing flight depth. Successful waits reuse a thread-local event. A timeout discards that event and leaves the presenter fallback available. Requires native frame fences. |
| `JAXE_OVERLAP_OVERLAY` | While recording an eligible native frame copy, a worker prepares uploads for changed visible panels. Unchanged panels skip the worker handoff. The worker reuses its job and completion channels. The presenter joins it, rechecks the panel generation and records GPU commands in order. Readbacks, frame warp, composed output and unavailable workers use the existing path. |
| `JAXE_WC_AVX2` | The direct graphics feed checks its permanent GPU upload mapping once for write combining. On AVX2 CPUs, nonoverlapping writes of at least 64 KiB aligned to 64 bytes within that mapping use streaming stores. Temporary buffers, unverified mappings and short tails use the guarded scalar path. The first successful streaming write is logged. |
| `JAXE_BC7_PACKED` | On BMI2 and AVX2 CPUs the BC7 strip decoder can extract packed index bits and reconstruct 16 deltas together. Small compatible chunks still try the fast library first. Wide decoding can select strips directly from 256 KiB of output. `JAXE_BCPACK_SCALAR=1` disables the vector path and an explicit `JAXE_BCPACK_FAST=1` keeps library-first dispatch. |

## Memory that stays for the next street

`JAXE_KEEP_MEMORY` is **off by default** and stands apart from the group above. Every call that commits memory or gives it back takes a lock of Windows over the whole process, and the first touch of a page on any thread probably waits for it too. While streets load the game's own thread makes those calls. The switch takes them away from it. Restart after changing it.

| Value | What stays | Bound with more than 20 GiB installed | With 16 GiB |
|---|---|---|---|
| `arena` | Streamed memory the game gave back, for the next chunk | 512 MiB while 8 GiB are free, 256 MiB while 4 GiB are | 256 MiB while 4 GiB are free |
| `pages` | Pages of loaded textures that nothing reads any more | 512 MiB while 8 GiB are free | None, they go back at once, but not on the game's thread |
| `reads` | Idle [read buffers](mip-read-buffers.md), rounded up by an eighth at most so that more reads find one | 256 MiB while 8 GiB are free, else 64 MiB | 64 MiB |
| `heap` | Freed pages of the write-combined heap, committed outside its lock where they are missing | 64 MiB while 8 GiB are free, else 32 MiB | 32 MiB |
| `1` | All four | | |
| `auto` | `arena` and `pages` | as above | Nothing at all |
| `0` | Nothing | | |
| `count` | Nothing by itself. Beside other words or alone it counts the calls | | |

Free means the smaller of free memory and free commit, with what is kept here counted as free (textures' pages only as memory, their commit stays). Under 4 GiB nothing stays but the read buffers of before. To keep more again takes 512 MiB over a step, so that another program that moves about it does not make all of it come and go. `arena=1024` keeps that many MiB whatever is free, for trials. What is over a bound, and every read buffer let go of, goes back in pieces of at most 256 KiB on the thread `jaxe-give-back`, which rests for as long as it was in calls, each time that comes to a millisecond. What would come to more than 128 MiB over a bound goes back where the game lets go of it, as without the switch, so nothing piles up when the thread cannot follow or does not run. If Windows refuses to commit memory, everything goes back at once and it is asked again.

With `count` among the words, or with `JAXE_FRAME_TRACE` set to a number, the log has a line `memory calls` every ten seconds: how many calls, how many bytes and how long, for each kind of call and for the game's threads, its main thread, the engine's and the one that gives back, with the longest call and its thread. `streamed_not_there_mib` against `streamed_handed_out_mib` tells how much still had to be committed.

For a decision compare `count` with `arena,pages,count` on the same route: frames of 25 ms and more, the time of these calls on the game's threads, objects drawn, and memory and commit after an hour. Coroq kept 2 GiB for a time and saw reads queue up and fewer objects drawn on a fast road. At 512 MiB it did not.

## Read ahead on a hard disk

In the mission "Feng Shui" the game can end at **New Game** in the game on the console, where its files lie on a hard disk: a script goes on before `pack\shared_minigame000` (1 GB) is read. On such a drive Jaxe reads that folder into Windows' file cache before. It begins once the camera has been near the console in Jason's house for ten seconds, or as the game begins to read the folder, and runs only while the game has no reads of its own. Nothing is read ahead on an SSD, with less than 3.2 GB of free memory or in a benchmark. Look for `read ahead:` in the log. `JAXE_READ_AHEAD=0` turns it off.

`JAXE_SLOW_DRIVE=shared_minigame000:15` lets a fast drive read that folder as a hard disk would, for a test: 15 ms to each place, 120 MB/s from there, and nothing for what was read before.

## Validation before merging

Use matched release builds, the same save, 24 command-list workers, the same graphics settings and equivalent cache states. Changes to decoder sources can invalidate decoded data. Compare the normal launch and the disabled group against baseline, then isolate one experiment at a time. Check busy streets, rapid streaming, repeated traversal under VRAM pressure, a roomy control and a long session. Separate timing runs from captures.

Record FPS, frame-time percentiles through p99.9, 100 ms and 500 ms hitches, dropped draws, input response, peak and live memory, GPU faults and freezes. Check for missing textures, geometry, pedestrians and drivers, stale overlays, broken screenshots, resize problems and frame-generation regressions. Confirm actual activity at the consumer before attributing a timing difference to a switch.

The first deferred wait, deferred transition, COPY budget fallback, merged transition and retired placed texture emit log messages. An enabled switch alone does not establish that its workload ran.

## Fast driving experiments

This test branch selects the following three switches independently of the group above. Auto uses the processors visible to Jaxe, regardless of vendor or model name.

| Visible CPU | Real-time FIFO | Early reader boost and worker cooperation |
|---|---|---|
| Up to 12 logical processors, including 6C/6T and 6C/12T | On | On |
| More than 12 logical processors with up to six physical cores in the fastest class | On | On |
| Other CPUs, including larger systems without usable topology data | On | Off |

A six-thread system normally uses two storage workers and a twelve-thread system uses three. On single-group Windows hosts the automatic storage, list and pipeline pools respect the process affinity mask. A smaller process budget can reduce the launcher’s automatic storage count. Systems with fewer than eight logical processors normally record lists directly, so only pipeline workers can yield capacity there.

To override Auto, open **System → Diagnostics → Advanced switches**. Set a switch to `0` to disable it or `1` to request it. Remove the entry or set it to `auto` to restore detection. Restart after changes. To compare with the previous scheduler, set all three to `0`.

| Switch | Behavior | Evidence of activity |
|---|---|---|
| `JAXE_STREAM_FIFO=1` | Select the oldest submitted real-time head. A pending status already polled by the game can pass up to three times before the oldest gets its turn. Existing staging bypass and other priority classes still apply. Completion can be out of order. | In storage waits, compare `fifo_starts_total` and `polled_passes_total` over the drive. |
| `JAXE_STREAM_GUARD=1` | On eligible automatic pools the lead reader requests above-normal priority after 8 ms for high and real-time reads or 25 ms otherwise. It restores priority after execution. | `early_boosts_total` counts requests in the additional window before the ordinary 10 or 30 ms threshold. Check for priority errors. |
| `JAXE_STREAM_COOPERATE=1` | On those same pools, during execution of high or real-time reads queued at least 8 ms, one automatic list worker can yield once per job and one pipeline worker in a pool of two or more can defer background work. Requested pipelines stay eligible. | Check `late_stream_reads`, `list_yields` and `compile_reserves` in optimization work reports. |

Fixed storage priority or a manual storage worker count disables the two CPU experiments. Explicit list worker counts disable the list yield. A worker count chosen by the launcher stays automatic. Check the effective switches and visible core count in the `stream scheduling` log line.

Compare one switch at a time against the same prepared route. Include slow traffic, a fast drive followed by a stop, and a pass that continues at speed. Record time to sharp road markings, storage wait tails, freezes, audio, input and frame times. Compare `JAXE_NOTED_LISTS=0` separately to test recording contention. Preserve prewarming and use separate prepared cache copies. No gameplay improvement has been established.

Design references include VODKA 19c68e65, 16e2d10a and e06be485. Jaxe retains its three weighted classes and existing worker counts.
