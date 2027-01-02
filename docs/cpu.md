# CPU paths and storage workers

The same x86-64 executable selects instructions at runtime. Building from source needs
Rust 1.89 or newer for the AVX-512 intrinsics. The pinned toolchain already supports them.

## AVX1 compatibility on Windows

BUNT automatically selects the compatibility path on x86-64 hosts with
usable AVX and SSE4.2 but no AVX2. This includes Sandy Bridge and Ivy
Bridge CPUs when the operating system enables AVX. Run `bunt-engine.exe cpu-probe`
to check the features visible to BUNT. The startup log reports
`legacy AVX compatibility selected` when the path is active. Selection
is independent of the launcher CPU, memory and graphics settings.

| Feature | What the loader does |
|---|---|
| AVX2 | Uses same-length AVX equivalents for selected bit operations, moves, blends and broadcasts. Handles other supported integer, shift, shuffle, masked access and gather instructions in the exception handler. |
| FMA3 and F16C | Evaluates fused operations and converts half precision with the original operands and rounding mode. |
| BMI1 and BMI2 | Handles ANDN, BEXTR, BLSI, BLSMSK, BLSR, BZHI, MULX, PDEP, PEXT, RORX, SARX, SHLX and SHRX. |
| ADX and MOVBE | Updates the affected carry or overflow bit and handles byte-swapped reads and writes. |
| [TZCNT](https://www.felixcloutier.com/x86/tzcnt) and [LZCNT](https://www.felixcloutier.com/x86/lzcnt) | Prepares registered count sites when the CPU would silently execute an older instruction instead. |

The loader prepares a separate derived image in the normal image cache.
The original files stay unchanged. Startup and late-loaded title DLLs
use the same policy. Inspection and AVX2 hosts skip this work. The
`legacy AVX image prepared` log line reports direct replacements and
count sites. These are static counts. The periodic console instruction
debug report includes the number of faults handled so far when nonzero.

### Limits and recovery

Frequent faults can be expensive. Synthetic CPU tests do not establish
gameplay speed or compatibility on every processor. Unavailable Windows
extended state, inaccessible operands, unsupported segments and unknown
instructions can still stop execution. The loader handles up to 128
concurrent title images and retains up to 128 distinct count tables.
It does not translate BUNT itself, the allocator, host DLLs or plugins.
Keep portable compiler settings when building for another computer.

Set `BUNT_LEGACY_AVX=0` and restart to disable the whole path. This also
selects the ordinary image cache. `BUNT_LEGACY_BMI=0` disables only the
13 BMI operations listed above. Disabling required translations can
leave a CPU unable to run the title.

### Verification

Run `cargo test --locked -p bunt-loader --lib` for the portable checks.
On a Windows reference machine with AVX2, BMI1, BMI2, FMA and F16C,
run `cargo test --locked --release -p bunt-loader --lib console_insn:: -- --include-ignored --nocapture`.
A child process compares synthetic instructions with native hardware
and exercises Windows exception delivery and a prepared test image.

## Comparing settings

Change one switch at a time and restart BUNT. Use the same save, route, graphics settings,
frame cap and shader cache. Compare frame times and stutters over several runs.

| Switch | Default behavior | Override |
| --- | --- | --- |
| `BUNT_BCPACK_FAST` | Standard textures use fast-bcpack where eligible. BC7 strips use [packed indices](stream-work.md) on AVX2/BMI2 CPUs by default except on AMD families below `0x19` (before Zen 3), where `pext` uses microcode. This preserves the library path for compatible small chunks. Large BC6/7 requests can use the wide strip decoder. | Set `0` for the strip decoder or `1` to prefer the library. Set `BUNT_BC7_PACKED=0` to disable packed indices, or `BUNT_BC7_PACKED=1` to force them on pre-Zen 3 AMD CPUs. |
| `BUNT_SHADOW_AVX512` | Compare buffers in 64-byte chunks when AVX-512F and AVX-512BW are available. Shorter buffers and other CPUs use AVX2, SSE2 or scalar code. | Set `0` to skip AVX-512. |
| `BUNT_DSP_FMA` | Use AVX2 and FMA for mono convolution when both are available. Fused operations can change the last bits of the audio samples. | Set `0` to use the scalar calculation. |
| `BUNT_DSTORAGE_WORKERS` | Size the decompression pool using logical processors and RAM, with the launcher defaults below. | Use a positive number up to 64, or `auto` for a quarter of the logical processors, rounded down and limited to 2–8 workers or one on a single processor. |
| `BUNT_FAST_DETILE` | Thin RDNA2 `_S`/`_D` textures (256 B, 4 KiB, 64 KiB) use AVX2 256-byte micro-tile detiling when AVX2 is available. Thick 3D textures, XOR swizzles, R8 `_D`, and unaligned mip tails use the scalar strip path. | Set `0` to use the scalar strip path. |

For automatic scheduling on small and hybrid CPUs, see [fast driving experiments](stream-work.md#fast-driving-experiments). The launcher marks its own storage worker count so the engine can distinguish it from a manual choice. An explicit count in Advanced switches wins even if it matches the preset.

## CPU placement

Leave `BUNT_CORES` unset to select placement at startup. The log shows the
process mask, physical and logical counts, fastest processors, L3 sizes in
bytes with their processor masks, the selected mode and the reason.

- Two L3 domains can split task and recording work when they have equal
  nonzero capacity, equal numbers of logical processors and a uniform core
  class and SMT layout. Each domain must be whole and the two must cover
  the process mask without overlap. This includes equal 32+32 MiB and
  96+96 MiB pairs.
- With unequal L3 sizes, such as a 96+32 MiB Ryzen 9 X3D layout, the OS
  places the workers. Changing the order of the records cannot swap the
  jobs between the larger and smaller cache.
- Mixed core classes, including mobile Zen 5 and 5c, never trigger the
  automatic split. The fastest class needs at least 14 available logical
  processors and consistent L3 coverage for automatic binding. Smaller
  classes, clipped cores and unsupported processor groups stay unbound.

For comparison use `BUNT_CORES=free` to leave placement to the OS,
`fast` to request the fastest class and largest cache, `split_l3` to try
the two worker pools explicitly or `title` to use the title's core mapping.
Manual `split_l3` still requires two disjoint masks of equal width covering
the available processors, with at least four logical processors in each.
It can split unequal cache sizes. Manual `fast` retains its 12-processor
minimum. `BUNT_CCD_SINGLE=1` with `fast` requests one sufficiently large
domain on a symmetric CPU.

To inspect the host without launching a game, run
`cargo test -p bunt-hle inspect_host_topology -- --ignored --nocapture`.

## Worker budgets

The Windows launcher chooses a worker budget automatically on the current
engine. It checks the CPU manufacturer and name, then cross-checks physical
cores, logical processors and Windows efficiency classes against the process
affinity mask. The GPU does not select a CPU family. If the readings disagree,
the mask excludes processors, a process CPU set is selected, or the topology
spans multiple processor groups or sockets, the launcher skips CPU-specific
tuning. The RX 6000 rollback engine and irradiance diagnostic runs retain
their own settings.

| Detected CPU | Automatic changes |
| --- | --- |
| Ryzen, 4, 6 or 8 cores with SMT on | Five recording contexts, one compiler per three threads and one Opus worker per four threads, rounded down. Excludes Threadripper. |
| Recognized uniform Intel Core i, 4 or 6 cores with HT on | One Opus worker. Limit compilers to physical cores minus two, with a minimum of two. |
| Recognized uniform Intel Core i, 8 cores with HT on | Apply the same compiler ceiling and leave audio alone. |
| Listed Intel Core or Arc G3 with two or three efficiency classes | Allow one compiler per fastest core plus one per pair of cores in the next class, with a minimum of two. Ignore SMT siblings and any third class in this calculation. Keep audio and recording at their standard settings. |
| Other CPUs and ambiguous layouts | Keep standard settings. |

The Intel model lookup covers 184 uniform and 217 hybrid desktop and mobile
models from the [Intel catalog](https://www.intel.com/content/www/us/en/ark.html).
It preserves model suffixes. The detected physical count and fast-core count
must match the listing. On three-class CPUs the two slower class sizes must
also agree. If Windows combines E and LP cores, the model's ordinary E count
limits compilation. For CPUs with only fast and LP cores, the second class
is the LP class. The launcher leaves unknown models on standard settings.
Ryzen uses its own family, physical core and SMT checks. If its brand string
includes a physical core count, that must agree with Windows too.

Intel compiler limits only take effect below the engine's Auto worker count,
including the Radeon ceiling of eight. For example, an i5-12400F with 6 cores
and 12 threads gets four compilers and one Opus worker. With HT off, it
keeps Auto. Uniform Intel models must also match their listed physical
core count. Disabling E-cores on an i5-12600K cannot select the i5-12600
preset. With SMT off, an 8-core Ryzen keeps Auto even though its thread
count matches a 4-core Ryzen with SMT. The hybrid Intel calculation works
with or without HT. It counts fast cores directly, then checks the available
threads for the Auto ceiling and storage budget. The launcher leaves CPU
placement to the engine and Windows.

Storage stays under engine control through 16 logical processors. Above 16,
the launcher normally requests eight workers. For Intel hybrids above 16,
limit that request to one worker per four threads, rounded down, and at most
four with up to 16 GB of RAM or six with up to 24 GB. For example, a 6P+8E+2LP
laptop with 22 threads and 16 GB gets four storage workers. On the rollback
engine the original eight-worker request above 12 threads still applies.

The compiler count is for play. **Compile Shaders** has no game beside it and
[uses more of the processor](shader-workers.md#more-workers-while-nobody-plays).

Explicit shader build settings and individual Advanced switches take
precedence. `BUNT_CPU_BALANCED=0` disables the profile. A value of `1`
uses the matching profile even after a negative comparison. It cannot
bypass CPU checks. The launch summary and log show the selected policy.
Direct engine launches keep their own defaults.

### Model-specific scheduling

These additions are automatic on the current Windows launcher with the full
listed core and thread counts. Turning off HT, hiding cores, selecting an
unrelated suffix or using an inconsistent layout skips the model addition.
The normal hybrid worker calculation can still apply with HT off.

| Model | Launcher choice | Scope and evidence |
| --- | --- | --- |
| i5-12400F | `BUNT_HELPER_PRIORITY=above` | Raise the wide refresh pool, lander and late helper to above normal. Keep the dedicated submit thread at its existing priority. [VIctory-INTEL 80c70b71](https://github.com/djesseazy/VIctory-INTEL/commit/80c70b719f2cd0c21d7acbb2b19caccc469b43ba) |
| i5-12600K | `BUNT_SUBMIT_AHEAD_PRIORITY=above` | Lower only the dedicated submit-ahead thread from highest to above normal. Keep existing eager close behavior. [vodka e4ac1e54](https://github.com/skuza-oss/vodka/pull/3252) |
| i5-13500H | `BUNT_TITLE_PRIO_CLAMP=normal` | Cap normal game priority requests at normal. Keep lower priorities, time-critical audio and background mode unchanged. [JustCity faa9574a](https://github.com/JustNowaa/JustCity/commit/faa9574abc55d267ec4db2184240ba7256a95a09) |

The i5-13600KF had `BUNT_SUBRENDER_ORDER=1` here, which lets one long, ready recording task start early at a time ([clancy-larp 43b986fd](https://github.com/ka1qux/clancy-larp/commit/43b986fded0c9d6d1b60d6ec66da2c92ef6e2a82)). No launcher sends it any more. The gain is another port's measurement and was never checked here, while the title's code says that the game can stand still for good with it. The title keeps pages for the commands of its oldest jobs that are not done, as many as it has recording threads. In its own order those are the jobs that run. A job ahead of its turn is one more and has only the few pages that all share. Where they run out its thread stands in the middle of a call, with the locks it holds, until every older job is done, and one of those may need such a lock. No freeze of this kind was seen here. Tequila had reports of games that stood still for good, all with five recording threads and jobs ahead of their turn, and lends such a job pages since. We do not. It is no harmless trial. Who sets `BUNT_SUBRENDER_ORDER=1` under Advanced switches still gets it, on any processor.

With it set, the recording scheduler checks the supported game build and both queue call
sites. It measures phase duration, looks ahead up to 24 queued tasks within
the current batch and considers ready work averaging at least 3 ms. It keeps
the next dequeue in FIFO order after a promotion. It leaves wake events,
submission order and affinity unchanged. The upstream result used a CPU
affinity restriction. BUNT makes no such restriction. These are candidate
settings for local comparison, with no guaranteed frame-rate gain.

**Do not turn recording order on as a harmless trial.** The title keeps pages for the commands of its oldest jobs that are not done, as many as it has recording threads. In its own order those are the jobs that run. A job ahead of its turn is one more, and has only the few pages that all share. Where they run out its thread stands in the middle of a call, with the locks it holds, until every older job is done, and one of those may need such a lock. Then the game stands still until its watchdog ends it. This is a reading of the title's code and a model of it, not a freeze seen here. Tequila had reports of games that stood still for good, all with five recording threads and jobs ahead of their turn, and has lent such a job pages since. Neither `1` nor `longest` does. `BUNT_RECORD_TIMES=1` tells how few shared pages are left in play ([frame lab](frame-lab.md)). The i5-13600KF is the one processor whose launcher profile sends `1`.

`BUNT_SUBRENDER_ORDER=longest` keeps the one place ahead for the frame's longest job and those of at least seven eighths of its time. The longest, usually the lighting, comes into the queue some milliseconds after the first jobs. With `1` it can find a job of 3 ms in that place and wait behind it. Everything else is as with `1`: one job ahead at a time, and the next one by the title's order. No launcher sets it, and it is not measured yet. `BUNT_RECORD_TIMES=1` tells when each phase begins and which ends last ([frame lab](frame-lab.md)).

To keep the previous behavior for one addition, use `auto` for helper
priority, `highest` for submit priority or `1` for the title limit. An
explicit recording priority overrides automatic helper and submit choices.
The new switches require a matching engine and launcher build.

### Six to eight recording threads

The title records a frame on five threads of its own, and only with those does it use its async compute. The engine stays with five unless somebody asks for more:

- **Recording workers** in F10, or `BUNT_SUBRENDER_WORKERS` from `6` to `8`.
- A processor with more than 12 threads while async compute is off, which then gets eight. `BUNT_ASYNC_COMPUTE=0`, `BUNT_ONE_QUEUE=1` and `BUNT_IRRADIANCE_GUARD=1` turn it off. With ray tracing on, `BUNT_LIGHTING_SCHEDULE=0` and `BUNT_GPU_WORK_REDUCTION=0` also lead to eight.

A GeForce with the launcher's defaults has five, like a Radeon.

`BUNT_CONTEXT_NUMBERS=1` is a trial for those with more than five, off by default. Each recording context has a number by which its lists are known. The title's five threads draw with 0 to 4, its compute queues have 5 to 10, and in two places it asks by the number whether a list is a compute queue's. The sixth to eighth thread draw with 5 to 7, so their lists get the wrong answer. With the trial the answer is always no, which is right as long as async compute is off. What the title does with the wrong answer is not known, and nothing wrong was ever traced to it. The two places are from larpmore, which changes them for its own eight threads. They are compared first, and where they differ nothing is changed.

To try it, choose more than five threads first. With five the switch does nothing. The log says `every context's number is one that draws` when it is in place. Look at the same spot without it and with it:

1. The towers of the city by night, for two minutes: do all lit windows go dark together for one frame? Another port saw that with more than five threads on RX 9000 cards and later found a missing barrier behind it, so it need not be this.
2. Shadows, reflections and water in rain: anything that flickers in one of the two only.
3. A picture that stands still.

Say which card, how many threads and what was different. Nothing different after that is worth knowing too.

### Changes shared by all CPUs

The shadow merge streams unbounded comparisons and stops the budgeted
scan before staging an excess range. It keeps the existing settle fallback
and selects SIMD from actual CPU features. The XMA output stage reads up to
two contiguous PCM slices and drains the written samples together. Both
paths run automatically, independently of the worker profile.
See [vodka 65921bd0](https://github.com/skuza-oss/vodka/pull/2057) and
[vodka 7c6c5d18](https://github.com/skuza-oss/vodka/pull/2710).

### Checking the preset on your PC

Balancing starts on when a profile applies. The launcher never schedules
extra game starts. Scoring requires an engine with the `bench` feature
(`cargo build --release --locked -p bunt-engine --features bench`). A plain release
build still picks profiles, but cannot write the performance log for this
comparison. With **Shader build threads** on Auto, empty Advanced
switches and the same power mode, choose **Run benchmark** twice. The first
complete lap measures balancing and the second uses standard settings.
The comparison needs two valid [detached camera](frame-work.md#drive-camera)
laps. It skips failed runs, respawns, custom benchmark overrides and the
legacy chase camera. A pending score from the older camera is discarded.
Completed balancing decisions are preserved.

The launcher keeps balancing on if average FPS improves by at least 2%
and the 1% low holds or improves. Otherwise it switches off. The 2% margin
is a heuristic for run-to-run variation. Two runs can still be affected by
cache warm-up, background load and the benchmark's 60 FPS cap. The result
applies to the same policy, CPU topology, launcher version, CPU, thread count,
RAM, GPU, driver and shader wave width. Delete `logs\cpu-balance.json` to
repeat the pair.

For a separate storage test, set `BUNT_CPU_BALANCED=0` and compare
`BUNT_DSTORAGE_WORKERS=4` with `8` on 16 threads.
On 12 threads compare `3` with `4` if textures arrive late.
Keep storage priority fixed. Record p95 and p99 frame times, frames over
50 ms per minute, late textures, audio gaps and startup time. Fewer
workers may reduce competition while driving but also delay texture
delivery or shader compilation. On laptops keep the same power mode and
graphics adapter.

## Page size of the game's memory

The console gives the game its large heaps in pages of 2 MiB and its graphics memory in pages of 64 KiB. Here it gets ordinary pages of 4 KiB. A processor remembers where a few thousand pages are and looks the rest up again. AMD's join four neighbouring pages to one entry, but only while they are neighbours in physical memory as well.

`BUNT_PAGES_64K` asks Windows for pages of 64 KiB instead. Windows gives them without a special right and may refuse: then the memory is made as before. It is a trial, off by default, and no gain has been measured.

| Value | What it does |
| --- | --- |
| not set, `0` | Nothing is asked for |
| `1` | The game's large heaps, the streaming arena and the physical pages |
| `heaps`, `arena`, `sections` | Only these, with commas between |
| `count` | Nothing is asked for. The log says how much more memory pages of 64 KiB would hold |

Look for `title memory by the pages asked for` a minute after the first frames and again after five. It lists what the game asked for, by kind and MiB, also without the variable. With it, `title memory in use` says from a sample how much of each kind is in memory. Nothing more is committed, but a page of 64 KiB is in memory whole once any of it is used.

`tools/lap/pages` measures what each kind of memory costs on a PC, without the game.

## DirectStorage while driving

The first visit to an area still reads and decodes new assets. Later visits can reuse
decoded file data from the `dstorage` cache, even after restarting BUNT. BCPack textures
and plain ZLIB requests with destinations of at least 16 KiB share the existing files
and use separate size limits. Memory sources bypass the cache.

Use the launcher's Advanced switches to compare the same route with one change at a time.
Compare first visits and repeat visits separately. Watch for long frames and late textures,
especially on 8 GiB cards. A cache hit reads more bytes from disk than the compressed
source, so slower drives may benefit from disabling plain ZLIB caching.

| Switch | Default | Effect |
| --- | --- | --- |
| `BUNT_DSTORAGE_PRIORITY` | `auto` | Workers start below normal. One worker on up to 12 logical processors or two on larger CPUs can temporarily raise priority for a backlog or an overdue request. A fixed value from `-2` to `2` disables the boosts. Use `-1` for the previous behavior. |
| `BUNT_CPU_SAMPLES` | `0` | A diagnostic: `1` looks where each busy thread stands and writes every 30 s whose work fills the processors, by kind of thread, module and function. It needs no administrator. It takes about a tenth of a core, so a run with it is not one to time. 5 to 200 are the milliseconds between two looks (30). |
| `BUNT_TITLE_PRIO_FLOOR` | `0` | Set `1` to raise the threads that the title itself runs below normal (its streaming thread among them) to the level of its job workers while its update or render thread waits longer than usual. The waiting thread stands one above them for that wait, so that it runs and puts them back as soon as what it waits for is there. A frame in time changes nothing. `always` keeps them at normal. `BUNT_TITLE_PRIO_CLAMP` holds the other end. Not measured yet. |
| `BUNT_WAIT_PREDICT` | `0` | `BUNT_WAIT_SPIN_US` has a thread of the title's look for so long before it sleeps. Set `1` to have one look for 3 us only where its last three waits for the same object were twice that long or longer; every eighth looks for all of it, and a short wait ends the habit. `count` lets all look as before and writes every 30 s what the habit would do: how many looks it shortens a frame, how many of those would have missed what came within the time, and the time saved, for the update and render thread and for all others. Only waits without an end. Nothing without `BUNT_WAIT_SPIN_US`, which the launcher sends from 12 logical processors on. Not measured yet. |
| `BUNT_TASK_COUNTS` | `0` | The title's update is a graph of tasks. At each start and end of one it writes a table of 4 KB anew, under the lock all its workers ask for. Set `1` to write only what changes of it; every byte stays what the title makes it. `count` leaves the title's step and writes every 30 s how many there are a frame and what they take, and holds ours against it in one of 256. Only for build 1.0.2.1 and with AVX2, else the title's own runs. Not measured in the game yet. |
| `BUNT_DSTORAGE_LEVEL` | `0` | Set `1` to have a worker level with the title's highest threads (`BUNT_TITLE_PRIO_CLAMP`) while it holds a lock that the title or a submission waits for. It reads and unpacks at the priority above as before. Not measured yet. |
| `BUNT_DSTORAGE_PARALLEL_READS` | `1` | Workers open independent handles on demand. Set `0` to share one handle per archive. |
| `BUNT_DSTORAGE_STORE_ZLIB` | `1` | Set `0` to bypass plain ZLIB cache reads and writes while keeping BCPack caching. |
| `BUNT_DSTORAGE_ZLIB_CAP_MB` | `8192` | Plain ZLIB data limit in MiB. Zero disables plain ZLIB caching. |
| `BUNT_DSTORAGE_CACHE_GB` | `256` | BCPack data limit in GiB. |
| `BUNT_KEEP_MIN_FREE_MB` | `4096` | Target free space on the cache volume in MiB, with a minimum of 2048. Low or unknown space pauses new cache writes for 30 seconds. Reads continue. |

Limits apply to new writes. Lowering a limit or disabling caching leaves existing files intact.
On Windows error 1450, a worker releases spare buffers and pending cache copies and retries
the unread portion once. This leaves previously stored entries and active game requests intact.

## Descriptor reads

Readers check one of 4,096 writer counters selected from the 32-byte slot
address. Mixing in higher address bits separates common offsets in different
heaps. This reduces retries when unrelated descriptors are updated at the
same time. The counters use 512 KiB of system memory, up from 8 KiB.

`BUNT_TABLE_COPIES=1` spares the title's copies of single views that change nothing. The passes of a frame share tables of views, and the title fills each of them anew every frame, one record to a call. Each call writes the record and takes the one lock over the slots of its heap, only to find the slot made of that record. With the switch such a copy reads the record and the slot's key and is done, without a lock. Record, slot and table are the same behind both. It is off and not measured in the game. `BUNT_RECORD_TIMES=1` says what the copies cost, how many change nothing and how many went the short way ([frame lab](frame-lab.md)). `BUNT_TURNS=table-copies` switches it within a lap.

## Texture cache

Changing between the fast and original decoders invalidates the decoded texture store.
Expect it to refill on the next launch. Compare cold runs separately from warm ones,
since cache hits skip decoding.

`BUNT_BCPACK_SCALAR=1`, `BUNT_BCPACK_AVX2=1` and `BUNT_BCPACK_OLD_BC7=1` keep the
original decoder. Custom tables and requests larger than 4 MiB of decoded output also use
the original implementation to bound temporary memory. If the library fails or leaves
nonzero trailing bytes, BUNT runs its original decoder to check the input.
