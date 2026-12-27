# Bounds for incomplete frame evidence

**A normal engine log cannot say which work delayed a present.** Every signal in a `frame trace` row comes back `unattributed`, because no row names a submission, a start time or a wait. Given named records, [bounds.py](bounds.py) turns partial evidence into a safe range: how much earlier a present could complete if one recorded cost vanished or shrank by 10%. No engine code, default or score changes.

**Records of the GPU alone would not be enough either.** On synthetic frames, no exposed cost is proven until the sends of the CPU are recorded and every submission is known to be listed ([table](#what-each-level-of-evidence-can-decide)).

Everything below is source analysis or a synthetic result. No driver, GPU or gameplay was measured. Nothing here converts to FPS.

| Check | Synthetic result |
|---|---|
| Complete graphs against [exposure.py](https://github.com/sak0a/bunt/pull/25) | 11,576 values on 78 graphs are equal, including all 18 schedules of #23 |
| Every feasible timeline of 1,478 small files | 2,218 ranges, none too narrow. Both ends are exact in 2,017 |
| The same for 39,537 more files (`--sweep`, below) | 59,217 ranges, none too narrow. 463 files had too many timelines to list |
| Parts deleted from 300 complete graphs, and from 40,000 more by `--sweep` | 20,394 and 2,735,730 ranges, all contain the answer for the whole graph |
| One field, claim or record left out of a file | 6,616 files, no range became narrower and none was refused |
| One dependency deleted without notice | exposure.py accepts 15 of 88 deletions in `steady ahead`. In 4 its answer changes silently. The bounds contain the right answer each time |
| Files with one altered value | 275 refused, and none of them had a feasible timeline |
| 41 deliberate bugs in bounds.py | All caught |

## Run

~~~sh
python3 -B -m unittest discover -s reports/frame/bounds -v
python3 -B reports/frame/bounds/test_bounds.py --sweep 100000 120000
python3 -B reports/frame/bounds/bounds.py example.json
python3 -B reports/frame/bounds/bounds.py --trace private/stderr.log
python3 -B reports/frame/bounds/bounds.py --run private/run-folder
python3 -B reports/frame/bounds/cuts.py
python3 -B reports/frame/bounds/cuts.py --shift 200 > private/route.txt
~~~

Python 3.11 or later and Git suffice. The suite takes about a minute and a half, 1,000 seeds of `--sweep` about half a minute. The table covers seeds 100000 to 119999 and 200000 to 219999. `exposure.py` and `triage.py` (#25), `frame_tails.py` (#4) and `schedule.py` (#23) are reused, not copied. They load from the checkout, else from the pinned commit in Git. If that is missing, the error names the `git fetch` to run. `--evidence FOLDER` and `--tails FILE` override. Keep real logs and reports private.

## Input

[example.json](example.json) shows most records. Times are whole numbers in `unit` (`us` or `ticks`), or `[earliest, latest]` with `null` for an open side. `?` marks what may be left out.

| Field | Content |
|---|---|
| `submissions` | `id`, `queue`, `ordinal` on that queue, `frame`? |
| `spans` | `submission`, `start`, `end`, `id`?. All a submission ran on its queue, or leave the span out. A span with only `id` and `queue` stays unattributed |
| `signals` | `queue`, `fence`, `value`, `submission` |
| `waits` | `by`, `queue`, `fence`, `value`, `satisfied`? (a note, it changes nothing) |
| `presents` | `id`, `number`, `end`, `start`?, `frame`?, then `flown` (a submission or `{"queue","fence","value"}`) or `queue` with `ordinal`. An instant present has `start` = `end` |
| `cpu` | `id`, `thread`, `start`, `end`, `kind` (`work` or `wait`), in program order |
| `edges` | `from`, `to`, `lag`? (fixed hidden work in between) |
| `releases` | Something outside this file, such as a timer: `event`, then `at` with `clock` (`cpu` or a queue), or `"decided": true` if it is known to have set the start |
| `latency` | Per lane, the longest delay between the end of a start's last cause and the start |
| `unknown` | `id`, `lane`, `start`, `end` of a known gap |
| `clocks` | Per lane `{"same_as"}` or `{"pairs": [{"clock","cpu","err"}], "drift_ppm", "rate"?}` |
| `pacing` | `"immediate"` or `{"period","phase"}` |
| `complete` | What is fully recorded: `lanes`, `work:L`, `waits:L`, `releases:L`, `signals:Q` or `event:ID` |
| `start`, `candidates` | Window start (0), and which events or groups of events to test |

**What is left out counts as unknown and never narrows a range.** A present without `start` began at any time up to its end. A release without `at` came at any time. A lane without `latency` may start late by any amount, a queue without `clocks` is uncalibrated and a file without `pacing` may sit on any display grid.

**Claims in `complete` are trusted, so leave a class out unless the recorder guarantees it.** A false claim can turn an unknown cost into a confident `hidden`. The engine drops waits that were already satisfied ([Host::order](../../../crates/jaxe-gpu/src/host.rs)), so logs of performed waits never justify `waits:L`. Work that nobody recorded makes `work:L` false unless a `lag` edge marks it.

The records also have to follow these rules, which no check can confirm:

- One file covers one device lifetime. Ordinals and fence values do not restart.
- Each fence has its own name. The graphics queue signals several, and their values overlap.
- Clock pairs lie on both sides of the recorded times. A clock that stepped after its only pair goes unseen, so the result prints a note.
- Presents complete one after another. A display grid holds back a present's start, not its end.
- Threads and other lanes without a clock use the CPU clock. Queues never do.
- No listed event could start before the window `start`.

Repeated, malformed and contradictory records are refused. So is a start that nothing can explain, and any result whose lower end would exceed its upper end. A contradiction that needs two starts compared at once can still pass.

## Output

| A present joins its submissions as | Meaning |
|---|---|
| `one-to-one`, `many-to-one` | Every wait behind the present is on record, so the set is whole |
| `partly known` | The last submission is certain. An unrecorded wait may add others |
| `delayed` | What it showed belongs to an earlier frame |
| `ambiguous`, `missing` | Candidates only, or nothing |

Only identity, a queue position or recorded edges join them. Order and closeness in time can rule a submission out but never select one.

| Status | Meaning for one candidate and one present |
|---|---|
| `hidden` | The present cannot move in any timeline that fits |
| `exposed` | It moves in all of them, by at least the lower end |
| `bounded` | It may not move, and can move by less than the full cut |
| `unknown` | Anything from nothing to the full cut fits. `needs` lists facts that would settle it, none of them spare |
| `unattributed` | The present or the span has no identity |

`facts` tries answers to one missing fact at a time and reports those that decide a result, flip it both ways or swap the top two costs. In the example, the send time on `comp` alone decides whether `shadow` and `hud1` delayed `p2`. An effect it does not list may still exist. Never add up rows: each assumes only that cost changed.

## Why the ranges hold

A start equals the latest of its causes plus a delay of its own. Causes are dependencies, dependencies plus fixed hidden work, fixed outside releases or the window start. All costs, delays and releases other than the cut stay fixed.

1. Timestamps, clock pairs with error and drift, queue order and waits are limits on time differences. Shortest paths give the tightest range of every gap between a possible cause and a start. A negative cycle is a contradiction.
2. **Upper end.** A start cannot move further than any recorded cause allows (largest gap plus that cause's movement), nor further than the causes that could have been last, nor past the window start.
3. **Lower end.** A start moves at least as far as the least of smallest gap to the last cause plus movement, over every cause that may exist. An unrecorded outside release makes that zero.
4. Dependencies have no cycle, so both follow by induction from the first event. A display grid rounds movement to whole periods.

Ranges can be too wide where one unknown affects several gaps, since each gap takes its own extreme. Unknown pacing always gives a lower end of zero.

## What each level of evidence can decide

30 synthetic windows of three frames, two queues and one CPU thread. Every start follows its last cause 1 to 20 us late, and `latency` is 20. The counts are pairs of a cost and a present whose true answer is known.

| Recorded | Exposed pairs proven | Hidden pairs proven |
|---|---:|---:|
| Submissions, GPU times, clock pairs and `flown`, nothing claimed | 0 of 1,185 | 6 of 353 |
| Also the waits that were performed | 0 of 1,185 | 6 of 353 |
| Also CPU spans with sends, `work` and `releases` claimed | 1,099 of 1,185 | 348 of 353 |
| Also the satisfied waits, everything claimed | 1,185 of 1,185 | 353 of 353 |

No range missed the truth. Without any `latency` the third row falls to 1,084 and 345, and the last stays complete. **A `latency` that is too short is worse than none:** at 0 all 30 files of the last two rows are refused. No measured value exists here. These rates describe the generator and promise nothing about real frames.

## What the engine would have to record

No log holds these records today. `bounds.py --trace` prints the list with source locations.

1. Per present: title number, frame token, the submission it showed (`flown`), path taken and interval.
2. Per submission: number, queue, first and last GPU tick, and whether every list was timed.
3. Per fence signal: fence, value and submission.
4. Every wait with its target, including those skipped as satisfied.
5. Per CPU thread that sends work: its spans, sends and the waits it slept in.
6. Clock pairs per queue on both sides of the window, with a read bracket. `queue_clock` reads one pair today and drops the CPU half.
7. Counts of dropped rows and untimed lists, so `complete` can be stated truthfully.

**Part of this is already taken and then thrown away.** [cardzones.rs](../../../crates/jaxe-gpu/src/cardzones.rs) reads GPU ticks of lists on the graphics and compute queues, in one frame of sixteen by default and in every frame with `JAXE_CARD_TIMES=1`. It also notes a submission number, the queue clock just before the send and which kinds of wait stood ahead. All of it ends in sums or profiler zones. The submission a present showed, wait targets, clock pairs, the copy queue and coverage are missing.

## Preselected route cuts

Cuts are 200–400 m and 600–800 m against 3,000–3,200 m, 4,200–4,400 m against 4,400–4,600 m, and 1,000–1,200 m against 800–1,000 m. This is arithmetic on synthetic frames ([cuts.py](cuts.py)).

- **One lap a process cannot tell a costly place from a first crossing.** Both give identical bin means and P99 in every arm, so agreement between arms adds nothing on this question.
- **A bin's mean can fall while its P99 rises.** With 300, 600 or 1,200 frames, the slowest 4, 7 or 13 set P99. If the rest gain `a` and those lose `h`, the mean falls whenever `h` is below 74, 84 or 91 times `a`. `compare.py` asks for 1,000 intervals and 60 seconds before judging tails, which one 200 m bin at 20 m/s does not reach.

| Drives | No drift | Steady drift | Any drift with elapsed time |
|---|---|---|---|
| 1 lap, also with a second run shifted or reversed | neither | neither | neither |
| 2 laps | place and first crossing | first crossing | neither |
| 3 laps | both | both | neither |
| 2 laps, plus 2 laps started one bin further on | both | both | both |
| 3 laps, plus 3 laps started half a lap on | both | both | neither |

The last column assumes both runs drift alike. Then only places that the two runs pass at the same elapsed time can be compared, so **the second start decides which cuts can be answered.** On the default lap of 4,698.6 m, 200 m works for all four cuts. Half a lap works for none, and starting at another waypoint of the route leaves at least two cuts open. The first two cuts then need 14 and 12 comparisons in a row, which adds noise. `cuts.py` prints this for each start. Streaming that repeats on every lap counts as place, not as first crossing.

**Smallest useful set:** two processes with `JAXE_DRIVE_LAPS=3`, one on the default route, one with `JAXE_STREET_ROUTE` set to the file from `cuts.py --shift 200` and `JAXE_DRIVE_UP=6` (street routes default to 1.5). Repeat both with a warm and a fresh `JAXE_CACHE_DIR`. A reversed route also turns the camera around, so it is no clean control. The log holds no place per frame. `cuts.py --run FOLDER --start-m M` derives place (to about 2.5 m at 20 m/s) and lap from time at constant speed. The checker accepts one lap only, so these runs are diagnostic and cannot be scored. The log names the route in `route_blake3`, but `compare.py` and `frame_tails.py` do not compare it, so keep the two routes apart.

**Related drafts.** [#46](https://github.com/sak0a/BUNT/pull/46) finds the longest present intervals of a stretch in one completed lap and generates shorter loops. It answers where and when, `bounds.py` asks which cost. A shorter loop changes what was streamed before, so it does not replace the shifted full route. [#43](https://github.com/sak0a/BUNT/pull/43) suspects that two shader variants are first used near 280 m, inside the first cut. Three laps would test that: a first use costs time on lap 1 only, a costly place on every lap.

`cuts.py --ranks FILE --from COLUMN --to COLUMN --value COLUMN --group COLUMN` confirms only which bin of each cut ranks higher. No branch specifies such a file, so it takes column names instead of guessing. It needs both bin edges in metres, one metric and a column that separates arms or runs.

## Limits and removal

Contention, clock speed changes, cache effects and polling loops are outside the model. `may_overlap` lists work on other queues that could change speed. Windows are limited to 300 events and the search for deciding facts to 40. Removing this folder removes everything.
