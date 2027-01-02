# Small effects within one lap: BUNT_TURNS

Two laps of one build differ by 0.3 to 0.5 FPS, so an A B B A block of laps cannot show what gives less than about 1 %. `BUNT_TURNS` switches one feature off and on every 32 frames within a lap, so both states meet the same street. On synthetic frame times one lap finds about 0.15 ms and four laps about half of that. What a real lap can tell is the first thing to measure (steps 1 and 2).

It answers "what does this give a frame". It does not judge p99.9, single hitches, memory, start-up or anything that is decided when a resource is made. Those keep the [A B B A drives](../.agents/skills/bunt-performance/references/protocol.md), and a default needs them too. It needs pictures of both states as well: another port once measured +1.2 % for a change that partly came from a missing palm.

## On the Windows PC

Use a build with the performance log, a warm cache, no frame limit, no VSync, no frame generation, the HUD hidden, and the game in front for the whole lap. Leave `BUNT_GPU_TIMING`, `BUNT_ROTATE` and other diagnostics unset.

```powershell
cargo build --locked --release -p bunt-engine --features bench
$turns = '.agents/skills/bunt-performance/scripts/turns.py'
```

1. **How long should a turn be?** Lay false turns over one or more clean laps you already have. Nothing is started. The table shows how often chance alone would have been reported, and how fine a lap can tell.

   ```powershell
   python -B $turns --placebo D:\ab\A1 D:\ab\A2
   ```

2. **Does the method hold here?** One lap with two equal states. The answer has to be `SAME_CLEAN`.

   ```powershell
   $env:BUNT_TURNS = 'same'      # beside BUNT_PERF_LOG=1 and the settings of a scored drive
   # one lap of the built-in drive, with its folder as the protocol has it:
   # tp-log.txt, done.txt, profile.txt, logs\perf-*.csv
   python -B $turns D:\ab\same1
   ```

3. **The feature.** One lap, and more if the answer is not resolved. Laps of one feature with the same settings are pooled.

   ```powershell
   $env:BUNT_TURNS = 'barriers'
   python -B $turns D:\ab\barriers1
   python -B $turns D:\ab\barriers1 D:\ab\barriers2
   Remove-Item Env:BUNT_TURNS
   ```

If the runner keeps the game visible but never in front, for every lap, add `--background` to each of these commands. The answer is then `REVIEW` with a finding that holds for equal conditions only. In step 2 the finding has to be `SAME_CLEAN`.

In the launcher set the same variable under Advanced variables. `BUNT_TURNS=barriers,48,12` asks for turns of 48 frames, 12 of which do not count (32 and 8 otherwise). A fourth number is the seed. Leave it out so that each lap draws its own order. The log says `by turns: feature=...` once, or why it was not done.

## The answer

```text
FASTER: barriers, 125 blocks of 4 x 32 frames (8 of each left out), 1 lap(s)
  frame time       A  14.173 ms, B -0.394 ms (98 %: -0.533 to -0.249): less
  over 18.5 ms     A    11.1 of 1000, B -2.4 (99.5 %: -9.9 to +4.3): not resolved
```

(An example from synthetic frames.) A is off, B is on. The frame time counts a frame of the slowest hundredth as much as the limit of that hundredth. The second line counts how many frames of each state lie over that limit. The mean with all stalls, p95 and p99 follow with their ranges.

**`FASTER` has to hold in every one of these ways:**

- The frame time is less.
- The mean over all counted frames, every stall included, is less too. The percentage in the report comes from this mean.
- B does not have clearly more frames over 25 or 50 ms.
- With the guard frames counted B is still quicker.
- B is still quicker when it is charged with what A turns take longer straight after it. Work that B only puts off makes B quick and the next A slow, which looks like a gain twice over.

