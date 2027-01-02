# BUNT performance protocol

## Uncapped game tests

Run every live game test uncapped unless the user explicitly requests a cap. This includes reproductions, smoke tests, visual checks, warmups and every measured arm. Use an isolated test profile and leave the player's settings unchanged.

- For the CLI set `BUNT_FRAME_RATE=0` and `BUNT_VSYNC=0` explicitly. Omitting the frame rate can preserve the title's 60 FPS interval. Set `BUNT_LOADING_FPS=0`, `BUNT_PAUSE_FPS=0` and `BUNT_BACKGROUND_FPS=0` to remove phase limits. Keep the game in focus. `BUNT_PRESENT_CAP` controls resolution, so leave it at the matched display setting.
- In the launcher select **Uncapped**, turn VSync and the loading, pause and background limits off, then check the effective settings after presets and saved overrides. Record the final launch profile for each run.
- Verify the engine's `frame interval: asked by the title` entries show `interval=1ms` throughout the test and the log never reports `present: waits for the screen's refresh`. The `asked` value can still be 16.667 ms. Check for driver or external frame limiters. FPS alone cannot prove the cap is off.
- Flag a capped or unverifiable run and exclude it from uncapped performance claims. Keep its evidence and respect the user's launch limit before repeating a test.

## Lock the experiment

- Save an experiment note outside Git before looking at B. Include hypothesis, target and minimum gain, change and fallback, source SHA plus local patch, executable SHA-256, feature flags, assets, OS, CPU/topology, RAM, GPU/VRAM, driver, storage, power mode, game build, fixture, camera/input timeline, duration and sampler. Record effective settings including console, internal and output resolution, RT, detail, mods, FG, upscaling, refresh, cap, VSync and cache state. Verify these against the run log. Save a hash of the settings and evidence with each run.
- Use identical release settings for A and B. Build the instrumented engine with `cargo build --locked --release -p bunt-engine --features bench`. Confirm the actual launched executable with `Get-FileHash -Algorithm SHA256 -LiteralPath $exe`. Keep diagnostic builds, profilers, GPU timers, traces, screen recording and extra overlays out of scoring. Even setting `BUNT_GPU_TIMING=0` may change the path. Unset it. Do not mix builds that differ in instrumentation.
- Use disposable local fixtures, never a player's active data or installation. Separate caches per arm with equivalent seeds and history. For warm measurements do an unscored warm-up per arm, verify settled pipelines and zero new shader misses. Use fresh private seeds for **each** cold measurement. Include compilation in cold timings and report it separately. Never delete or overwrite a player's caches.
- One machine, one owner, one timing job. Confirm no live session, no downloads or competing builds, stable clocks and thermals. If the host is busy, do independent offline checks. Capture the effective path, fallback counters and connectivity to the reproduced symptom. Keep failed attempts with reasons. A crash or hang on B is a finding, never an outlier to discard.
- Compare A1 B1 B2 A2 then A3 B3 B4 A4 chronologically under each condition. Separate scenes, cold and warm, adapters and settings. Keep the two block results and ranges. If a run is invalid for an external reason record it and repeat its entire block under matched conditions. If a clean repeat still disagrees, explain the uncertainty or design a different test.

## Built-in drive

Check [launcher settings](../../../../launcher/src-tauri/src/launch/plan.rs), [route markers](../../../../crates/bunt-hle/src/benchfly.rs) and [CSV producer](../../../../crates/bunt-gpu/src/perflog.rs) in the tested revision. Use a staged test package with a disposable benchmark save and isolated data root. The launcher's **Run benchmark** applies a preset and uses the newer engine even when the older RX 6000 engine was selected for play. Confirm **actual** engine and resolution. A cap can hide throughput improvements.

**Never run the launcher benchmark alongside another session.** [The watcher](../../../../release/bench-watch.ps1) terminates matching BUNT processes by name. It selects the newest CSV and summarizes one-second bins. Check the matching process, timestamps, route, successful exit and device health yourself. The lossy summary and rate-limited `frame spike` messages cannot supply raw tails or event counts.

By default, skip the intro on benchmark runs. For direct CLI launches, put `-skipToIIS` first after `--` on every arm unless testing normal startup. Verify the recorded arguments.

For an isolated CLI test with a prepared fixture, use the known working launch arguments and settings for that fixture. Set `BUNT_DRIVE_BENCH=1`, `BUNT_DRIVE_LAPS=1`, `BUNT_PERF_LOG=1`, `BUNT_DRIVE_DIR` to a unique run directory, and `BUNT_DRIVE_DONE` to its `done.txt`. A `logs` subdirectory of the working directory must exist before launch. Use the same real-time speed and height for each arm. The default 20 m/s and a faster 50 m/s stress run are separate comparisons. Use an isolated copy of the prepared data per run. Keep the engine alive until a full telemetry row after lap end. Only terminate your own test process when appropriate.

### Checker inputs

Use one private parent directory per experiment and condition. It contains only the four or eight run directories named above. Keep failed attempts and visual captures in a separate archive. Use one layout consistently.

| Source | Files in each run directory |
|---|---|
| Launcher | Original `tp-log.txt` and `done.txt` from the lap, plus exactly one matched `perf-*.csv` and `settings-*.txt` copied from logs. |
| Isolated CLI | `tp-log.txt`, `done.txt`, `logs/perf-*.csv` and `profile.txt` written at launch. First line is the executable SHA-256, second line the actual arguments beginning with `run `, then every effective `BUNT_NAME=value` on its own line. |

For a CLI profile, use a clean test environment containing only the required runtime switches. Exclude credentials and personal data. Before launch, record the values from that same environment. Keep the profile private.

```powershell
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash
$settings = Get-ChildItem Env: | Where-Object Name -Like 'BUNT_*' | Sort-Object Name
@($hash, ($arguments -join ' ')) + @($settings | ForEach-Object { "$($_.Name)=$($_.Value)" }) |
    Set-Content -Encoding utf8 -LiteralPath (Join-Path $run 'profile.txt')
