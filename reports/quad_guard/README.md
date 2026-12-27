# Exact quad preload under commit pressure

**Experimental, off by default.** This carries the exact variant selection from the [Windows team's #43 snapshot](https://github.com/sak0a/BUNT/blob/2306f6b48454c33296d41ede29f09c804b50ce7e/reports/windows/preload.md) onto `703aff4925589195a9a1145e29b9709be2002028` and changes optional work in `pipeline/make.rs`. The snapshot itself contains a report. Main at that revision has no exact quad preload. This setting is independent of `JAXE_MESH_COUNTS`. Leave mesh counts unset for this experiment.

## Why this test

The original experiment selected hot masked pipeline variants using an existing low-commit flag. With drawn retention off and a fresh process, that flag can remain clear until 64 successful retentions. Earlier jobs can all be admitted. Once queued, an unrequested job can even try to build with low headroom and no disk blob. If creation returns `None` the usual path can cache that result permanently for this pipeline before first demand. These are control-flow reproductions. #43 observed no out-of-memory failure.

The draft checks the resolved graphics key, live stages, skip list and hot variant history. For a match it takes a fresh Windows commit sample in three places.

1. Defer before admission on a missing sample, less than 4 GiB available or a sticky low flag. Preserve the key for another resolved entry in case a transient sample recovers.
2. Repeat before speculative host creation. If a draw has arrived, service demand using the normal path.
3. Recheck a successful unrequested build before retention. Release it if pressure appeared during compilation, unless a racing draw needs it.

At a failed speculative attempt the existing queue lock arbitrates release and demand. With no request the worker clears the queue state, marks the optional work finished and notifies waiters. It leaves `made` unset. A demand observed at the recheck gets its ordinary attempt. A failed demand stays terminal. Explicit renderer omissions, translation caches, device loss and existing NVIDIA behavior have their own rules. A new demand attempt cannot guarantee recovery from those failures.

## Reproduce offline

Use a trusted checkout including the base commit, Python 3.10+, Git and Rust with edition 2024. The helper accepts the local `preload.md` from the linked revision. The two parent directories can be independent checkouts. It restores the stripped context spaces and verifies SHA-256 `989ed079f41bfdfe728f478887cfd09e56eb61dc743a929068e30163057b737c` before applying just the Rust file in a temporary directory. The old `make.rs` must hash to `2e054e62ad34ded2ed06280ead387604c7864d2c8e18fa67380724c6b56bdc7c`.

```sh
out=$(mktemp -d)
python3 -B reports/quad_guard/original.py /path/to/reports/windows/preload.md "$out/before.rs"
python3 -B reports/quad_guard/check.py --before "$out/before.rs"
```

Running `check.py` alone checks the candidate. It compiles extracted Rust from the selection, shared key, graphics queue, `Pending::make_with_headroom` and blob paths and runs each case in a fresh process. Synthetic history, resolved inputs, memory samples, host creation and demand timing replace disk discovery, operating system calls and graphics. The harness exercises controlled interleavings. It does not launch a full startup, execute driver calls, test real worker throughput or prove all memory orderings.

Both versions passed their respective 29 expected outcomes with Rust 1.98.1 on Linux. Independent reviewers also injected faults into admission, release, demand handling and wakeups in scratch. The assertions caught the injected failures. Selected observations follow.

| Controlled condition | #43 experiment | Draft |
|---|---|---|
| 64 matching keys queued as one batch, 1 GiB available, drawn retention off | 64 builds and retentions before the flag tripped | 0 builds |
| Missing telemetry, one candidate | 1 build | 0 builds |
| Exactly 4 GiB available | 1 build | 1 build |
| Pressure after admission, no blob | Worker can enter host | Deferred until demand |
| Pressure during creation | Kept | Released if unasked |
| Failed optional creation, demand during failure | 1 attempt, no retained success | 2 attempts including demand, 1 retained success |
| Failed real demand | Terminal | Terminal |
| Empty hot prefix, disabled residency, offline preparation, off | No exact variants | No exact variants |

Rust type checking covered GPU tests with and without diagnostics in a disposable copy using `cargo check --offline --locked --target x86_64-pc-windows-msvc -p jaxe-gpu --tests --features bench,diagnostics,blake3/pure` and `bench,blake3/pure`. The full cross build stopped at missing `d3d12.h`. Only in that copy, omit `crates/jaxe-gpu/build.rs` for the Rust-only checks. No executable or Windows test result is implied.

## Hardware gate

* On the native toolchain run `cargo test --locked -p jaxe-gpu --lib --features bench quad_`. Confirm both exact tests and the parser test actually ran. Build the release benchmark with no changes to mesh counts, RT, resolution, driver or pipeline settings. Record source and binary digests. Omit `JAXE_BENCH_ON_DEMAND`, which shortcuts `listed`. Confirm previous hot and mask history, resident preload, and an adequate nonzero prefix.
* First exercise the real startup with an ample budget and known matching history. Compare unset to `JAXE_QUAD_PREWARM=exact` in the same binary. Use isolated identical starting caches each time. Check `quad_mask_variants` and first-use readiness at the actual keys near 280 m. Include a history-free control. Zero queued in both arms cannot substantiate preloading.
* Use a controlled test fixture for low or unknown samples at each stage. Never intentionally exhaust the operator's machine. Monitor system commit, resident/private bytes, budget, startup, first request, waits, releases, retries, skips and device health during repeated runs and a soak. Simultaneous workers can observe the same headroom. There is no reservation, so instantaneous pressure can still win the race. Sampling and deferred first-use builds can add work or hitches.
* Reject an unnecessary speculative creation after a low sample, lost wakeup, persistent refusal after an isolated optional failure, added skip, missing geometry, LOD fade change, device error or stability regression. Separately test cold prepare, warm restart, obsolete caches, shader fallback and visual motion. Require fresh matched full drives, city, quiet and fast traversal under the [performance protocol](../../.agents/skills/jaxe-performance/references/protocol.md) before any timing claim or merge. Earlier observations on the original variant cannot validate this revision. The primary goal is a correct fallback under pressure. No estimated FPS gain.
* For recovery omit `JAXE_QUAD_PREWARM` and restart with the original snapshot, or revert this isolated commit. Verify zero optional masked preloads and ordinary first-use creation. The existing `1` mode expands target sets and is a separate control.