| Answer | Exit | Meaning |
| --- | --- | --- |
| `FASTER` | 0 | All of the above |
| `SAME_CLEAN` | 0 | `same` found nothing |
| `SLOWER` | 1 | B takes more time with or without its stalls, or has more slow frames or stalls, even where its usual frame is quicker |
| `INVALID` | 2 | Shader or pipeline work in the lap, focus lost, an unknown or changed drive setup, a frame limit, laps that differ in anything else, turns that do not fit the frames, or a feature nothing asked for |
| `NOT_RESOLVED` | 3 | No difference that this lap can tell. The report says how large one could still hide. This is not "no effect" |
| `REVIEW` | 3 | A result with a reason not to believe it yet, or laps in the background |

With `--background` the best answer is `REVIEW`, as in `compare.py`. The first line and `finding` in the JSON then hold what was found under equal conditions. `SLOWER` stays `SLOWER`.

Reasons for `REVIEW`:

- **Stalls.** B is quicker without them, and with them the lap does not show it, or B clearly has more of them. Such a feature is not a gain for play. Another lap tells which.
- **Work put off.** A turns are slower the more turns of B came just before, or the lap is too noisy to rule that out. Pool two to four laps. One lap rarely rules it out for less than 1 %.
- **Carry-over.** A turn still shows the one before it, or what the switch itself costs. Use longer turns and more guard frames.
- **Draws.** B records another number of draws than A. For `empty` that is the point. For anything else look at the picture first.
- **Rare.** The feature is asked for in less than half of the frames. Compare whole laps.
- **`same` found something.** Trust nothing from this setup until that is explained.

How often one lap of 8,400 synthetic frames gave which answer, in percent. Frames after each other are independent ("white"), depend on each other for a hundred frames, or come with bursts of slow ones:

| What B does | white: FASTER / SLOWER / REVIEW | dependent | bursts |
| --- | --- | --- | --- |
| Nothing | 0.5 / 1.6 / 2 | 0.5 / 1.6 / 2 | 0 / 1.8 / 5 |
| 0.5 % quicker | 54 / 0 / 19 | 4 / 0 / 7 | 2 / 1 / 8 |
| 1 % quicker | 93 / 0 / 7 | 21 / 0 / 20 | 8 / 1 / 18 |
| 0.5 % quicker, four laps pooled | 97 / 0 / 3 | 27 / 0 / 22 | |
| 0.25 ms quicker, 0.4 % of its frames 120 ms longer | 0.3 / 92 / 8 | 0 / 90 / 10 | 0.5 / 70 / 21 |
| 0.1 ms quicker, 0.15 % of its frames 100 ms longer (a loss) | 1 / 6 / 90 | 0 / 12 / 40 | 1 / 9 / 29 |
| 0.2 ms quicker, 0.2 % of its frames 60 ms longer (a gain on average) | 26 / 25 / 49 | 8 / 21 / 68 | 2 / 18 / 45 |
| Puts 0.15 ms a frame off, paid in the first frame of the next A | 0 / 0 / 100 | 7 / 0 / 49 | 3 / 1 / 30 |
| The same, paid in its guard frames | 0 / 0 / 100 | 4 / 0 / 45 | 3 / 0 / 23 |
| The same, paid over that turn | 0 / 0 / 100 | 6 / 0 / 93 | 6 / 0 / 54 |

Two things stay out of reach. Work that is paid slowly, over all A turns up to the next B, still gives `FASTER` in 57 % of the dependent laps, and work paid evenly at any time cannot be told from a gain at all. For a feature that moves work in time (`relay-each`, `upload-ahead`) a gain needs whole laps as well. And a stall that comes less than about six times a lap in B alone is not "clearly more".

Repeat a lap before believing a small gain.

## What can take part

