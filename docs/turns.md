# Small effects within one lap: JAXE_TURNS

Two laps of one build differ by 0.3 to 0.5 FPS, so an A B B A block of laps cannot show what gives less than about 1 %. `JAXE_TURNS` switches one feature off and on every 32 frames within a lap, so both states meet the same street. On synthetic frame times one lap finds about 0.15 ms and four laps about half of that. What a real lap can tell is the first thing to measure (steps 1 and 2).

It answers "what does this give a frame". It does not judge p99.9, single hitches, memory, start-up or anything that is decided when a resource is made. Those keep the [A B B A drives](../.agents/skills/jaxe-performance/references/protocol.md), and a default needs them too. It needs pictures of both states as well: another port once measured +1.2 % for a change that partly came from a missing palm.

## On the Windows PC

Use a build with the performance log, a warm cache, no frame limit, no VSync, no frame generation, the HUD hidden, and the game in front for the whole lap. Leave `JAXE_GPU_TIMING`, `JAXE_ROTATE` and other diagnostics unset.

```powershell
cargo build --locked --release -p jaxe --features bench
$turns = '.agents/skills/jaxe-performance/scripts/turns.py'
```

1. **How long should a turn be?** Lay false turns over one or more clean laps you already have. Nothing is started. The table shows how often chance alone would have been reported, and how fine a lap can tell.

   ```powershell
   python -B $turns --placebo D:\ab\A1 D:\ab\A2
   ```

2. **Does the method hold here?** One lap with two equal states. The answer has to be `SAME_CLEAN`.

   ```powershell
   $env:JAXE_TURNS = 'same'      # beside JAXE_PERF_LOG=1 and the settings of a scored drive
   # one lap of the built-in drive, with its folder as the protocol has it:
   # tp-log.txt, done.txt, profile.txt, logs\perf-*.csv
   python -B $turns D:\ab\same1
   ```

3. **The feature.** One lap, and more if the answer is not resolved. Laps of one feature with the same settings are pooled.

   ```powershell
   $env:JAXE_TURNS = 'barriers'
   python -B $turns D:\ab\barriers1
   python -B $turns D:\ab\barriers1 D:\ab\barriers2
   Remove-Item Env:JAXE_TURNS
   ```

If the runner keeps the game visible but never in front, for every lap, add `--background` to each of these commands. The answer then says so and holds for equal conditions only.

In the launcher set the same variable under Advanced variables. `JAXE_TURNS=barriers,48,12` asks for turns of 48 frames, 12 of which do not count (32 and 8 otherwise). A fourth number is the seed. Leave it out so that each lap draws its own order. The log says `by turns: feature=...` once, or why it was not done.

## The answer

```text
FASTER: barriers, 125 blocks of 4 x 32 frames (8 of each left out), 1 lap(s)
  frame time       A  14.173 ms, B -0.394 ms (98 %: -0.533 to -0.249): less
  over 18.5 ms     A    11.1 of 1000, B -2.4 (99.5 %: -9.9 to +4.3): not resolved
```

(An example from synthetic frames.) A is off, B is on. Two lines decide: the frame time, in which a frame of the slowest hundredth counts as much as the limit of that hundredth, and how many frames of each state lie over that limit. The mean with all stalls, p95 and p99 follow with their ranges and decide nothing.

| Answer | Exit | Meaning |
| --- | --- | --- |
| `FASTER` | 0 | B takes less time, and no more slow frames were found |
| `SAME_CLEAN` | 0 | `same` found nothing |
| `SLOWER` | 1 | B takes more time or has more slow frames |
| `INVALID` | 2 | Shader or pipeline work in the lap, focus lost, an unknown or changed drive setup, a frame limit, laps that differ in anything else, turns that do not fit the frames, or a feature nothing asked for |
| `NOT_RESOLVED` | 3 | No difference that this lap can tell. The report says how large one could still hide. This is not "no effect" |
| `REVIEW` | 3 | A result with a reason not to believe it yet |

Reasons for `REVIEW`:

- **Carry-over.** A turn still shows the one before it, or what the switch itself costs. Use longer turns and more guard frames.
- **Draws.** B records another number of draws than A. For `empty` that is the point. For anything else look at the picture first.
- **Rare.** The feature is asked for in less than half of the frames. Compare whole laps.
- **`same` found something.** Trust nothing from this setup until that is explained.

A lap without any effect is reported wrongly about 3 times in 100, so of ten features tried about one in four such rounds holds a false one. Repeat a lap before believing a small gain.

## What can take part

