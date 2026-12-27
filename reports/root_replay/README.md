# Adjacent root bindings on recorded lists

**Experimental, off by default.** In a CPU replay, a run of nine adjacent bindings takes one state lock instead of nine. Every setter still runs. How often this happens on a Windows city drive and how much of that CPU time delays presentation are unknown.

The [city report](https://github.com/sak0a/BUNT/blob/2306f6b48454c33296d41ede29f09c804b50ce7e/reports/windows/README.md) motivates looking at draw workloads. Its GPU costs cannot establish a CPU bottleneck. [Upstream recorded lists](https://github.com/JaxeMaster/Jaxe/pull/627) and the [recorder's notes](../../crates/jaxe-gpu/src/list/noted.rs) suggest high binding volume. Neither gives the distribution of adjacent bindings. This trial requires no equivalent consecutive draws or reusable descriptor contents.

## What changes

Build with `jaxe-gpu/batch-root-replay` to try it. The existing choice of whether to record lists is unchanged. With the new feature off or `diagnostics` on, the recorder still writes ordinary callbacks. With the feature active, the six graphics and compute table, SRV and UAV methods use a zero tag instead of the callback address. Replay tests that tag before decoding any function pointer. All records retain their original sizes, absolute end offsets and payloads.

- The recorder still consumes a table fill and the next eligible learned view size on the calling thread. Replay passes those captured values to the original setters in order. Even a repeated handle can advance the table serial, overwrite the prior layout or consume a different size.
- One worker or the draining thread owns a chunk during replay. One `with_state` guard spans only adjacent tagged records on that list in that chunk. Each other callback ends the run, including constants, heap changes, barriers, waits, cuts, mesh pairs, draws and close. A missing host consumes one record and earns no lock savings. No state or pointer is cached for the next chunk, list or recording.
- At most 86 bindings share one lock. With six words per record, the 86th triggers handoff at 516 words. The tradeoff is a longer uninterrupted lock hold and a tag check on other commands. There is no reduction in stream words, descriptor writes, upload bytes or draws from this mechanism.

## Reproduce the portable experiment

From a clean checkout containing commit `703aff4925589195a9a1145e29b9709be2002028` in Git history, use Python 3 and the project's Rust 1.98.1 toolchain. Use a fresh private output directory and one timing owner on an idle host.

```sh
out=$(mktemp -d)
python3 -B reports/root_replay/build.py "$out" &&
  python3 -B reports/root_replay/measure.py "$out"
```

[build.py](build.py) extracts the reference from that Git object and both candidate arms from the working tree. It builds separate verification and timing executables with `rustc -O -C codegen-units=1`. The timing run creates a private `timing.jsonl`. Check the SHA-256 on every row against the build output. Each row has nine sorted samples, so use process order to assess drift.

[The fixture](replay.rs) includes the actual record, handoff, replay, drain, submission drain, latch, state accessor, root setters and table-offset reader. It uses synthetic lists, a fixed frame, a simplified heap and persistent lookup, injected thread-local fills and substitute GPU callbacks. It compares all setter arguments, including overwritten values, plus state at observation points. It checks the following cases.

- A table becomes a view in the same slot and then a table again with profiling off. The intervening draw sees the view. Restoring the table preserves its transient layout and offset.
- A graphics refill of the same handle advances the serial. Graphics and compute sizes for the same address are consumed separately, and a UAV leaves the SRV size available. A different replay thread has conflicting pending metadata.
- Barrier payload relocation, mesh pair extension, an intervening binding, a draw callback with a checked four-word payload, handoffs at 511/512/513 words, a real worker taking a handed-off chunk in the fixture, two lists with 20,000 seeded operations, reset, close, release and a missing host exercise boundaries.

Base, feature off and feature on produced identical output across 15,733 setter calls and 20,091 total lines (SHA-256 `d7ce527fa4c7d6ae1d7ab5c7e47760cfcbcd330675e7eb0fb51f1d5057991c64` on the Mac). In the seven-binding check the three arms acquired 7, 7 and 1 state locks. Each counted ten logical calls including setup, draw and barrier. Eight local fault injections failed separately. They changed a mesh offset, draw payload, captured size, fill, bind point, savings count, hostless progress or lock grouping.

## CPU measurements

Apple M5 Max, 18 CPU cores, 64 GiB, macOS 27.3 arm64. Each condition used two complete A B B A blocks. A is the pinned base. B is either the opt-in build or the feature-off control. Each process warmed up for one window, then measured nine windows of 20,000 rounds of 60 logical calls. A round repeats the indicated number of bindings followed by an inert draw callback. Timing includes capture, synchronous drain and a final state lock for the optimizer barrier. The binding mix cycles through the six methods with fixed slot types, no fresh fills and no learned sizes. No real GPU work, contention, worker scheduling or driver calls are timed. Profiling is off and the compiler may remove counter checks.

Rows show the median [minimum, maximum] of four process medians per arm in ns per logical command. Block columns give B minus A in the same units. The preselected target was at least 10% lower median time for runs of eight or more, beyond the full A range and improving in both blocks. A control slowdown above 3% requires investigation.

### Final fixture

| Mode | Run | A | B | Change | Block 1 | Block 2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| batch | 0 | 3.755 [3.396, 4.050] | 3.726 [3.671, 4.767] | -0.8% | +0.352 | +0.115 |
| batch | 1 | 5.307 [5.171, 5.360] | 4.691 [4.555, 4.785] | -11.6% | -0.620 | -0.592 |
| batch | 4 | 6.952 [6.909, 7.094] | 5.342 [5.305, 5.411] | -23.2% | -1.716 | -1.537 |
| batch | 9 | 7.644 [7.594, 7.696] | 5.429 [5.390, 6.562] | -29.0% | -1.630 | -2.254 |
| batch | 59 | 8.294 [8.248, 8.336] | 5.734 [5.677, 5.927] | -30.9% | -2.601 | -2.449 |
| off | 0 | 3.637 [3.266, 3.741] | 3.777 [3.761, 4.759] | +3.8% | +0.757 | +0.139 |
| off | 9 | 7.641 [7.592, 7.742] | 7.611 [7.559, 7.865] | -0.4% | -0.100 | +0.114 |

Timing executable SHA-256 values

- base `04ae5b1e530ffd83a5d0b05fa9f50fa4139e714bdf2f79a8d9c36f142414a36e`
- off `566f37111e65620e51b5a07b63521d91ec16bca177e47053099ce284a369399e`
- batch `e15836b469698400824bcbb94b50912c75e388acd118edd1a9fb1861de98d5cf`

### Earlier fixture before the extra alias and payload checks

| Mode | Run | A | B | Change | Block 1 | Block 2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| batch | 0 | 9.960 [7.138, 14.571] | 12.599 [10.278, 17.007] | +26.5% | +5.933 | -0.506 |
| batch | 1 | 18.625 [11.301, 29.459] | 11.144 [9.934, 11.484] | -40.2% | -14.780 | -2.372 |
| batch | 4 | 15.233 [14.703, 17.239] | 12.660 [12.284, 13.980] | -16.9% | -2.479 | -2.933 |
| batch | 9 | 14.168 [12.923, 15.441] | 9.983 [9.112, 11.033] | -29.5% | -4.206 | -4.089 |
| batch | 59 | 12.547 [10.319, 12.931] | 8.204 [7.244, 8.818] | -34.6% | -4.100 | -3.837 |
| off | 0 | 4.083 [3.963, 4.347] | 4.192 [3.871, 4.354] | +2.7% | +0.102 | -0.034 |
| off | 9 | 9.939 [9.046, 10.167] | 9.879 [9.053, 10.879] | -0.6% | -0.244 | +0.543 |

Timing executable SHA-256 values

- base `2a112b3c742fba4281f10a4f30434f24f48b9327d3e2bae4fa732ba3ff511270`
- off `37f3a8fcd8a57b559867065bd401eecd03fe390acbcd489b8b7bd1d9c406ea4c`
- batch `81f6b23ea7269d6af6ffde8dfa1441e447f1e6c7184df0ecda5e832269db0344`

### Interpretation and adverse controls

Runs of 9 and 59 met the fixture target in both series. They remove 48 of 54 and 58 of 59 binding locks per 60 commands respectively. Singletons save no locks, so their timing also reflects changes in dispatch. Short and empty runs are poor predictors of the net cost. The earlier series had much wider spread and higher host load. The final fixture added verification-only controls. Per-arm Mach-O `__TEXT,__text` dumps matched across those two builds, and base and off had identical instruction dumps within both builds.

The zero-binding result remains **inconclusive**. The earlier active median rose 26.5% with opposite block directions. The final active median fell 0.8% but both block means were slower. Feature off came out 3.8% slower in the final series. Both blocks were slower and the ranges did not overlap, although the median gap was smaller than the full A range. Repeating the zero-binding protocol with two labels for the exact same executable gave −2.2% on base and −0.3% on off. Those checks cannot exclude an opt-in regression. Keep the controls in any native comparison.

Two exploratory series preceded these tables. With absolute build paths the zero-binding medians rose 6.6% active and 10.3% off, the latter beyond baseline spread. Relative paths then gave +0.9% and +2.1%, but another build may have overlapped that series. The corresponding 9/59 active changes were −27.3%/−29.8% and −28.6%/−31.1%. All attempts were retained privately. These CPU diagnostics give no Windows millisecond or FPS estimate.

## Windows gate

The native test has **not run**. Use an isolated Windows process with a working enhanced-barrier D3D12 host and successful Options1 query. The root-size hook persists for the process. From this branch, run each command separately in a disposable PowerShell session.

```powershell
$env:JAXE_NOTED_LISTS = '1'
$env:JAXE_CPU_PROFILE = '1'
$test = 'list::noted::tests::mixed_root_binds_replay_captured_layouts_and_sizes'
cargo test --locked -p jaxe-gpu --lib -- $test --exact --ignored --nocapture --test-threads=1
cargo test --locked -p jaxe-gpu --lib --features batch-root-replay -- $test --exact --ignored --nocapture --test-threads=1
cargo test --locked -p jaxe-gpu --lib --features batch-root-replay,diagnostics -- $test --exact --ignored --nocapture --test-threads=1
```

Expect one executed test per command. Check 101 logical records in all arms, 100 / 4 / 100 state acquisitions and 0 / 96 / 0 avoided locks. This exercises the actual method table, layouts, close and submission drain. The drain can claim the work itself. Actual worker scheduling, queue execution, list cuts and rendering need an independent check.

1. For a diagnostic run build with `cargo build --locked --release -p jaxe --features bench` and add `,jaxe-gpu/batch-root-replay` to the feature list for the trial. Keep the Cargo feature `diagnostics` off. Confirm recorded lists are active and look for `state locks avoided per frame by root replay` with CPU profiling on. Compare city (600–1,200 m) with quiet (3,000–3,600 m), including recording lock time, drain, waits and GPU overlap. The profiler counts physical state acquisitions separately from logical calls and samples the counters at different times. Avoid adding individual log rows. Stop if savings are sparse or hidden.
2. Follow the [performance protocol](../../.agents/skills/jaxe-performance/references/protocol.md) on the pinned base, opt-in and default control. Use separate warm caches, identical native Series X 1080p settings and RT, frame generation off, uncapped, VSync off. Remove diagnostic switches. Run two ABBA blocks per speed (20 and 50 m/s) and pair (base vs opt-in and base vs default). Run `compare.py` on complete laps for each comparison. Separately align the 600 m city and quiet segments and report sample counts and p99. They span only 30 or 12 seconds apiece. Extend observation if samples are insufficient. Check a lower worker count. Require a city p99 gain above 1% and baseline noise in both blocks. Inspect FPS, lows, p95/p99/p99.9, ≥50/100/500 ms events, input, memory, drops and device health separately for each workload. Hold for any reproducible regression.
3. Review separate matched A/A/B images and motion for missing geometry, lighting, reflections, textures, HUD and pacing. A device reset, hang or unexplained visual difference stops the trial. Rebuild without the feature and confirm the original lock counts and behavior. No cache migration is required.