| Name | Its own switch | A (off) | B (on) |
| --- | --- | --- | --- |
| `same` | | nothing | nothing |
| `barriers` | `BUNT_GROUP_TRANSITIONS` | groups of transitions of neighbouring lists stay apart | they become one |
| `barrier-groups` | `BUNT_BARRIER_GROUPS` | a call for each transition of a legacy barrier call | one call |
| `narrow-sync` | `BUNT_BARRIER_NARROW_SYNC` | global barriers wait as widely as the title says | for the stages their accesses name |
| `cross-dedup` | `BUNT_BARRIER_CROSS_DEDUP` | layouts are stated again | left out where they hold |
| `window-barrier` | `BUNT_WINDOW_BARRIER` | a barrier ahead of each distant window draw (`each`) | one ahead of a run |
| `exposure-wait` | `BUNT_EXPOSURE_WAIT` | no wait ahead of the exposure's counts. The picture can turn white if the card shows that fault | the wait |
| `live-pages` | `BUNT_RT_LIVE_PAGES` | all pages of the table of bottom levels are read again | those that changed |
| `persistent-tables` | `BUNT_PERSISTENT_TABLES` | each batch of top-level builds uploads that table | it is kept on the card |
| `refresh-pages` | `BUNT_REFRESH_PAGES` | a write to title memory sends all gathered refreshes first | those of its pages |
| `upload-ahead` | `BUNT_UPLOAD_AHEAD` | texture uploads go in one batch | a finished part goes first |
| `pieces-in-place` | `BUNT_PIECES_IN_PLACE` | streamed pieces are read by the kernel | where they are |
| `relay-each` | `BUNT_RELAY_EACH` | a landing takes all the card has run | it ends at the first fence signal |
| `placed-rows` | `BUNT_PLACED_ROWS` | the rows are read back from the card | given from what was kept, as without `BUNT_TURNS`. Rare: its gain is in single long frames, so compare laps |
| `empty` | `BUNT_EMPTY_GRIDS` | empty draws and dispatches are recorded | left out |
| `skip-clwb` | `BUNT_SKIP_TITLE_CLWB` | the title's loop that writes cache lines back runs | left out for memory we feed (`=all`: for all) |
| `feed-changed` | `BUNT_FEED_CHANGED` | the title's lasting data goes to the card whole each frame | the pieces somebody wrote |
| `upload-used` | `BUNT_UPLOAD_USED` | a buffer goes up whole at a write lock's close | as far as it is used |
| `upload-ranges` | `BUNT_UPLOAD_RANGES` | the same | it is compared, its unchanged ends stay |
| `table-changed` | `BUNT_TABLE_CHANGED` | the title's table for the card is copied whole | its changed entries. Set `BUNT_UPLOAD_USED=1` for both states, or the copy still goes up whole |
| `slot-spread` | `BUNT_SLOT_SPREAD` | all view slots the title freed go back to its pool as soon as they may | a burst goes back in parts. Its gain is in single long frames, see below |
| `heaps-apart` | `BUNT_HEAPS_APART` | a heap gets its memory inside `CreateHeap` | it is asked for apart, and only the heap's maker waits. Rare: its gain is in single long frames, see below |
| `kept-answers` | `BUNT_KEPT_ANSWERS` | a thread remembers the last 4 places of the graphics heap it asked about | and the last 16 of it and 16 other buffers |
| `fed-heap-bytes` | `BUNT_FED_HEAP_BYTES` | a write into the graphics heap keeps others off the 64 KiB around it, and off its own 128 bytes as well | off its own 128 bytes |
| `fed-heap-pieces` | `BUNT_FED_HEAP_PIECES` | a write of 256 KiB or more into the graphics heap, as of the title's lasting data once a frame, keeps others off all of its range until the last byte is out | off one 64 KiB of it after the other |
| `join-parts` | `BUNT_JOIN_PARTS` | each part of a list behind a wait for a value is a submission of its own, and a call's first lists go in up to three | those whose waits are met go with the part ahead of them, while the card has other work |
| `batch-signals` | `BUNT_BATCH_SIGNALS` | a submission is cut behind each write another queue may wait for | one call and one signal, for which that queue waits longer |
| `used-cuts` | `BUNT_CUT_USED_WRITES` | a submission is cut behind each write another queue has ever waited for | only where that queue starts sooner by it |
| `table-copies` | `BUNT_TABLE_COPIES` | each copy of a single view writes the record and takes the lock over its heap's slots | one that changes nothing does neither |
| `async-passes` | `BUNT_ASYNC_PASSES` | the title sends the passes of its own choice to its compute queues, to run beside the drawing | it sends those of the switch, which has to be set: a hexadecimal number with a bit for each |
| `task-counts` | `BUNT_TASK_COUNTS=1` | a task of the title's that ends runs the title's step, and one that starts writes all of the table | only what changes of the table is written |
| `wait-predict` | `BUNT_WAIT_PREDICT=1` and `BUNT_WAIT_SPIN_US` | a thread looks for all of the time before it sleeps | for 3 us where its waits for the object were long |
| `overlay`, `present`, `wc` | `BUNT_OVERLAP_OVERLAY`, `BUNT_SPLIT_PRESENT`, `BUNT_WC_AVX2` | the older path of [frame diagnostics](frame-lab.md) | the newer |

