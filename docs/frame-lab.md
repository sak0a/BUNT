# Frame diagnostics and recovery

See [Frame scheduling and streaming experiments](frame-work.md) for the optional scheduling paths, F10 inspection controls and offline tools.

The gameplay HUD stays unchanged. Frame diagnostics use the existing log, capture workers and offline tools. The [runtime switch index](runtime-switches.md) links each literal environment variable to its consumers.

## Check the presentation window

With normal hardware logging, look for `presentation window` after startup and on changes. Compare the client and monitor origins and sizes in physical pixels, DPI and `covers_monitor`. Move the window between screens with different scale settings, then use Alt+Enter to check each screen. Fullscreen and Borderless share the monitor-sized path. The No Signal workaround deliberately leaves one pixel uncovered. The Windows launcher theme follows app colours and keeps the game overlays dark.

The benchmark CSV records `window_foreground` once per second. A visible, non-minimized game window in front records 1, another window records 0 and an unavailable reading is blank. The launcher and unattended runner leave laps with lost or unknown focus unscored. Brief changes between samples can be missed. The offline comparison script also checks this column when present. Older captures require separate focus evidence.

To measure presentation mode, use a separate diagnostic run with the [PresentMon console](https://github.com/GameTechDev/PresentMon/blob/main/README-ConsoleApplication.md). Supply the running game PID and a new CSV path. Keep the game in front during capture. Omit `--presentmon` to read an existing trace.

```powershell
python -B tools/present_modes.py trace.csv --pid 1234 --presentmon .\PresentMon.exe --seconds 30
```

The report counts presents by swap chain and the mode Windows reported. Look for Independent Flip or Composed Flip on the game chain. Neither full monitor coverage nor tearing support proves the presentation mode.

## Reading a slow frame

Automatic tracing also captures the first continuous second of 50 to under 100 ms intervals outside the hitch cooldown. This adds at most one window per trace with up to eight preceding samples and three following samples. It leaves the next hitch and manual mark eligible. The intervals alone cannot identify a bottleneck or rule out an intentional frame cap.

The default sampled GPU report now separates RT vertex unpack, instance translation, BLAS builds, BLAS refits, TLAS builds and TLAS updates. Search for `RT GPU time`. Each figure is the sum of timestamps in the sampled lists on one queue. Sampling picks a varying frame in each block of 16. A missing stage means there was no recorded interval for it. It does not imply zero cost.

Search for `hitch attribution` to see the dominant signal, the busiest submission phase and time spent in locks, blocking, texture submission, synchronization, queue and frame waits, residency, and estimated GPU busy time. The existing `streaming` signal uses time spent waiting for residency. The surrounding `frame trace` rows include storage worker time and bytes. Workers overlap, so adding every value exaggerates frame time. Ties and weak signals stay unexplained.

A `slow submission begin` line says what the stage `begin` was made of, from 20 ms (5 ms in a bench build): `slots_us` and `returned` are view slots the title freed that went back to its pool, `lingers_us` the slots of released textures that wait for the lists that may read them (their time lies in the stage `texture_send`, and `total_us` has it too), `descriptors_us` views that waited for a texture and `objects_us` uploads into textures.

A heap that a thread had to make in need and that took more than 16 ms is told as `a heap was long to make`, with its kind, its size and whether one of the frame's threads waited (`frame_thread`). `last_released_ms_ago` and `released_by` say when the last heap of that kind was let go of and by which thread: made again soon after, it need not have gone (see [heaps of upload memory](#heaps-of-upload-memory)). `heaps made while their taker waited` counts all of them.

The order of `stages_us` is defined by [submitzones.rs](../crates/jaxe-gpu/src/submitzones.rs). Each reader keeps an independent baseline. These figures represent time charged to a stage during the interval and can span a frame boundary. The present's own time counts for the frame it ends. Setting `JAXE_FRAME_TRACE=1` writes every frame and can produce large logs. The default automatic mode retains context around detected events.

## Frames that are only a little long

A lap can be free of hitches and still have some frames of 25 to 45 ms among those of 14. `JAXE_FRAME_TRACE=22`, any number from 10 to 99, writes each frame of that many milliseconds or more, with the eight before it and the three after, however soon the next one comes. Beside each `frame trace` row stands a `frame tail` row with the same `frame`. Set `JAXE_CARD_CLOCK=1` too, as `tools/gameplay_runs.py` does, or the card's times are missing. Times are in microseconds within the frame:

- `card_idle_us`: the card had nothing of ours. `behind_us` is the part of it in which the submitting thread worked, the rest is the title's. `graphics_idle_us` and `compute_idle_us` say the same of one queue. `graphics_held_us` and `compute_held_us` are how long it stood at a wait for the other queue, `both_us` how long both ran, `stood_us` how long the submitting thread waited for the card. What the graphics queue was busy is the interval less its idle and its held time. The idle times read too small when every processor is taken, for the thread that notes them wakes late. With the panel open and no `JAXE_CARD_CLOCK=1` nobody measures the two held times and `both_us`, and they are left out.
- `submissions` and `landed`, and `graphics_calls`, `graphics_lists`, `graphics_waits` with the same for compute: what was sent.
- `textures` and `texture_bytes`: uploads into textures. `mip_copies`: levels copied between textures on the card. `buffer_bytes`: uploads into buffers.
- `update_us`, `render_us`, `submit_us`, `events_us` and `queues_us`: the processor time of the frame's threads, by the cycles Windows counts. A part that another one's thread has is left out. No thread is stopped for it. Windows adds a thread's cycles up as it stops, so some of the time of one that runs through the present can stand in the next row.
- `tick_ago_us`: how long ago the title's game began its last tick.
- `meter_us`: once a second the frame meter asks Windows for the memory in use and writes its lines, in the title's present. The frame after that has the time.
- `read_us`: what reading all this took at the frame before. `work_ms`: timed calls in a long frame, as in the [`freeze` line](#naming-a-freeze).

A third line, `frame begin`, has what the stages `sweep` and `begin` are made of, with the same `frame`. `empty` counts the submissions that found nothing of ours in the air: the card had run dry. Those let go of what nothing names any more, so a long `sweep` is first of all a sign of that. A long `sweep` with `empty=0` is the engine's own doing: where the card has had work for 60 seconds on end (15 or 5 with little memory in the PC) it lets everything land for the sweep. `sweep_views_us` is staged views, `sweep_rest_us` the work once a second, `sweep_pools_us` views of pools that were replaced. `waiting_views_us` are views that waited for their texture, `returned_us` and `slots` the title's freed view slots, `lingers_us` the time those left to the stage `texture_send`, `order_us` waits put on the queues, `objects_us` uploads into texture objects and `shadows_us` ranges that shaders write. `made` and `making_us` are textures made for the title on any thread.

With a number from 10 to 99 the waits of the title and the engine are noted too. Then `frame begin` has `update_waited_us` to `queues_waited_us`, how long each thread of the frame stood in a wait, and three more lines say who waited for whom:

- `frame wait`, for a long frame alone: the longest one to three waits of 1 ms and more of each thread of the frame. `kind` is what it waited in and `ms` the part within the frame, from `at_ms` on. `by` is the thread that ended it, `by_ran_ms` how long that one had been out of its own last wait by then. `places` are the offsets in the title from which it waited, the innermost first, `by_places` those from which the wait was ended.
- `frame path`, for the frames beside it too: the way back from the present, the last step first. The thread that presents `ran` until then since its last wait, the thread that ended that wait ran since its own, and so on to the frame's beginning. `woke` is the time from the end of a wait to its thread's going on. For a `condition` that includes the wait for its lock, which the thread that ended it may still hold, so a long one there does not mean a missing processor. A kind of wait stands where nobody is known to have ended it, or where its time ran out (`timed_out`). The steps add up to the frame but for those under 0.1 ms, which are left out.
- `frame ran`, for the frames beside it too: what each thread that `ran` there for 1 ms or more had done since its own last long wait. `ms` is that time, also where it began before the frame. `on_ms` is the part it was on a processor and `waited_ms` the part it stood in shorter waits. `polled_ms` is how much of those it polled before it slept (`JAXE_WAIT_SPIN_US`), and that is in `on_ms` too. What is left it was ready without a processor, or waited where nothing is noted. `straight_ms` is the time since its last wait of any length. `commands` are the draws and dispatches it recorded, `phases` the title's jobs of recording, and `phase`, `phase_ms` and `phase_commands` the longest of those (numbers in [hooks.rs](../crates/jaxe-game/src/hooks.rs)). `from` and `to` are the processors it began and ended on, and `priority` is what Windows has for it then (0 normal, 2 highest). Averages over that time are `idle`, the PC's processors with nothing to do for any program, `reads`, storage threads in a read, `recording`, other threads that record, and `polling`, other ones that poll ahead of a wait. Each of those holds a processor and does nothing with it. `awake` and `queued` are the title's job workers awake at its end and the jobs that wait for one (in the title's build 1.0.2.1).
- `frame memory`, for the frames beside it too: what the engine's calls for memory came to since the present before, a line for each thread, the one with the most time first, and the small ones together as `others`. In `calls` each kind has its number, its milliseconds, its MiB and the longest of them. `commit` and `decommit` give pages of a reservation their memory and take it back, `discard` gives up their bytes alone, `allocate` and `release` make and free a reservation, `protect` changes what may be written, `write_watch` asks which pages were written, `map`, `unmap` and `split` are the runtime's changes of what title memory shows (without their size), and `heap` is one of the card's made or released. The calls of the program's allocator, of the driver and of Windows itself are not among them.
- `frame stuck`, only with `JAXE_FRAME_STUCK` too: where a job worker of the title's or one of the frame's own threads stood that got nowhere, see below.

`on_ms` goes by the processor's fixed clock: a thread that shares its core or its cache with others, or runs at a lower clock, has as much of it and gets less done. So only `commands` tell more work from slower work, and for a thread that records nothing the two look the same.

`object` and `objects` are Windows' waits for one or several (events, semaphores, threads), `sleep` a loop of `Sleep` from one place, `condition`, `critical_section`, `lock` and `address` the process's own. `fence` is the title's wait for the card, `frame_event` one for the clock that begins its frames, `submissions` one for `jaxe-submit-ahead`, `present` Windows' present or the end of the last one, `pacing` the engine's hold before it. `geometry_table` and `streamed_memory` are the locks of the engine's tables of streamed geometry and streamed memory: a loading thread of the title has memory made while it holds the first, and one that frees memory waits for the first while it holds the second. `mapping_gap` is a thread that touched title memory while the runtime changed its mapping, until that was over. `guards_lock` and `journal_lock` belong to the watch for what the title writes: its threads take the first at the first write to a watched page, storage threads ahead of what they write, `jaxe-relay` while it stores what shaders wrote, and each submission takes both. The others are the engine's, as in a `freeze` line. Who ended it is known for one object, a condition, an address, a fence, the submissions and these four locks, and it is the last thread that did while it was waited for. For any other lock, a sleep and one of several objects it is not. A thread that `ran` may also have waited for less than 1 ms at a time, stood ready without a processor, or waited in a call that is not noted: Windows' own, such as a page from the disk, or a library's.

The title's waits pass through the engine only with that number set. Each then takes two more readings of the clock, some 0.3 us in all, and one of 1 ms or more of a frame thread, and the call that ends it, some 3 us for the places. Measured apart from the game, under Wine. The counts for `frame ran` are read once more at each of these two moments, for any thread. In play `read_us` has the part of the presenting thread, and a lap with and without tells the rest. Without the number the title is bound to Windows as before.

### Where a job worker stands

A long frame can wait for a task that a job worker of the title's holds, while that worker is neither on a processor nor in a wait that is noted. `JAXE_FRAME_STUCK=8`, any number from 2 to 100, beside `JAXE_FRAME_TRACE=<ms>` has a thread look once a millisecond at each worker that is awake for so many milliseconds already, and at the title's update, render and submit threads in the same way (`render neither works nor waits`). Their `worker` is 9 with their part behind it: 9.0 the update, 9.1 the render thread, 9.2 the one that submits. It asks Windows what the worker does, and where that has changed since the look before it reads the worker's stack. **For that the worker is stopped for some microseconds.** No lock is taken and nothing allocated meanwhile. It is off without the switch, and only for the title's build 1.0.2.1.

`frame stuck` has a line for each place, the longest first and those that ran last. `ms` is the time the `looks` stand for, `at_ms` when it was first seen there in the frame, and `awake_ms` how long it was awake by then. `state` is what Windows said: `kernel_lock` one of Windows' own locks, `page_in` a page from the disk or a free one, `wait` a lock or an event of the process's that is not noted, `system` a call or a driver, `ready` no processor took it, `run` it worked. `reason` is Windows' word for the wait. `inside` is the call into Windows it stood in, or `page_fault` where Windows had it and it was in no call: a page it touched. `noted` is what it says of itself. `read_ms` stands there where reading the stack took 1 ms or more: the kernel would not be interrupted. What could hold it goes with it:

- `memory`: the call for memory another thread was in that had lasted longest, its milliseconds, MiB and thread. `memory_looks` is how many looks found one.
- `lock`: which of the four locks above was taken, and by whom, with `lock_looks`.
- `faults`: page faults of the whole process meanwhile, and `disk_pages` the pages the PC read back from the disk for any program.

`title` are the places in the title on its stack, the innermost first, and `stack` the innermost of any module. In `title` the place ahead of `0x63e78` or `0x221c29c` lies in the job.

`long_frames.py` sums both kinds of line up: where the workers stood, in which job, and in what part of the looks a call for memory was under way or a lock taken, then the calls for memory in a long frame beside those in a usual one.

### Reading it

Queues and threads overlap, so the figures do not add up. `python -B tools/long_frames.py <run folder or log>` compares each long frame with the median of the usual ones beside it and sorts them by cause:

| Cause | What covers half of the time over the usual frame, for the side six tenths |
|---|---|
| `card: busy longer`, `card: graphics behind compute` | The card had something of ours that much longer, and we waited for it (`stood_us` or `gpu_wait_us`). More work, another program and a lower clock look the same. In the second the graphics queue stood at the compute queue's work |
| `processor, hidden by a frame ahead: ...` | The card had something all along, but nobody waited for it: we were late while it still had the frame before to do. What grew stands behind it, as below |
| `undecided: ...` | The card had something all along, and we waited in the present, where a full card and the screen look the same, or the title waited for something the row does not name, or the row has one line alone, which does not say who waited |
| `processor: <stage>`, `processor: <thread> works`, `processor: pipeline` or `residency` | The card had nothing of ours that much longer, and this grew with it: a stage of the submission, the processor time of a thread of the frame, or a wait |
| `processor: <thread> ran`, `... waits, <kind>`, `... woke late`, `... ran and waited` | On the way back from the present this thread took that much longer than in the usual frames: it held the others up. Before calling `woke late` a missing processor look whether its wait was a `condition` (`--waits`). A `*` stands for the number of one of several alike |
| `processor: <thread> neither works nor waits` | It ran on the way back, but Windows counted no work for it and it was in no wait that is noted |
| `processor: waits` | The card had nothing, and nothing measured covers it: the title waited for something that is not in the row |
| `meter` | The meter's own work once a second |
| `mixed: ...` | Both sides grew |

From `JAXE_FRAME_TRACE=1` or an older build a row has one line. That decides a card that ran dry, and a card that was waited for where `gpu_wait_us` grew. The rest is undecided.

Under the table stand the steps of the way back that took longer than usual over all long frames, and the longest waits with who ended them and the places in the title. The title's threads have no names. `recorder` is one that ends the render thread's wait for a job of recording, and `job_worker` one that did the last task of a graph the update waits for. Then follows what those on the way back had done, in the long frames and in the usual ones, and for the runs that took longer how much of it was short waits, polling ahead of them, no processor, more draws and dispatches, or slower ones. `--waits` lists those under each frame too. It also lists the times that grew, and textures, buffers, lists and draws where there were a good deal more, each with the usual figure. In a run folder it adds the lap and the place on the route. From a perf CSV alone, also an old one, it says whether the long frames are the first after the meter's second. To see whether they come back at the same place in every lap, use `tools/frame_tails.py <run folders> --band 1%`.

A submission that finds nothing in the air is late already, and the card stands until its lists are there. `JAXE_SEND_FIRST=1` has it send them first and do the sweep and the returning of freed view slots behind them. It also does away with the landing of everything once in 60 seconds. It is off: no drive has measured it. To see what it can win, compare `sweep_views_us`, `sweep_rest_us` and `returned_us` of the long frames with `empty` above 0. With it on those times stay, but behind a submission.

## What a usual frame is recorded in

Where the card is not waited for, a frame is as long as the title takes to record it: some fifty jobs, its render phases, on five threads of its own. `JAXE_RECORD_TIMES=1` writes every ten seconds, as `recording: ...`:

- The usual frame: from one call for all phases to the next (`frame_run_render_phases`), that call's own time and the time outside it, all queued jobs together, their waits for one another, and what the render thread records itself.
- How long the same queued jobs would take on 5, 6, 7 and 8 threads if none had to wait: in the title's order, with the longest first, and with the longest in two halves. It takes a job to be as long beside more threads, which is too good where the processor has none to spare.
- How much of the queued jobs needs no second context, and how long they all take if a sixth thread records only those. The title has twelve places for contexts: one for its render thread, one for each recording thread, and one more for each that records for its compute queues. Six threads with five second contexts fill them. Which phases need one is read from the title's code (`Beside` in [hooks.rs](../crates/jaxe-game/src/hooks.rs), after tequila). The line also names phases that are not in that table, and any that noted dispatches for a compute queue though the table says it never does: then the table does not fit. This counts where lists are noted, which `JAXE_NOTED_LISTS=0` turns off, and with the title's five threads. With more, its async compute is off.
- In the same line what six threads take if the sixth never goes past another job: it takes the next one if that needs no second context and waits otherwise. Only then does every running job have command pages of its own, so this is the figure for six threads, not the two before it. And the same with only the kinds of work 0x840C sent to the compute queues, which no other job waits for.
- Which of the title's places for contexts are taken, as `contexts by number`. A context that draws has a number from 0 to 4 and one for the compute queues a number from 5 to 10. A sixth thread would draw with 5. Each also has one of twelve places, and so has the render thread's. The line gives both for each recording thread's contexts, what was free in every frame, and in how many jobs the entry of a number in the title's table of last lists changed. Then the pages the title keeps for its oldest jobs, by rank: with `JAXE_SUBRENDER_WORKERS=6` those for six. It is written once and again when it changes.
- The phases by their time, each with its jobs a frame, when it began after the frame did and how often it was the last to end.
- Where the recording threads' time went that they did not record in, over the time of all phases. The title's render thread queues the jobs in batches: it wakes a thread at each of the first jobs of one, ends it with a null for each thread, waits for the jobs in their order and records phases of its own before the next. A thread takes the first entry. If its phase waits for something of the frame that is not there yet, the thread stands with the job until it is. (Up to this version that time was missing in the waits of the first line, which began behind it.)
- In how many batches the jobs were queued, when the first thread was woken, and when all were in the queue. Then what the render thread spent its time on: queueing (and the queue's lock in that), waiting for jobs, phases of its own, and the rest, most of which hands the jobs' lists on. Our own part of that is the copy of the title's heap pages those lists let go of.
- How many pages for commands the title had left. It keeps some for each of the jobs that are not done, but only for the oldest, as many as there are recording threads, and has a few more that all share. The line says how many of those a frame has, the fewest that were left in the usual frame and in the lowest one, and how many pages one job had at its end. Where they run out, a job stands in the middle of a call until all before it are done, and one of those may need what it holds. A job that is recorded ahead of its turn has only the shared ones. It is read whenever a job is queued or taken, so a short dip between two looks is missed.
- How the longest phases came: their batch, and when each was queued, taken and begun after the frame's begin. For one that stood also how long and in what part of the frames, and the phase that was over right then in more than half of them. `for no phase` means that something else of the title's let it go on, such as a job of its workers.
- What the title's copies of single views cost. The passes of a frame share tables of views, which the title fills anew every frame, one record to a call (some 4,500 by the count of tequila, GPL-3.0-or-later). Each call takes the one lock over the slots of its heap, and for most of them nothing changes. The line has the calls and their time, in the phases and on all threads, and how many found the record there and its slot made of it. A second one has the waits for that lock and for the one over the table of views, by who waited, and a third both by phase. One call in 16 is timed and another one in 16 looked at, by the slot and the frame, and the number of calls is told by those. Waits are counted one and all.

| What the lines say | What it means |
| --- | --- |
| The time for all phases is well over the 5 threads' figure in the title's order | Jobs wait for one another or the threads are held up. More threads do not help |
| It is near that figure, and the one with the longest first is lower | The order costs time. `JAXE_SUBRENDER_ORDER` changes it, but **with it the game can stand still for good**: read [recording order](cpu.md) first |
| The figure for 5 threads is well over the one for 8 | The sum decides: more threads, or cheaper calls |
| 6 to 8 threads are alike, and the halves are lower | One long job decides |
| Much time `at a job that had to wait`, and a long phase is taken early and begins late | It waits for what is named behind it. No order brings it forward, but a thread that stands is missing for the jobs behind it |
| A long phase is queued early, taken late and hardly stands | The order. Before `JAXE_SUBRENDER_ORDER`, which can stop the game for good, read [recording order](cpu.md) |
| A long phase is queued late, in a later batch, and much time is `with no batch there` or `done while others of the batch recorded` | The batch before it, and what the render thread does between the two |
| `our own part of it` is a good part of the rest | The copy of the title's heap pages holds up the end of a batch, and with it the next one |
| Queued late within its batch, much time `at an empty queue` | The render thread is slow to queue. Look at its time `at the queue's lock` |
| The title's copies of single views take 0.5 ms and more in the phases, and most of them found the record `there and shown` | `JAXE_TABLE_COPIES=1`, see [descriptor reads](cpu.md#descriptor-reads) |
| Much time `on the way from a wake` | Windows is slow to run a woken thread: priorities, `JAXE_WAIT_SPIN_US` |

A long phase need not be what the frame waits for. `JAXE_RECORD_DELAY` asks that by making it longer, in 64 frames of every 128 and with the first four of each 64 left out, and writes what a frame takes more, as the mean over pairs of neighbouring turns with twice its standard error:

- `JAXE_RECORD_DELAY=1:1000` adds 1,000 microseconds to phase 1, the lighting. Near 1 ms: the frame waits for it, and what is taken off it is won. Near 0: it is not.
- `JAXE_RECORD_DELAY=all:10` makes every phase a tenth longer. What the frame loses is about what it wins if recording costs a tenth less.
- `JAXE_RECORD_DELAY=run:1000` does so on the render thread, ahead of the phases.
- `update:1000` does so on the title's update thread ahead of the game's tick, `submit:1000` on the thread that hands the lists to the card, ahead of a frame's first, and `present:1000` in the title's present, once the lists are sent. The line also has how often each was held up: 0 times means that nobody came to that place, and the figure says nothing.

A frame passes four links, each at work on another frame: the update, the render thread with its phases, the sending of the lists and the present. The longest decides, and a delay at any other is hidden up to the time that one has to spare. So a long delay says more than a short one: with `JAXE_RECORD_DELAY=run:4000,update:4000,submit:4000,present:4000` each takes its turn over the same lap, and **4 ms less what shows is how much shorter that link is than the one that decides**. Near 4 ms: it is that one. A phase that is not the last to end has time to spare as well, so near 0 at one phase does not say that the frame does not wait for the recording.

It includes `JAXE_RECORD_TIMES`. Both are for measuring: use them without a frame rate limit, at 1280x720 or wherever the card is not waited for, and not in a lap whose frame rate counts. The idea of the delay is Mandy's.

## Heaps of upload memory

A new heap of upload memory can hold up the whole frame, also when a thread nobody waits for makes it. They are 32 MiB each, up to four empty ones stay beside each other, and they stay for the run. Before that they were 128 MiB, and an empty one went back after a minute, so the next street made it again. The largest buffer placed in one is 32 MiB in both cases. No buffer is placed or copied differently.

`JAXE_UPLOAD_HEAP_MB=128` and `JAXE_UPLOAD_SPARE_S=60` together are the way back. With the memory saver on, `JAXE_UPLOAD_HEAP_MB=128` alone is: adding 60 keeps an empty heap for 60 seconds instead of the 20 it had. 64 MiB and any other number of seconds work too, and 0 seconds means for the run.

Empty ones still go where memory is short: after 10 seconds with less than 4 GiB of the PC's memory or its commit free, after 2 with less than 2 GiB, and at once with less than 512 MiB of commit left or after a refused allocation. A card with memory of its own that runs short does not take them, as they lie in the PC's. An 8 GB card can stay at its target for long, and every two seconds it took what was empty: in a test of one hour with a street every 20 seconds the heaps were made again at every street, and now the first four serve. The way back takes them as before, and so does an integrated chip past its budget. A PC with 24 GiB or less, or with `JAXE_MEMORY_SAVER=1`, gives an empty one back after 20 seconds, as before. It gets the smaller heaps alone.

An RX 9070 XT, the city drive at 20 m/s, laps on the route:

| | 128 MiB, back after a minute, three laps | 32 MiB, for the run, four laps |
| --- | --- | --- |
| Heaps made and given back on the route | 1 and 1 in two of the laps, made again 6.2 and 3.5 s after | none |
| What making one took | 59 and 66 ms on the route, 52 to 66 before it | 17 to 25 ms, all before it |
| Longest frame beside it | 64.8 and 66.4 ms | no frame of 45 ms or more |
| Frame rate | 70.81, 70.69, 70.80 | 70.80, 70.68, 70.41, 70.20 |

Committed and shared memory were alike, with 8 to 9 heaps of 32 MiB in all. The last two laps were 0.4 and 0.6 FPS slower. No heap was made or given back on the route, so the heaps were the same in all four laps and do not explain a fall from lap to lap. There were only three laps to compare with, so a small cost is not ruled out. The pair was measured together, neither alone. Not measured are other cards, a PC with little memory and a card short of its own.

The line `heaps: those for uploads` says what holds on a PC, and `heaps made by any thread` counts them in `upload_made` and `upload_released`. The second should not grow while driving.

## Naming a freeze

Every frame of 100 ms or more is counted under one cause, also within the cooldown of the frame trace. Search for `freeze totals`: one line per cause with `count`, `total_ms`, `longest_ms`, when the longest, the first and the last were in seconds since the start, how many were in play (`in_play`) and how many behind a loading screen or before the first picture of the world (`loading`). The rest was in the pause menu or in the background. The counts are written once a minute when they changed and at a normal exit. The last line of each cause holds.

A `freeze` line says each one, after a burst at most one every five seconds and always from 500 ms. `cause` needs the larger part of the freeze (`share_pct`). It is what held the frame up most likely, not a proof. The other fields are what was read:

- `phase` says what stood on the screen: `play`, `loading`, `start`, `paused` or `background`. `draws` are those of the frame that ended, `draws_before` the most of the two before it. Below 500 before the freeze there was no world to see, which counts as `loading`. `tick_ago_ms` is the time since the title's game last began a tick. Its loading screens do not tick.
- `looks` is how often a thread of the engine looked at the process while the frame was under way, `looked` what each look found, and `threads` how the frame's own threads stood, in percent. `update` runs the game's tick, `render` begins the frame, `submit` presents.
- `work_ms` lists the timed calls inside the freeze. An asterisk marks a thread that is none of the frame's. `store*` is the store of decoded streaming data writing to the cache's drive.
- `ready_threads` is the most other threads that could run at one look and had no processor. With many of them a frame thread can wait for something that one of them holds. `paging_threads` counts those that waited for a page from the disk in the same way.
- `worker_pct` names the busiest other thread. `hard_faults` counts the page faults of the process that read the disk and `page_faults` all of them, from the first look to the last. `commit_change_mib` is the change of the PC's committed memory over the same time.
- `gpu_busy_us` is the estimate of the frame trace, empty when the card's clock is not sampled.
- A `freeze stack` line gives the place of a frame thread after some 90, 200, 500 and 1000 ms as `module+offset`, for up to 60 freezes, and of the busiest other thread (`worker`) where it used half a processor or more. Up to 12 more threads are read that noted a call for memory or a stage of a submission (`noted`), and those Windows finds waiting for a lock or a page of its own or in a call to the graphics kernel. `call` is the call into Windows the thread stands in: `NtGdiDdDDICreateAllocation` is a heap or texture being made, `NtGdiDdDDIMakeResident`, `NtGdiDdDDILock2`, `NtGdiDdDDISubmitCommand` and `NtGdiDdDDIPresent` say it themselves, `NtWaitForAlertByThreadId` is a lock or condition of the process's own, and the next places say whose. Without `call` it ran outside the kernel. A thread found in the same place again has one line, from `at_ms` to `to_ms`. A thread is stopped only while its registers and stack are copied. `took_us` is what reading it took: a long time means that the kernel would not be interrupted where it stood.

| Cause | What held for most of the freeze |
|---|---|
| `frame_reset` | The title made its renderer's resources again. `reset_by` says who asked: a choice of the upscaler's, the engine after a load, or the title for its own settings and the F10 options it restarts for. `share_pct` is the part of the freeze after the reset began. Long frames up to half a second later count too where nothing else has the larger part, with a share of 0 |
| `save`, `file` | A frame thread stood at a save, or in a file call of its own |
| `upscaler`, `swap_chain` | A context of the upscaler or of frame generation, or the swap chain, was made or let go |
| `title_memory`, `host_memory` | Title memory was mapped, committed or given back, or a heap or texture of the host's was made or a heap released |
| `texture` | A texture's residency or bytes were waited for |
| `compilation`, `submission`, `present` | As in the frame trace, or a thread was seen there |
| `gpu` | A thread waited for the card, or the card had work nearly all the while |
| `driver_sleep` | The driver's own sleep before a frame (Anti-Lag 2, Reflex), where nothing else is seen: a late frame also holds the update thread there |
| `paging` | A frame thread waited for a page from the disk or for a free page |
| `kernel_lock`, `system_call` | A frame thread waited for a lock inside Windows, or in a call of the system's or the driver's |
| `cpu_starved` | A frame thread could run and no processor took it |
| `process_held` | The watching thread did not run either |
| `title_cpu` | One of the frame's threads worked, with none of the above |
| `title_worker` | They waited while another thread used half a processor or more |
| `storage`, `title_idle` | They waited and no thread worked that long. `storage`: a storage read was under way most of the time |
| `unexplained` | Nothing held for the larger part |

`python -B tools/freeze_rows.py <run-*.log.err>` lists long frames from a session log, even on builds without `freeze` lines. It shows the phase, what in the `frame trace` row covers half the interval, and nearby frame resets, saves, warnings and heaps that were long to make. Under a freeze it prints the `freeze card` line and the call each thread stood in, where the log has them. For `outside` frames, the measured stages add up to a quarter of the interval or less. The cause remains open. `--least 45` lists shorter ones.

`JAXE_FREEZE_MS=45` names and counts frames from 45 ms on, any number from 35 to 99. It is for a frame that one moment holds: the thread that looks begins at two thirds of that time and comes back every 10 ms, so a frame of 70 ms is looked at four times and not twice. Frames of 30 to 45 ms are looked at as well, but get no line. With `JAXE_FREEZE_STACKS=1` the stacks are read at 30 and 50 ms, for at most 200 freezes. It is for a session of measurements, not for play.

With it, a `freeze card` line says whether the card itself stood. `begun` and `landed` count submissions within the frame, `flying_before` and `flying_after` those on their way at its ends. For `none_begun_ms` no submission was begun, for `dry_ms` the card had none of ours, and for `stuck_ms` it had some and none was seen landed. Those three are as fine as the looks. The rest is Windows' own count between the last question before the frame and one after it, `window_ms` apart: `engine_ms` is how long the busiest engine of the card ran for everybody, `engine_ours_ms` for the game and `engine_system_ms` for Windows itself, which moves memory. Much more of the first than of the other two is another program. `card_mib` and `shared_mib` are the game's memory on the card and in the PC, `demoted_mib` what belongs on the card and lies in the PC. `asking_us` is what one such question took. It is asked at most every 100 ms and for one part in 100 of the time, not in a frame that takes longer than usual, and once more after each freeze.

`poll_ms` shows the longest controller polling gap flagged for scheduling in the next report within 5.5 seconds. A dash means no such measurement is available. The log gives the time of the report only. Several frames can share this value, and the gap could have occurred outside any of them.

An ordinary frame costs two atomic stores, and each of the calls above two readings of the clock. The watcher sleeps until the frame under way would be a long one, and asks Windows only then. Under Wine it knows the notes of the engine alone. `JAXE_FREEZE=0` turns all of it off. `JAXE_FREEZE_STACKS=1` adds where the frame's threads stood, for at most 60 freezes. It suspends each of them for a moment, so it is off unless asked for.

After the start press and after a load from the title's menu, the engine asks the title for its frame reset, at most once a minute, since some starts have flickering shadows or lights that a reset cures. It changes a setting and puts it back 2 seconds later, which makes the title stand twice. `JAXE_LOAD_RESET=once` asks for a single reset with no setting changed. It stays opt-in until a flickering start is seen cured by it. `JAXE_LOAD_RESET=0` asks for none. `JAXE_LOAD_RESET=seen` asks for that single reset only if the picture goes dark in many places in five of ten seconds, in the first two minutes in the world. A single fall of the light is no flicker. The `AMD lighting` monitor looks for that, so on other cards `seen` is `once`. The monitor can miss a small flicker.

## Debugging and recovery

- Watchdog reports include the last recorded graphics operation, thread ID and counts of pipeline workers waiting, translating and creating pipelines. Several recording threads can update the last operation.
- Controller reports flag long poll gaps or slow phases and show the peaks for device sampling, input processing, publication lock, publishing and callback work. These peaks help identify a suspect phase. Measuring end-to-end latency requires a separate input and display test.
- Set `JAXE_IMPORT_LEDGER=1` for unresolved API names, import slots, execution counts and a first-call stack. The trap/return policy is unchanged. Stack resolution depends on available unwind data and symbols.
- Set `JAXE_FLICKER_DIR` to a private folder for a rolling PNG sequence. Readback is taken before the launcher overlay. The worker keeps up to 12 images or 192 MiB, drops work when busy and writes around a detected flash. Longer detector lags and slow disks can cost context. Allow disk space and keep this off during timed comparisons.
- On Radeon the log names light that goes at once and comes back over up to 240 frames, while the view stands still: `AMD lighting: light went at once and came back`. It gives the first dark `frame`, `after_first_scene_ms`, how many of the 288 `blocks` fell and how many stayed `steady`, FSR's history `reset`, and ray dispatches left out around it. A change of `pre_exposure` or no steady block speaks for the exposure, sunlit blocks that stay steady for the indirect light. It reads the rows the other checks read. Menus are left out, and a session has 24 such lines at most. `JAXE_LIGHTING_MONITOR=0` turns it off with the rest. With `JAXE_FLICKER_DIR` set, the fall also requests the rolling sequence.
- For a suspected green or magenta flash on Radeon, use `JAXE_LIGHTING_MONITOR=1` and `JAXE_LIGHTING_COLOR=1`. The log reports sudden increases in tinted samples on the existing picture strips. Check the images since loading screens and vegetation can also trigger a report. With `JAXE_FLICKER_DIR` set, a color trigger also requests the rolling sequence.
- For indirect light that goes dark at once and comes back slowly, as under a roof at noon, look for `light went at once and came back` on a Radeon. It says when. `JAXE_LIGHTING_FALL=1` adds why: it reads back four rows of five pictures, 2,048 rays and a few small buffers a frame. `the light of other surfaces fell in one frame` then names what was gone of all that light is made from. `curve` is the light of the parts that fell in the 45 frames behind it, in hundredths. `rays` is told for the frame before (-1) and those behind: the share that hit something, their light, the share of them without any, the light of those that missed, the share that was not traced and the light of those. Fewer hits speak for something missing from the ray tracing's scene, as many hits with less light for the light where they hit. `lists` are the 22 numbers of the light cache's work before and in the frame. A cut and a loading screen are said too. Leave it off where frame times are compared, as its own cost was not measured.
- To compare both sides of FSR, add `JAXE_LIGHTING_PROBES=1` and `JAXE_PROBE_CHAIN=1`. `JAXE_PROBE_WRITERS=1` uses GPU address ranges when known and labels fallback matches by title address. `JAXE_ALIAS_BUFFER_GUARD=audit` reports host buffer overlaps larger than the shared guest page count without changing placement. Tracing adds GPU work and can change timing. Leave these options unset when measuring performance.
- Set `JAXE_AUDIO_CAPTURE` to a new WAV path in an existing private directory for Windows process-tree loopback. The format is 48 kHz stereo PCM16. A periodically refreshed header limits the tail lost on forced exit. The recorder refuses an existing file.
- For recurring draws, use `python tools/gpu_replay.py first.rdc --other second.rdc --more third.rdc --output review.json`. Inspect `recurring_candidates` for draw numbers with matching programs, bindings and counts. Resource IDs and state can differ across captures. Matching signatures alone cannot prove identical pixels.
- The launcher’s Shaders tools install a trusted extracted folder, check for a release ZIP or restore the previous pack. A published pack needs a `jaxe-shaders-v<number>.zip` asset with size and SHA-256 metadata, a `shader-replace/` root and engine-compatible files. Publishing a pack is separate from installing one.
- Updates keep their previous files until restart succeeds. A compatible new launcher acknowledges its first rendered window within 45 seconds. Older packages support launch errors and immediate nonzero exits only.
- Preview a save-tool ZIP with `python tools/xbox_save.py export.zip`. Add `--new-profile Transfer` to create a fresh launcher identity. The archive must include one `container-index.json` for the supported title and the named blobs. Select the new identity in the launcher after checking its slots. No existing save or profile selection is overwritten.
- During ordinary FSR gameplay, three consistent windows of 300 eligible frames can suggest a 0.05 scale adjustment. The default target is 60 FPS. Change it with `JAXE_FSR_TARGET_FPS` from 24 through 360. Advice goes to the log and, when available, `fsr-recommendation.txt` under the launcher directory. Advice alone never changes settings or imposes a frame limit. The launcher can apply a matching recommendation when you enable adaptive FSR. Drive benchmarks skip recommendations.
- Regenerate [runtime-switches.md](runtime-switches.md) with `python tools/switch_index.py` and check for drift with `python tools/switch_index.py --check`.

## Experimental texture allocation

See [physical allocation for incomplete mip chains](hybrid-mip-allocation.md) for the opt-in allocator, memory counters and device checks.

## Verifying the tools

Run `python -B tools/test_frame_lab.py` for archive validation and draw matching. With a release build and its matching extracted shader directory, run `pwsh -NoProfile -STA -File tools/test_launcher_shaders.ps1 -Engine target/release/jaxe.exe -Pack <path-to-shader-replace>`. The test copies the engine and shaders into a disposable folder, simulates a release download and checks the actual active pack after installation, rollback and a bad digest. The restart tests in `tools/test_launcher_releases.ps1` also use disposable fixtures.

Use capture options only for diagnosis. Recording frames can add GPU transfers and disk writes. Opening the audio client in the game process can also change timer behavior. Leave both unset for timing runs.

## Streaming, presentation and frame time

The implementation adapts ideas from ReVIctory dev `97a29c8`. The timing, controller audio and readable-save conversion use its A/B, mixer and PS5 save references under GPL-3.0-or-later. Settings below are environment variables. Leave experiments unset to use the normal launch path.

- `JAXE_STORAGE_LANES` retains its existing default. Per-queue publishers detach reads and status updates, reserve one sequence range and order the batch before taking the scheduler lock. Publication, cancellation, credits and fairness still coordinate with the scheduler. Set it to `0` for the older path.
- `JAXE_COPY_FIRST_USE` tracks individual textures inside fresh COPY batches when the texture queue is in use. All subresources of a texture move together. The uploader keeps the same physical COPY fence and allocator until all dependent flights retire. Reading one texture can still wait for that fence. The other textures keep their deferred transitions until use, refresh or a bounded fallback.
- Split presentation is on by default for native frames with a visible panel, overlapping overlay preparation and a reusable presentation slot. The first DIRECT submission sends the whole-frame copy. The second handles the overlay, screenshot and final transition. Its fence covers both allocators. Other frames keep the ordinary path. Set `JAXE_SPLIT_PRESENT=0` to use a single submission.
- Hitch reports include `accounted_us` and `unexplained_us`. The recorder clips completed submission, pipeline-wait, residency and presentation spans to the frame, then counts their union. It excludes unrelated background IO. Shorter than 50 microseconds, missed, still-running or excess spans can increase the residual. Each interval holds up to 512 spans. A high residual alone cannot identify the cause.
- `JAXE_ROTATE=30,overlay,present,wc` cycles through eight combinations, starting with all listed choices off. Use one name for a pair. The duration is 2 to 3600 seconds per phase. The first second is excluded from mean and p99. Look for the activation counts in the log. The overlay needs a visible panel, split presentation requires that preparation, and write-combined writes need an eligible registered mapping. A zero count means the phase did not exercise the feature. Rotation is for diagnosis. Separate launches are still needed to evaluate startup, caches and scheduling defaults. To measure one feature closely within a lap use [`JAXE_TURNS`](turns.md).

## Ray tracing and variable refresh

Standby, pass pruning, contact lighting and VRR pacing start automatically when eligible. Your ray tracing setting stays in effect. Restart after changing an override.

- Automatic VRR pacing targets 3 FPS below the current refresh rate on a native tearing-enabled swap chain. Jaxe checks the game window's display at startup and when you switch displays or change modes. It looks for a FreeSync or HDMI Forum variable refresh range advertised by the monitor. This cannot tell whether VRR is enabled in the driver. Unknown ranges and cloned displays get no automatic limit.
- Set `JAXE_VRR_HZ=0` to disable pacing, or specify the upper rate manually. For example, `JAXE_VRR_HZ=144` requests 141 FPS. Leave it unset or use `auto` for detection. VSync, proxy swap chains, generated frames, drive benchmarks and timed A/B runs bypass this limiter, including a manual value.
- The launchers send `JAXE_VRR_HZ=0` until a matched Windows A/B exists: a 60 Hz FreeSync screen would be held to 57 FPS, also with FreeSync off in the driver. Set `JAXE_VRR_HZ=auto` or a rate in Advanced variables.
- Pausing rays automatically suspends eligible dynamic updates and top-level builds. Fresh inputs rebuild missing structures on resume. One-shot geometry, mixed batches, compaction and queries keep running. Set `JAXE_RT_STANDBY=0` to keep all builds running during a pause.
- Starting with `JAXE_RT=off` selects Medium directional contact lighting (8 depth samples). Set `JAXE_NO_RT_LIGHTING` to `low`, `medium` or `high` for 4, 8 or 16 samples, or `0` for the previous fallback. Missing or incompatible variants fall back automatically. Reflections and indirect lighting keep their existing fallback. Look for `replacement lighting dispatches` to confirm actual use. When `JAXE_LIGHTING_SCHEDULE=0` disables wait folding, Auto can still retain native compute lists for active contact lighting. Manual worker counts, queue restrictions and `JAXE_GPU_WORK_REDUCTION=0` take precedence.
- Starting with `JAXE_RT=off` skips selected screen probe work and empty material loops. Water reflections keep their post-SSR passes, hit readback and ray binning so that sky and shoreline reflections survive with host RT off. The image and every signature must match before any work is skipped. A temporary RT pause alone leaves these passes intact. Set `JAXE_NO_RT_PRUNE=0` to keep the original passes.

## Camera stops and unattended runs

Set `JAXE_CHECKPOINTS` to a UTF-8 text file on a detached camera drive. Each line contains a one-based waypoint number, yaw in degrees, pitch in degrees and hold time in milliseconds. Use increasing points. Yaw is -360 to 360, pitch -89 to 89 and hold time 100 to 600000 ms. The two example stops look in different directions for one and three seconds respectively.

```text
1 90 -8 1000
3 -45 5 3000
```

The driver waits for a new matching presented view before starting each hold. A mismatch restarts the hold and a timeout fails the drive. The route fingerprint includes the stops. Each completed stop produces a numbered verification entry.

Use Python 3.10 or later and PowerShell 7. Start from the launcher environment JSON, a copy of the active data folder including its title-specific saves, a prepared cache snapshot and a street route file with three space-separated coordinates per line. Use a fresh output directory outside the repository and seed directories. Keep source snapshots unchanged. Use absolute paths for external runtime dependencies. The driver creates separate writable data, cache, history and log folders. It requests 24 pipeline workers, preserves pipeline preparation, skips extra warmup launches and rejects missing worker or uncapped-rate confirmation.

```powershell
python -B tools/gameplay_runs.py soak --engine $Engine --game $Game --config $EnvJson --seed-data $Data --seed-cache $Cache --work $SoakFolder --route $City --laps 10 --idle 15
python -B tools/gameplay_runs.py pgo --name city --game $Game --config $EnvJson --seed-data $Data --seed-cache $Cache --work $PgoFolder --route $Training --eval-route $Evaluation
```

The soak accepts 3 to 100 laps and optional `--checkpoints`. A final stationary stop on each lap waits for the benchmark pipeline readiness check and an empty pending upload queue for 6 to 180 seconds. The analyser requires at least four distinct samples spanning 2.8 seconds in the final five seconds, positive FPS, no active pipeline builds and no increase in translation misses. It flags a positive trend with total growth above 128 MiB. The report includes working set on new logs, plus median pairwise growth in MiB/hour and percent/hour using the endpoint timestamps. Check observed_seconds before interpreting short runs. Cache growth can also cause that result. Recheck with `python -B tools/drive_soak.py $DriveFolder --settled`.

PGO needs a clean checkout, the Rust toolchain's matching llvm-profdata (or `--profdata`) and space for three independent copies. The instrumented executable flushes LLVM counters at shutdown after suspension. The driver refuses a missing flush or an incomplete suspension. Baseline and optimized builds run on a held-out route with unseen waypoints, one lap each. Inspect `results.json` for sampled present times, compile activity, hitches and hashes. The run is exploratory and does not verify motion, focus, image quality or statistical repeatability. A timeout reports the isolated PID and leaves it running to avoid interrupting a save.

## Settings and controller audio

- In F10 Quick, depth of field and vignette are separate live choices. A different depth-of-field pipeline may compile on first use. Detached benchmarks keep their fixed focus policy. Both sticks and triggers pass through Quick for movement, camera, acceleration and braking. Digital buttons stay with the menu. Use the d-pad to navigate. The default shortcut is LB+RB+View. Set `JAXE_QUICK_CHORD=View+RB` or combine at least two of LB, RB, View, Menu, A, B, X and Y. View+Menu remains reserved for the main menu.
- With FSR selected, the launcher automatically applies a matching recommendation on the next ordinary launch. Render scale can change by about five percentage points per step. The default 60 FPS target respects lower base frame caps. The Native quality, explicit scale overrides, incompatible profiles and benchmarks skip the adjustment. This is off until a matched Windows A/B exists, because a capped game never raises the scale again. Set `JAXE_ADAPTIVE_FSR=1` in Advanced variables to turn it on. The saved quality preset and frame cap stay unchanged.
- Two FIFO workers process independent convolution streams by default. `JAXE_DSP_WORKERS=1` through `8` select the worker count. Use `JAXE_DSP_WORKERS=0` for synchronous processing. Without a worker override, an explicit legacy `JAXE_DSP_THREAD` or `DSP_THREAD` still selects zero or one worker.
- The DualSense speaker automatically mirrors scanner audio and any existing Pad mix on a live four-channel USB haptics endpoint. Actuator channels are preserved. The experimental `JAXE_DS_BT_AUDIO=1` enables Bluetooth actuator and speaker reports for DualSense. DualShock keeps its existing output. Set `JAXE_DUALSENSE_SPEAKER=0` to keep just haptics.

## Offline transfers

Close the game first. Use only your own trusted backups. Shader archives can contain executable driver data. Integrity checks cannot establish who created an archive.

- Launcher shader export includes current sealed translations, pipeline and shader catalogs, usage and warm-order metadata, opening keys and driver blobs. Restore requires the same title, engine, GPU and driver identity. It checks paths, records and the entire digest before publishing any entries. Existing entries win and catalogs stay paired. Use a filesystem that supports hard links. Legacy shader-only backups remain readable.
- Export scans up to 1,000,000 matching paths. Older unsealed translations count toward that scan but take no space in the archive. Export and restore allow up to 500,000 records and 8 GiB of cache data. If export exceeds a limit it stops without publishing a partial backup. Keep the original cache.
- Run `jaxe import-ps5-save FILE` for an already-readable ASAV story save. Use `--slot 1` through `--slot 15` to select an empty manual slot, or omit it for the first free one. When several titles exist, pass `--title` with the local eight-digit hexadecimal directory name. Run `jaxe import-ps5-save --list-slots` to see free manual slots for each profile. Add `--profile "Profile name"` to the import when multiple providers exist. The importer refuses linked profile directories. Encrypted files, unpacked payloads, damaged headers and occupied slots are refused. The importer preserves the story payload. Always keep an independent backup.

## Optional runtime diagnostics

- `JAXE_ROTATE=30,empty,barriers` rotates empty grid and draw skipping and grouped transitions independently. The mask and activation columns follow `overlay,present,wc,empty,barriers,worker,queue`. One full cycle takes four phases for this pair.
- Auto lets the worker retain up to 8 MiB (`JAXE_HOT_RAM_MB=0` disables pinning) of frequently reused BC7 allocations (64 MiB maximum). Every fourth hit can queue an allocation. Lock only whole interior pages, starting with the prefix when the whole range does not fit. Count the full allocation against the retention budget even for a partial lock. Limit total locked pages to the smaller of this budget and half the current process working-set minimum. Leave the working-set quota and privileges unchanged.
- The worker checks once per second and releases idle or evicted rows. It drops pins at 80% memory load, below 2 GiB free beyond its budget or when the working-set minimum cannot be read. A lock refusal pauses attempts until the next check. A quota error halves the next request down to one page and limits further probes for ten seconds.
- With `JAXE_LOG=info,jaxe_gpu::texevents::hot_pages=debug`, inspect `hot CPU texture pages`. Compare current `bytes` with `retained_bytes`, `limit_bytes` and `ws_min_bytes`. The counters `acquired`, `partial` and `refused` are cumulative. Check `ws_error` for the working-set query and `last_error` plus `last_refused_bytes` for the latest lock refusal. Windows can still deny a request.
- `JAXE_REVERB_BYPASS=1` silences the mono convolution return while preserving the dry mixer and completion tickets.
- `JAXE_PAD_ROUTE=1` adds the controller effects bus while a DualSense speaker session is active over USB or Bluetooth. The main effect mix is the fallback on disconnect. The existing speaker opt-out overrides it.
- Unset these options and restart to restore normal behavior.

### Write-watch contention

ReVIctory 33f1823 parks a thread waiting for ownership of an individual block. In Jaxe, `watch::on_write` takes `guards()` before opening the block or accepting a write already handled by another thread. `locked` falls back from `try_lock` to a blocking mutex and records wait time and waits of at least 100 microseconds in `LOCK_WAITS`. There is no equivalent per-block spin loop to park. Check guard and journal wait totals separately under sustained streaming before considering a different lock design.

## Presentation, routes and native replay

- Set `JAXE_PRESENT_CSV` to a new file. Rows report call sequence, frame, base or generated, deferred status, microseconds since the log opened, call duration in microseconds and signed HRESULT. Writes are synchronous and can affect timing. This measures API returns, not scanout.
- In F10 → Quick pick the full loop → or ←. Both start at the same point. The next benchmark consumes the file once. A street route takes priority. Bookmarks still select a short loop.
- `JAXE_ROTATE=30,worker,queue` varies the late-read yield and eligibility for dedicated texture copies. Existing capability checks and fences still apply. Counters track yields and dedicated signals. No pools are resized.
- Point `JAXE_CAPTURE_BC1` at a new private file. The first successful GPU BCPack BC1 dispatch records its inputs and an output digest. Keep captures local because they can contain texture data.
- Run `jaxe replay-bc1 <file>` on a D3D12 host. The fixed decoder validates the size and both history chains, uploads the records, dispatches and compares the bytes read back. No executable code or handles come from the file. This covers one dispatch type only.
- Set `JAXE_CAPTURE_PLANES_AT` to a frame number and `JAXE_CAPTURE_PLANES` to a new private file. The synchronous capture stores the inputs, constants and command order for the final presentation planes. It records a digest after each copy, draw, HDR composite or alpha blend, before the debug panel. It bypasses deferred presentation for that frame. Frame warp, unsupported formats, multisampling, more than eight planes and captures over 384 MiB are excluded.
- Run `jaxe replay-frame <file> --pixel 12,8` to execute the recorded commands on D3D12 and see the raw bytes at that pixel after each command. Omit the pixel for digest comparison only. A mismatch stops the report at the first differing command. This replays final composition from captured textures. Earlier scene draws still require a RenderDoc capture.

Unset the switches to stop recording and rotating. Existing files are never replaced.
