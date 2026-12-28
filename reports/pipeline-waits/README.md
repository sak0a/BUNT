# Attribute warm pipeline waits

Refs #64. Diagnostic patch for a **disposable** build only. Main `703aff49` and #64 `0e05f587` have identical versions of the five patched files. No default, cache format, pipeline policy or draw changes are installed by a checkout.

## Why investigate

The six long intervals in the previous comparison coincided with pipeline waits. This establishes a correlation. Individual causes remain unknown.

* In `frame_trace.rs`, `Trace::counters()` samples `pipeline::host_counts()[0]`. This counts uncached makes in `blobs::MADE`. An accepted creation using a cached blob increments `LOADED` at index 1. A warm frame can show zero `compiled` and zero shader misses while still entering the driver. Counter deltas can also belong to a different interval or worker.
* `pipeline/make.rs` can release or defer speculative work. A requested pipeline can be made by the title thread or the title can wait on another maker. Existing full-wait detail starts at 250 ms. The frame meter takes the largest completed wait since the last sample, including waits begun earlier. The log's `compilation` label alone cannot establish that a new compilation occurred.
* Automatic frame logging has a cooldown. A single spike line cannot supply the hitch denominator.

## Check in the cloud

From a clean source root with the GPU crate present, run `python3 -B reports/pipeline-waits/verify.py check .` with git and Rust 1.98.1 on PATH. The tool applies the patch to an external copy, checks the hooks and exercises the resulting demand recorder and writer branch. The portable tests replace the host, ranking sink and logging macro. They cover overlap, a cached rejection followed by retry, separate threads, early release, unknown evidence, the threshold, peak selection and reset. They do not execute D3D12.

With an offline Cargo cache and the Windows MSVC Rust target, run `bash reports/pipeline-waits/cross.sh . ../fresh-wait-check` for the bench and bench plus diagnostics Rust type checks. Only the disposable copy bypasses the native build steps. This cannot establish D3D12 behavior or a working Windows binary.

Offline evidence on the pinned sources includes eight passing portable tests on each revision, byte-identical installations after LF and CRLF normalization, and refusals for a modified source and an already installed probe. The patched main GPU test target passed both Windows MSVC Rust type checks with the native build steps skipped and existing warnings. No hardware wait cause or speedup has been established.

## Smallest Windows follow-up

Create a fresh disposable tree from the known main revision. Run these commands from the kit checkout in PowerShell. Use a new sibling path and stop on any failure.

```powershell
git worktree add --detach ../wait-probe 703aff4925589195a9a1145e29b9709be2002028
if ($LASTEXITCODE) { throw 'worktree failed' }
python -B reports/pipeline-waits/verify.py install ../wait-probe
if ($LASTEXITCODE) { throw 'probe failed' }
Set-Location ../wait-probe
cargo test --locked -p jaxe-gpu --lib wait_detail
if ($LASTEXITCODE) { throw 'test failed' }
cargo build --locked --release -p jaxe --features bench
if ($LASTEXITCODE) { throw 'build failed' }
```

Keep INFO logging enabled. Disable frame inspection and `JAXE_INSPECT_WIRE`, which can create another pipeline outside the instrumented blob path. Use one isolated **unscored** warm lap with the existing background setup, a copied cache seed and `JAXE_FRAME_TRACE=1` in the child process. Reuse the same route, effective settings, warm controls and ready gate. Keep private captures local. Confirm all frame rows are present, `skipped=0`, the device is healthy, and a quiet control has no unexpected waits. Inspect all intervals ≥50 ms and a sample below threshold. No reproduced wait leaves the hypothesis unresolved. Use a separate cold fixture only to exercise the uncached path. Restore the original executable, environment and cache before timing.

## Interpret the record

The existing writer emits `pipeline wait detail` for a sampled maximum ≥8,000 μs. Pair each row with its `frame trace` by frame, mark, interval and identical `wait_us` / `pipeline_max_us`. Reject missing or ambiguous pairs. The probe adds no pipeline keys or shader identifiers.

* `full`, `frame`, `lasting` and `budget` identify the wait function. `_self` means this thread claimed and made the pipeline. `_wait` means it took the waiting branch, possibly racing with completion. The maker can be another title thread. `result` samples publication at recording time. A timeout racing with publication need not still read pending.
* `kind` distinguishes compute, quad variant, mesh and other graphics. `warmed`, `resident_mark` and `lazy` are current flags. A warm marker can reflect a speculative skip, deferral or release. A resident marker alone does not prove a live PSO.
* `observed=false` means phase data are unavailable. Examples include an unfinished or unattributed build, multiple PSOs and a racing request. Never fill these with zero. Otherwise `cached` and `fresh` indicate attempted calls. Both indicate a retry. The microseconds are clipped to overlap with this one wait. A call may have ended before demand.
* `lookup_us` includes the pending writer map, disk and validation. `gate_us` includes the permit check. `cached_us` and `fresh_us` cover guarded D3D12 calls. Their wall times include preemption. Even with a blob the driver can perform internal compilation. The remainder can include scheduling, translation, root signatures, publication and wakeup. A wait can straddle presents. Never sum waits, subtract them from frame time or assume all overlap is avoidable.

Count positive cached overlap on a ready pipeline only when `result=ready`, `observed=true`, `cached=true`, `fresh=false` and `cached_us>0`. Shared shadow pipeline locks and later blob retrieval are outside these phases. Preserve unexplained time.

If repeated **ready cached** calls dominate, first inspect why prior-use retention and the commit guard missed those pipelines, then test bounded preloading. If the **gate** dominates, check memory pressure and concurrent work before any scheduling change. If **fresh** calls dominate, separate retries from misses and check the cache seed. If **lookup** dominates, profile storage and validation. For unexplained waits collect a separate scheduling trace. Avoid shortening waits by dropping work.

The diagnostic adds timing, a bounded per-build history retained on requested pipelines, and a mutex for the maximum and its details. It can perturb scheduling. It does not time work before wait entry, such as synchronous fallback inside `start`. Do not score this build. Any optimization requires an uninstrumented matched comparison, hitch and tail analysis, memory checks, zero new dropped work and separate visual verification.

## Independent checks

Eight portable checks passed against both pinned revisions. A separate reviewer compared 30,030 phase intersections with an integer timing oracle and checked unwind recovery. Both MSVC-target Rust checks passed on Linux with native compilation skipped. Windows execution and the causes of the six historical hitches remain unverified.