`feed-changed` and `upload-used` close pages to writes and the first write to one faults. What was closed in a B turn still faults in the A turn after it, and `upload-ranges` keeps its images in both. So A costs a little more than the feature switched off for good, and the gain found here is a little too small. If one of them is found equal, compare whole laps before giving it up. On an RX 6000 the launcher's profile has the compare of `upload-ranges` on for copies that are not written in place: there A is not what is played.

`task-counts` needs `BUNT_TASK_COUNTS=1` beside it: the two steps are placed before the title starts, or not at all. The title's loop at a start is gone then, and A writes as much as it did but 32 bytes at a time in place of 16, so what is found here is a little too small.

`slot-spread` leaves nothing behind that makes the next turn wrong: both states use one queue and judge alike which slots are ready. But a burst that B has begun to spread is finished by the first frame of the A turn after it, which does not count, so the lap flatters B. Ask for long turns, `BUNT_TURNS=slot-spread,256,64`: after 64 frames less than 2 % of a burst is left. Such a lap can only say what the spreading costs the usual frame. What it is for comes too rarely: in 2.3 hours of one session three traced frames of 100 ms and more had their time there. Six in one state against none in the other are the least that is no chance (two-sided, 3 %), and that would be some 70 drives of 4 minutes for each state. So compare whole laps by the lines `slow submission begin` whose `slots_us` and `lingers_us` together are the larger part. Both belong to it: a slot that waits longer also lingers longer. A bench build writes them from 5 ms on. Two builds had 14 and 18 in their warm-ups on that PC. Count those of the first A lap: the same rule of six says how many blocks of A B B A it takes, and with six and more in a lap one block is enough. It shows that the stand is gone. Whether p99.9 and the frames over 50 ms moved is reported beside it, and is no proof with so few of them.

Whole laps made it the default, so B leaves the switch unset now and A is `BUNT_SLOT_SPREAD=0`. An RX 9070 XT over the city at 60 m/s, six laps of two such blocks:

| | on, three laps | off, three laps |
| --- | --- | --- |
| Submissions of 5 ms and more, mostly for the slots | 0, 0, 0 | 8, 12, 14, the longest 9.9 ms |
| Frames over 25 ms | 28, 29, 36 | 43, 39, 55 |
| Frame rate | equal | equal |

The first line passes the rule of six. The second points the same way, but is weak alone: three laps against three fall apart like that once in ten times by chance. Not measured are other cards and one that is short of memory, where the slots go back faster than here ([slotfree.rs](../crates/bunt-gpu/src/slotfree.rs)).

`heaps-apart` leaves nothing behind that makes the next turn wrong either: whoever gets a heap gets it with its memory in both states, and nothing tells later how it was made. But a heap made in B is not made again in A, and few frames have one at all, so a lap by turns can only say that the usual frame does not suffer. What it is for shows in the log of any build, with the switch or without: `a heap was long to make` names each heap over 16 ms with the submissions the card had when its making began (`flying`) and how many were seen finished by its end (`landed`), and `heaps made by any thread` counts them. `flying` above 0 with `landed=0` time and again, without the switch, is the card standing still. With no such lines there is nothing for the switch to win.

