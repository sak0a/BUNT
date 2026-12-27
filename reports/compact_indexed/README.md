# Compact recording for direct indexed draws

**Hold for a real list test.** This branch applies [upstream #741](https://github.com/JaxeMaster/Jaxe/pull/741) by SovietBearz0r to BUNT `703aff4925589195a9a1145e29b9709be2002028`. The five-file production and switch documentation diff has the same stable patch ID (`f2af4dc70a659e9cf5daaf2e4ba6a86983fe886e`) as [c11aec23](https://github.com/JaxeMaster/Jaxe/commit/c11aec238f40c52679c551a8aaee0dfa15785944). The later default change in [#742](https://github.com/JaxeMaster/Jaxe/pull/742) and the separate [#756](https://github.com/JaxeMaster/Jaxe/pull/756) and [#757](https://github.com/JaxeMaster/Jaxe/pull/757) changes are outside this experiment.

## Decision

* **High confidence in the packet size.** Set `JAXE_COMPACT_INDEXED=1` before launch to pack five 32-bit fields into three 64-bit words. Each eligible recorded slot 13 call goes from seven words to five including headers, saving 16 bytes (28.6%). The logical 512-word handoff stays in place. Buffers can retain their original capacity. There is no demonstrated working-set or VRAM reduction.
* **Moderate confidence in isolated CPU behavior.** With every command indexed, two short cloud runs saved 0.645 and 0.684 ns per command overall. A slightly slower recorder was offset by a faster synchronous drain. All long-run intervals included zero. See [measurements and controls](cpu/RESULTS.md). Independent review reproduced the paired estimates, checked order effects and flagged the sparse case as unresolved.
* **Low confidence in a frame-time benefit.** Only recorded direct indexed calls qualify. Immediate calls, indirect commands and mesh dispatches bypass this format. [BUNT #43](https://github.com/sak0a/BUNT/blob/2306f6b48454c33296d41ede29f09c804b50ce7e/reports/windows/pr-coverage.csv#L23) reports 17,635 nonempty direct indexed draws over 224 selected frames. At one eligible packet each that subset would save about 1,260 bytes per selected frame. Even a hypothetical 10 ns saving per such call gives 0.00079 ms of CPU work. Actual city packet counts and critical-path exposure are unknown. There is no basis for assigning any of the measured city GPU time to this change.
* **Integration risk.** The extra accounting can affect all recorded calls even with packing off. Signed offsets, method table recognition, pair extensions, chunk resets, lifetimes and overlap need checking. Maintain three controls on the same host and compiler settings, the original revision, this revision with the flag absent and this revision with it enabled.

## Reproduce

From the repository root on x86-64 Linux, with the original commit available, run the [stream tests](streams/README.md) and [CPU experiment](cpu/README.md) separately.

```sh
python3 -B reports/compact_indexed/streams/run.py "$PWD" --mutations
```

The stream tests passed 493,860 logical calls, including 304,560 indexed calls, across 15 fresh processes and both layouts. All five deliberate faults were detected. Both portable tests extract production Rust and substitute host endpoints. A Linux cross-check of the GPU Rust tests with the native GPU build script excluded in scratch passed. The full cross-build stopped at missing `d3d12.h` in the D3D12 allocator. No live list, driver, worker contention or gameplay was tested.

On an isolated supported D3D12 host later, run the ordinary GPU tests first. Then run the existing ignored live-list test with each setting in a fresh process. Require exactly one executed and passing test on each invocation.

```powershell
cargo test --locked -p jaxe-gpu --lib
if ($LASTEXITCODE) { throw 'GPU tests failed' }
$env:JAXE_NOTED_LISTS = '1'
foreach ($setting in '0','1') {
    $env:JAXE_COMPACT_INDEXED = $setting
    cargo test --locked -p jaxe-gpu --lib -- --ignored --exact list::noted::tests::indexed_method_reaches_recording_hook_and_drains_real_list
    if ($LASTEXITCODE) { throw 'Recorded list test failed' }
}
```

Use a disposable shell. On a separate diagnostic build, count eligible decoded packets and bytes after draining a complete matched city and quiet window. Compare counts, order, signed offsets, original handoff positions and paired dispatches. Require 56 vs 40 bytes per indexed draw and no direct-path change. Check recording, replay and submitter waits separately. Stop if exposure is negligible, the producer slows materially, or any verification fails. Only then consider uninstrumented matched runs with a repeated baseline. Reverting to the original build removes the accounting too. Unsetting the flag and restarting disables packing.