```

From the repository root run `python -B .agents/skills/bunt-performance/scripts/compare.py $comparisonRoot`. Default comparison changes only the engine hash. For a single effective environment change on the same binary add `--variable BUNT_COPY_SLAB_REUSE` with the actual key. Inspect the JSON and `$LASTEXITCODE`. Save the report privately. For one capture use `--inspect $oneRun`, which is diagnostic only.

Each scored lap needs one `viewport check required route_blake3=` marker with 64 lowercase hex digits before the lap starts. Require the complete viewport pass and matching camera verdict after lap start, with at least 10 samples, 90% tracked, no stall and no camera mismatches. The reporter can drain the lap end event on either side of the verdict. The default street height is 1.5 m when BUNT_STREET_ROUTE is set. Other routes default to 6 m. The digest must match across all runs in that comparison. Separate drive comparisons may use different routes. Use `--inspect` on a single legacy run without either marker for diagnostics only (exit 3). Missing, mixed or malformed route evidence invalidates a comparison (exit 2).

The checker compares recorded settings, hash, route, order and time coverage. It ignores per-run output locations and normalizes launcher/data paths rooted at the run directory. Keep other recorded paths stable by staging equivalent inputs at the same isolated location between runs. Confirm actual contents and seed equivalence manually. Do not edit logs to force a match. The script cannot verify driver, fixture, title state, background load, actual exit, omitted switches, hardware identity or visual parity independently. If those checks fail, invalidate the comparison. For other workflows retain equivalent evidence with the same decision rules.

On supported Ryzen systems the launcher may alternate CPU worker settings during the first two regular benchmarks. For an unrelated comparison, pin the same `BUNT_CPU_BALANCED` value in the test profile's Extra field and verify the resulting worker counts. See [how the launcher scores a lap](../../../../launcher/src-tauri/src/tune/score.rs).

The launcher can replace paths and other settings with `<redacted>`. The checker still detects regressions and reports **REVIEW** on otherwise clean comparisons. Verify the run pairing, configuration and cache seeds against the original private run notes. Leave any unverifiable comparison unverified. Keep the launcher's redactions intact.

The checker reads the perf CSV by column name, so captures of older and newer engines can stand side by side. Two differences between them always need a decision.

- **Focus** · An engine that writes `window_foreground` must show 1 in every second of the lap. A lost or blank reading invalidates the run. If only one arm records the column, the result is **REVIEW** and names the other runs. If no run has it, the result is **REVIEW** too. Show separately that their window was in front. One engine can never write both forms, so a mixture under one hash is invalid.
- **Laps in the background** · A runner that keeps the desktop in front and the game visible, but never active, records 0 in every second. Say so with `--background` on `compare.py`, `merge.py` or `turns.py`. Every run that has the column must then show 0 in every second of the lap. A 1, a blank or a mixture with foreground runs is **INVALID**, and so is a recorded `BUNT_BACKGROUND_FPS` of 5 to 60 in any arm, since the engine then holds a game in the background to that rate. The report carries `focus: background`. Such a comparison is never clear: at best it is **REVIEW**, for equal conditions only and not for foreground play. That holds for all three scripts. `turns.py` keeps what it found in `finding` and exits with 3, or with 1 for `SLOWER`. Runs of an engine without the column are named, and the runner's record has to show the same state for them. The column is 0 for a minimized window too, so that record also has to show the window was visible. Never use the option for a lap that lost the focus.
- **Scene** · `route_blake3` covers the camera path, not the world around it. Since `b938e64e` the drive clears police activity and since `cb45e459` it pauses the clock in another way. The checker reads both from `tp-log.txt` and reports **REVIEW** when runs differ. Older laps are no baseline for newer ones without that check.

### Scoring and limits

The checker accepts one clean, finished, real-time lap per launch. It trims five seconds after lap start, scores complete rows bounded by adjacent timestamps and requires a row covering lap end. It checks each overlapping row against elapsed time within 125 ms. After every complete scored row, the sum of raw intervals since the first complete row must match that same span of CSV timestamps within 125 ms, allowing up to one additional microsecond of shortfall per frame for truncation. Partial edge rows stay outside this cumulative check. Measured duration must still be within 2.5 seconds of the target to allow for those edges. Clock drift or a delayed logging sample can also trigger a mismatch. Investigate the original log before attributing it to lost frames. Keep at least 60 scored seconds and 1,000 intervals. Review excluded edges. Extend observation for rare stalls or sparse p99.9 samples.

- Use the individual `present_us` values. FPS = count / summed seconds. Percentiles use nearest rank, sorted index `ceil(q × n) − 1`. Record p50, p95, p99, p99.9, maximum, counts and rates at **≥50, ≥100 and ≥500 ms**. Report all attempts. Separately inspect the largest intervals against adjacent frames and logs before naming a cause. `python -B tools/frame_tails.py $oneRun --table` lists them with their recorded clues and is diagnostic only. Never average per-second percentiles.
- For each arm use the median of per-run FPS and percentiles with min–max spread. Compare relative deterioration from A. For hitches use total events divided by total scored minutes per arm. The 500 ms rule uses counts over matched laps. VRAM in BUNT's `*_mb` fields is MiB. Compare peak and median, minimum headroom, over-budget samples, drops and workload-specific counters. A software limit is separate from the DXGI budget.
- Check cadence per run, including in `--inspect`. `over_60hz_frames` counts raw intervals longer than 1/60 s (16,667 µs or more). Divide by `frames` to compare shares when counts differ. `longest_over_60hz_frames` counts the longest consecutive stretch. `worst_60_frames_ms` is the maximum duration of any 60 consecutive intervals, sliding one frame at a time across CSV rows within that run. More than 1,000 ms means at least one such stretch averaged below 60 FPS. Near the threshold, check clock precision and limiter jitter. A single stall can dominate a window. The meter can run before a deferred Present completes, so inspect display cadence, generated frames and latency separately.
- The report's `pooled` section gives p99, p99.9 and maximum over all scored intervals of each arm and the B minus A differences within each block. It uses the same nearest rank and weights each run by its frame count. Pooling adds no samples. At 11,500 frames the 12th slowest sets p99.9. One bad run can move the pooled tail while leaving the four-run median unchanged. Investigate disagreements. A pooled p99 or p99.9 past the limit of the per-run figure is **REVIEW**, and so is a B median of `worst_60_frames_ms` that is more than 8% longer and past every A run, or one B run more than 25% past the worst A run. `beside_verdict` lists other figures that are worse in B (the 1% and 0.1% lows past the p99 and p99.9 limits, a much longer stretch over 1/60 s). They do not change the verdict. The merge check prints them next to it.
- CSV `dropped` averages dropped draws per frame to one decimal place. One in 50 rounds to 0.0. When available, `activity.lap.classified_window` reports cumulative `classified_drops` changes between at least two strictly ordered optimization samples inside the complete scored CSV rows. If every A run has that evidence and any B delta exceeds the highest observed A delta, the checker requests review. Compare sample counts and spans, reasons and exclusions before attributing a difference. Classified work includes indirect and dispatch failures. Samples can miss both edges. Missing or ambiguous windows stay unknown and leave the legacy check in place. A clear timing verdict cannot establish zero lost work.
- Initial BUNT warm-drive limits follow [VODKA's fast-drive budgets](https://github.com/skuza-oss/vodka/blob/v0.7.7/scripts/virage/budgets.v1.json). Flag FPS loss **>3%**, p95 **>8%**, p99 **>12%**, p99.9 **>15%**, or extra 50/100 ms hitches **>3 / >0.5 per minute** respectively. Any additional ≥500 ms freeze fails. These screening limits still need calibration against Jaxe runs. Set tighter limits where the workload needs them. Predeclare memory and other workload-specific limits. Do not apply VODKA's RT or Bind pool limits to total BUNT VRAM.
- Exit **2 INVALID** for unusable, mismatched or contaminated evidence. Exit **1 REGRESSION** if any automatic limit fails. Exit **3 REVIEW** for diagnostics, a single block, wide spread, extra hitches below the thresholds, a pooled tail or a slowest stretch that is worse though the medians are not, window focus that no run recorded, worse isolated stalls, boundary stalls, VRAM growth beyond baseline spread or increases in over-budget samples or peak dropped draws. Investigate before deciding. Exit **0 TIMING_CLEAR** covers the automatic checks only.
- For any claimed gain, use `block_deltas` (B minus A within each ABBA block, two runs per arm). Require the intended direction in both blocks and an overall gain greater than both the planned minimum and `baseline_range` (maximum A minus minimum A). If a target is noisy, report inconclusive. Check each run for worsening memory or latency over time. Do not average a failing scene into another scene.

### Merge evidence

Before collecting a drive comparison, write `builds.json` in its private parent directory alongside `A1`, `B1` and the other runs. Set `$base` and `$head` to the full current target and reviewed source commit IDs. Set `$baselineExe` and `$integratedExe` to the actual release executables built from the target and proposed merge respectively.

```powershell
$builds = @{
    base = $base
    head = $head
    A = (Get-FileHash -Algorithm SHA256 -LiteralPath $baselineExe).Hash.ToLowerInvariant()
    B = (Get-FileHash -Algorithm SHA256 -LiteralPath $integratedExe).Hash.ToLowerInvariant()
}
$builds | ConvertTo-Json | Set-Content -Encoding utf8 -LiteralPath (Join-Path $comparisonRoot 'builds.json')
```

If the change affects only one effective environment setting on an unchanged engine, add `variable = 'BUNT_NAME'` with the actual key inside the table. Confirm the settings came from the two revisions. A switch comparison on the candidate alone cannot establish the effect of changed engine code.

The [merge check](../SKILL.md#before-merging) rescans the original captures using the [limits above](#scoring-and-limits). Only `TIMING_CLEAR` clears the drive check. For redacted inputs that require review, preserve them and collect a matched isolated CLI comparison with verifiable settings. Never relabel old runs for a new revision. Keep build records and raw data private. Report the two revisions, setup, repetitions, results and remaining checks in the review.

## Visual and motion review

On separate runs capture **A, unchanged A, B** with matching inputs, camera, cache readiness and rendering settings. Keep original high-resolution frames, clips and hashes tied to the builds. Choose representative moments in the affected scene and a control. For broad graphics changes include indoor shadows, day and night city, fast motion and rain or reflections.

Match by scene content. Inspect full frames, local differences and the actual motion clips. Use the unchanged control to judge noise. Check missing draws, texture detail, shadows, lighting, reflections, HUD, shimmer, ghosting, popping and frame pacing. For automatic image comparisons check a known defect triggers detection. Explain intended differences. Unmatched scenes, missing rendering or unexplained degradation block a win. Confirm stable restart, fallback, input response and absence of device resets.

## Why these checks

- [VODKA's measurement guide](https://github.com/skuza-oss/vodka/blob/da4549a766325faecbd58d7c0b830b1614d2b44b/docs/development/performance.md) and [experiment ENG-0004](https://github.com/skuza-oss/vodka/blob/v0.7.7/docs/engineering/lessons.md#L23-L27) show why a memory saving cannot offset a worse streaming tail. Count short hitches and long freezes separately. Attribute a gain to a single patch only after testing it in isolation.
- [Ctavi](https://github.com/hacktymusprime/ctavi/blob/a98b83e08ecd04d18476d6ed27d1a89e68ab2e8d/docs/ab-testing.md) uses balanced ordering to reduce drift. [Revive](https://github.com/VictoryX-dev/Revive/blob/6372f99a46f3cc4913157121d01b4a4e1518d7b4/docs/BENCHMARKING.md) separates evidence by workload and build. [Strata](https://github.com/HyperExtendedReality/strata/blob/da9b727bcdf0e30bb03f98ee43d2b8cc48622a51/tools/bench-check.py) validates benchmark inputs before comparison. These inform BUNT's checks. Shared fork history is not independent hardware evidence.

### Reading the additional per-drive evidence

- The digest comes from the same tp-log as the lap. This checks consistency across arms. It cannot certify the origin of edited logs. Require the current detached camera v2 marker unless the effective BUNT_DRIVE_CAMERA is 0. The pass and zero camera-mismatch verdicts must precede the final death count. Legacy unmarked runs remain available for inspection.
- For each single scored lap, use the inverse mean of the slowest 1% and 0.1% of raw present intervals, rounding the count up. Report the mean frame time separately from the percentiles. Use the existing order from present_us for adjacent jumps strictly over 10 ms and their fraction of all adjacent pairs. These describe frame pacing without identifying its cause. Never join separate runs. New summary values follow the same per-run and block conventions as the existing metrics.
- Each run's pressure object reports samples, minimum, median and maximum by original column over the same whole scored rows. Missing readings stay null. Process CPU is a share of all logical processors. Submitter CPU is a share of one. Keep process private resident, process committed, available physical RAM, shared GPU use, local GPU use and local budget distinct. Memory columns ending in _mb use binary MiB. Zero host RAM readings are ambiguous on query failure and omitted. Shared memory zero may also reflect a missing GPU sample. These are row observations, not time-weighted averages or continuous peaks. Do not compare incomplete series without checking sample coverage.
- The additional low, pacing and pressure summaries do not introduce new timing thresholds. Existing hitch counters use inclusive thresholds. Keep the separately defined VIrage interval and eligibility rules for that benchmark.