`kept-answers` costs a little where a thread asks about more buffers in turn than it remembers. How many asks it answers is in the log of a diagnostics build, in the line `the fed heap's copy found by address per frame`.

`fed-heap-bytes` acts only where the graphics heap is written in place (the log says `one buffer in a GPU upload heap`). In such a run every write takes its 128 bytes, in A too, or a write of the last turn and one of this could meet. So A costs a few nanoseconds a write more than the switch left off. What there is to win is in the log of any build with the switch off: `writes into the title's graphics heap that waited for another writer`, with their time a frame over all threads. Under a millisecond a frame it is not worth a lap.

The line behind it, `who waited there`, has the same waits by thread: the title's update and render thread, and all others. A wait of the first two lengthens their part of the frame by itself, one of the others only if the frame waits for what they do. It also says how long a small write lasts, its store fence included. That is the same with either lock.

`fed-heap-pieces` acts where `fed-heap-bytes` does, and either can be on without the other. The same line says what there is to win: how much of the waits fell `beside a write of 256 KiB or more`, and how long those take. Both states take the same locks, so a write of the last turn and one of this keep apart.

`join-parts` writes a line for each state beside the frame rate, `host queues with parts apart` and `... joined`: calls, lists, waits and signals of the graphics and the compute queue a frame, how many of compute's waits were for graphics and for a joined submission, settles, how many parts were sent with the one ahead of them, and why the others were not. `BUNT_CARD_TIMES=1` writes it without the feature too, but do not have that on in the lap. Other lines on settles and submissions mix both states. On a card without D3D12 enhanced barriers the feature does nothing.

What the first lap has to show, `joined` against `apart`:

- At least 5 parts a frame sent with the one ahead of them, and about as many graphics calls and signals fewer. If most stay apart for `the card nearly done`, `copies back behind the part ahead` or `a refresh of what the part ahead writes`, there is no room for it here.
- No more waits on either queue, no more of compute's waits for graphics, and no more settles or time in them. More of these means that work now waits for the parts put behind it.
- Less frame time, and p99, p99.9 and the longest frame no worse. Larger submissions land later and all at once, which shows there first.
- No refused tables and no new `slow submission begin` lines.
- The same picture in both states at one place: shadows, water, particles and fire, reflections, hair, and the exposure when leaving a tunnel.

Then a lap with the D3D12 debug layer. A message that comes in the joined state alone counts, above all 527 and 538 (resource states), 1331 to 1337 (barriers) and 1350 or 1351 (old and new barriers mixed). A default needs whole laps besides.

Stop, leave the switch off and keep the log if the card is lost or reset, if the picture stands for over a second, if anything flickers, turns black or old or jumps in brightness with the state, if tables are refused that were not, or if the longest frame is clearly longer with `joined` in two laps. After a lost card do not try it again by turns.

One thing changes that no picture shows: a time stamp that the title asks of the GPU is taken as its submission lands. Two parts sent as one get the same time, and the first gets it later. Nothing found so far steers by the time between two of them.

`async-passes` needs the number in `BUNT_ASYNC_PASSES`, the title's five recording threads and hardware async compute, as the launcher sends them for an RX 7000 or RX 9000. The number for A is the title's own, `DE4F`. A pass runs with the same data either way, so the picture has to be the same. What the bits are, as far as other ports found out:

| Bits | Pass |
| --- | --- |
| `40` | ray tracing structures |
| `4` | rays of the indirect lighting |
| `1` | depth for the sun's shadow tiles |
| `200` | not known, in the last part of the G-buffer |
| `8` | light on smoke and particles |
| `8000` | lit windows of distant buildings |
| `1000`, `800`, `100`, `2000` | skinning |
| `4000`, `80`, `20` | wind |
| `400` | ocean waves |
| `2` | general work |