| Name | Its own switch | A (off) | B (on) |
| --- | --- | --- | --- |
| `same` | | nothing | nothing |
| `barriers` | `JAXE_GROUP_TRANSITIONS` | groups of transitions of neighbouring lists stay apart | they become one |
| `barrier-groups` | `JAXE_BARRIER_GROUPS` | a call for each transition of a legacy barrier call | one call |
| `narrow-sync` | `JAXE_BARRIER_NARROW_SYNC` | global barriers wait as widely as the title says | for the stages their accesses name |
| `cross-dedup` | `JAXE_BARRIER_CROSS_DEDUP` | layouts are stated again | left out where they hold |
| `window-barrier` | `JAXE_WINDOW_BARRIER` | a barrier ahead of each distant window draw (`each`) | one ahead of a run |
| `exposure-wait` | `JAXE_EXPOSURE_WAIT` | no wait ahead of the exposure's counts. The picture can turn white if the card shows that fault | the wait |
| `live-pages` | `JAXE_RT_LIVE_PAGES` | all pages of the table of bottom levels are read again | those that changed |
| `persistent-tables` | `JAXE_PERSISTENT_TABLES` | each batch of top-level builds uploads that table | it is kept on the card |
| `refresh-pages` | `JAXE_REFRESH_PAGES` | a write to title memory sends all gathered refreshes first | those of its pages |
| `upload-ahead` | `JAXE_UPLOAD_AHEAD` | texture uploads go in one batch | a finished part goes first |
| `pieces-in-place` | `JAXE_PIECES_IN_PLACE` | streamed pieces are read by the kernel | where they are |
| `relay-each` | `JAXE_RELAY_EACH` | a landing takes all the card has run | it ends at the first fence signal |
| `placed-rows` | `JAXE_PLACED_ROWS` | the rows are read back from the card | given from what was kept. Rare: its gain is in single long frames, so compare laps |
| `empty` | `JAXE_EMPTY_GRIDS` | empty draws and dispatches are recorded | left out |
| `skip-clwb` | `JAXE_SKIP_TITLE_CLWB` | the title's loop that writes cache lines back runs | left out for memory we feed |
| `feed-changed` | `JAXE_FEED_CHANGED` | the title's lasting data goes to the card whole each frame | the pieces somebody wrote |
| `upload-used` | `JAXE_UPLOAD_USED` | a buffer goes up whole at a write lock's close | as far as it is used |
| `upload-ranges` | `JAXE_UPLOAD_RANGES` | the same | it is compared, its unchanged ends stay |
| `table-changed` | `JAXE_TABLE_CHANGED` | the title's table for the card is copied whole | its changed entries. Set `JAXE_UPLOAD_USED=1` for both states, or the copy still goes up whole |
| `overlay`, `present`, `wc` | `JAXE_OVERLAP_OVERLAY`, `JAXE_SPLIT_PRESENT`, `JAXE_WC_AVX2` | the older path of [frame diagnostics](frame-lab.md) | the newer |

`overlay` and `present` need the performance panel on the screen, all others want it hidden. The feature's own switch does not count in such a run. Everything else keeps its switch.

## What cannot, and why

A turn begins at a present, while the frames after it are already being recorded and sent. So every reading of the choice has to be free, whatever another thread or the reading before got.

| Switch | Why |
| --- | --- |
| `JAXE_CARD_HEAP_MB`, `JAXE_TEX_BLOCK_MB`, `JAXE_RT_WHOLE`, `JAXE_RT_TILE_AHEAD`, `JAXE_ALIAS_SHARE`, `JAXE_MIP_TILES` | Decided when a heap or texture is made. What B made is still there in A |
| `JAXE_RDNA4`, `JAXE_SHADER_OPT`, `JAXE_SHADER_WORK`, replaced shaders | Part of the shader's key. A pipeline is made once |
| `JAXE_ASYNC_COMPUTE`, `JAXE_TEXTURE_QUEUE`, `JAXE_LIGHTING_SCHEDULE` | Queues and the kind of each list are fixed at the start |
| `JAXE_SUBRENDER_WORKERS`, priorities, `JAXE_NATIVE_RENDER` | Threads and hooks are set up once |
| `JAXE_PIPELINE_GATE_DEMAND` and others of the cold cache | What B compiled, A has too |
| `JAXE_FRAME_FENCES`, `JAXE_DEFER_PRESENT`, `JAXE_FRAME_GATE` | They change how many frames are under way, which is what the guard frames rest on |
| `JAXE_DESCRIPTOR_RANGES`, `JAXE_OPT_VIEW_MIRROR` | Decided when a view heap is made |
| `JAXE_STAGE_BARRIERS` | The list's record of who wrote has to be kept from its start. Turned on halfway it takes graphics writes for compute's, and the barrier is too narrow |
| `JAXE_BARRIER_DEDUP` | Read several times in one `Barrier` call. Off at the first and on at a later one is a third way that no run uses, and it can state a global barrier D3D12 refuses. `narrow-sync` and `cross-dedup` are parts of it that are read once |
| `JAXE_FOLD_SENDS` | Read as uploads are recorded and again as they are sent. Between two answers a buffer keeps the wrong state |
| `JAXE_COPY_FIRST_USE` | Textures wait for their first use. Turned off, nobody ends that wait |

Not looked at to the end, so not offered: `JAXE_UPLOAD_BUDGET`, `JAXE_BARRIER_BATCHES`, `JAXE_BATCH_STATIC_BLAS`, `JAXE_AIM_STREAMING`.

To add one, add it to `Feature` and `FEATURES` in [turns.rs](../crates/jaxe-gpu/src/turns.rs) with the reason it is free, and put `crate::turns::on(Feature::Name, usual)` where it is read. What only one state keeps up to date has to be kept in both.

## What is written

The performance CSV gets three columns behind its others, only in such a run: `turn_plan` (feature, lengths, offset, seed), `turn` (one word per frame of `present_us`: the turn and `A` or `B`, a small letter for frames that do not count, `.` where the feature was asked for, `+` where it made a difference, `-` ahead of the first turn) and `turn_draws`. `compare.py` refuses such laps. A build without the `bench` feature has none of this.

`python -B .agents/tests/test_turns.py` checks the script on synthetic laps: a known effect is found with its size, nothing is reported in at least 95 of 100 laps without one, and a street that grows heavier or has a rhythm of its own is not taken for an effect.