The title has a path of its own for `100`, `2000`, `80` and `20` too but leaves them out, so nobody has seen them on a console. Have a lap with the D3D12 debug layer before any other with one of these. `0` sends nothing there: that turn says what all of it is worth. The log line of join-parts comes in this run as well, `host queues with the title's own passes ...` and `... with the passes of BUNT_ASYNC_PASSES ...`: the compute queue's lists a frame have to differ, or the bits asked for change nothing in this scene. After 600 frames another line says which passes the last frame had and whether the title changed the word itself. An RX 9070 XT once stopped for good in a wind pass on the compute queue in another port, so watch for lost cards with `4000`.

`overlay` and `present` need the performance panel on the screen, all others want it hidden. The feature's own switch does not count in such a run. Everything else keeps its switch.

## What cannot, and why

A turn begins at a present, while the frames after it are already being recorded and sent. So every reading of the choice has to be free, whatever another thread or the reading before got.

| Switch | Why |
| --- | --- |
| `BUNT_CARD_HEAP_MB`, `BUNT_TEX_BLOCK_MB`, `BUNT_RT_WHOLE`, `BUNT_RT_TILE_AHEAD`, `BUNT_ALIAS_SHARE`, `BUNT_MIP_TILES` | Decided when a heap or texture is made. What B made is still there in A |
| `BUNT_RDNA4`, `BUNT_SHADER_OPT`, `BUNT_SHADER_WORK`, replaced shaders | Part of the shader's key. A pipeline is made once |
| `BUNT_ASYNC_COMPUTE`, `BUNT_TEXTURE_QUEUE`, `BUNT_LIGHTING_SCHEDULE` | Queues and the kind of each list are fixed at the start |
| `BUNT_SUBRENDER_WORKERS`, priorities, `BUNT_NATIVE_RENDER` | Threads and hooks are set up once |
| `BUNT_PIPELINE_GATE_DEMAND` and others of the cold cache | What B compiled, A has too |
| `BUNT_FRAME_FENCES`, `BUNT_DEFER_PRESENT`, `BUNT_FRAME_GATE` | They change how many frames are under way, which is what the guard frames rest on |
| `BUNT_DESCRIPTOR_RANGES`, `BUNT_OPT_VIEW_MIRROR` | Decided when a view heap is made |
| `BUNT_STAGE_BARRIERS` | The list's record of who wrote has to be kept from its start. Turned on halfway it takes graphics writes for compute's, and the barrier is too narrow |
| `BUNT_BARRIER_DEDUP` | Read several times in one `Barrier` call. Off at the first and on at a later one is a third way that no run uses, and it can state a global barrier D3D12 refuses. `narrow-sync` and `cross-dedup` are parts of it that are read once |
| `BUNT_FOLD_SENDS` | Read as uploads are recorded and again as they are sent. Between two answers a buffer keeps the wrong state |
| `BUNT_COPY_FIRST_USE` | Textures wait for their first use. Turned off, nobody ends that wait |

Not looked at to the end, so not offered: `BUNT_UPLOAD_BUDGET`, `BUNT_BARRIER_BATCHES`, `BUNT_BATCH_STATIC_BLAS`, `BUNT_AIM_STREAMING`.

To add one, add it to `Feature` and `FEATURES` in [turns.rs](../crates/bunt-gpu/src/turns.rs) with the reason it is free, and put `crate::turns::on(Feature::Name, usual)` where it is read. What only one state keeps up to date has to be kept in both.

## What is written

The performance CSV gets three columns behind its others, only in such a run: `turn_plan` (feature, lengths, offset, seed), `turn` (one word per frame of `present_us`: the turn and `A` or `B`, a small letter for frames that do not count, `.` where the feature was asked for, `+` where it made a difference, `-` ahead of the first turn) and `turn_draws`. `compare.py` refuses such laps. A build without the `bench` feature has none of this.

`python -B .agents/tests/test_turns.py` checks the script on synthetic laps: a known effect is found with its size, nothing is reported in at least 95 of 100 laps without one, a street that grows heavier or has a rhythm of its own is not taken for an effect, and neither a quicker frame with stalls nor work put off until the next turn is called faster.
