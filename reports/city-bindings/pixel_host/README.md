# Paired pixel metadata host prototype

Refs #66. Tested with BUNT `64b4941d913584ec617fcde1d2009a884c8c5450`. This is a separate Rust crate. There is no live switch, runtime change or shader cache modification. [Plan](PLAN.md) and [test output](results.txt).

## Reproduce

From the checkout on Linux, supply the matching pixel emitter's output. Use Rust 2024 with the x86_64-pc-windows-msvc standard library installed, windows 0.62.2 and dependencies cached for Cargo, DXC, spirv-val, g++, Vulkan headers and loader, the validation layer and a CPU Vulkan implementation such as lavapipe. Select the CPU ICD only. Use a fresh writable temporary directory and a checkout with the original #66 host and shader sources. Source hashes are checked after newline normalization.

```sh
python3 -uB reports/city-bindings/pixel_host/check.py "$PWD" "$scratch/paired/w32-plain-0.abi"
```

Omit the last argument for the literal ABI test only. With the argument, the harness checks the emitted sidecar, companion DXIL against SHA256SUMS and the admission list and digest in pixel_emit/results.csv, dxc resource declarations and typed load, then feeds those sidecar bytes to the Rust publication gate. This is a fixture consistency check. It cannot authenticate arbitrary shaders or prove a PSO was built from the correct bytes.

## Tested path

* The script extracts the `note_buffer` stride store, `Shifts`, `write_shift`, `raw_window` and constants from #66. A minimal fixture supplies the AMD branch, synthetic stride inputs, private mappings and the CBV view tag. The complete BUNT descriptor engine and concurrent publisher are outside this test.
* The fixture exercises initial and repeated writes, slot reuse, raw shifts, the 0x80 structure marker, CBVs and high-bit strides. After all writers finish, `Writer::frozen_mirrors` interleaves CPU shadows. Only the test oracle reads the private RAM mappings. The first generation uses full mirrors. The second explicitly reserves 4096 never-written trailing slots. Both compare all 2,097,152 pairs. The general writer also preserves a full-width 0xffffffff shift.
* The script feeds those exact split and paired buffers into #66's independent Vulkan compute harness, replacing its synthetic initializer. Mode 0 reads split buffers, 2 reads raw pairs, 4 reads the typed descriptor and 5 reverses its channels. Each positive mode matched 4,194,432 lanes across both generations. The negative control failed on 3,928,320 lanes. Indices include the last slot, the first out-of-range slot, 2^29, 2^30 and UINT_MAX. A separate CPU check covers biased byte-offset overflow against widened arithmetic.
* Cargo type-checked the native D3D12 calls for MSVC. Linux exercised the shared publication state machine and software Vulkan consumer. Actual pixel DXIL, D3D12 and queue behavior have not run on hardware.

## Native integration boundary

The descriptor is a one-element root **table** at t1 space8, containing one R32G32_UINT buffer SRV with 2^21 elements. Lookup uses the unsigned slot clamped before addressing. X is the t255 stride, Y the t253 shift. Keep both legacy tables available. Typed access cannot be supplied by binding a raw GPU virtual address as a root SRV.

1. Acquire the sole adapter once. Prepare a private direct list with a separately verified root signature, already-bound heap, isolated PSO identity and an unused reserved descriptor. The caller must implement the unsafe `NativeLease` contract, including exclusive ownership of all referenced resources, the command allocator, heap, descriptor and immutable CPU metadata through completion. Keep the original route independently usable. A sidecar alone is insufficient. Verify exact shader bytes, root signature, cached PSO identity and reservation. Reject unknown or untrusted inputs.
2. Current BUNT writers can update stride and shift at separate times. The optional stride shadow may stop at `slots_end`. Relaxed atomics cannot seal that generation. Never implement this by scanning a live HostHeap. Require producer exclusion and a proven immutable owner. A short mirror requires proof of a permanently zero tail, and the byte-sized shift shadow requires proof all writes are in its supported domain. If proof is unavailable, keep the original PSO. BUNT does not yet provide this owner.
3. The adapter checks capacity, identity, format support and typed upload creation before binding. D3D12 CreateShaderResourceView returns void. Require a scoped, trustworthy debug-layer diagnostic check through the validation callback. Submit only the certified direct draws. Unsupported async or indirect use, bad manifests, unverified variants, incomplete generations, stale epochs, ordinary creation failure on a healthy device and insufficient budget choose `Original` before recording. Use the independent original route in that case.
4. After binding there is no fallback replay. A single private fence created at zero is signaled once on the direct queue. Poll until the completed value is exactly one before retiring. A failed submission or a detected device loss before, during or after preparation returns `Stop`. The stop survives retries, including when no fence was ever created. Unexpected completion values, including removal, block reuse permanently. Dropping early also keeps the one generation pinned. The prototype favors bounded retention over unsafe reuse. Treat unknown completion as an experiment failure and stop the trial.

## Cost and decision

High confidence in fixture parity, unverified runtime eligibility and low confidence in a net speedup. Two 8 MiB legacy buffers remain. The adapter reserves another 16 MiB upload buffer plus 16 MiB transient CPU storage. These are payload sizes, excluding allocator overhead and any extra resources needed to own a sealed generation. Rebuilding once per frame at 60 Hz alone writes 960 MiB/s of upload data. This adapter demonstrates one immutable batch with no overlap. Repeating that upload per draw would defeat the objective.

Hold live adoption. First count how many compatible direct draws share an immutable generation and how many bytes would actually be rebuilt. Then test a private debug-layer list on Windows with captures, fence faults, slot reuse, stale shader cache, allocation pressure and exact image comparisons. Only after parity, measure two balanced ABBA blocks per workload in the busy city, quiet control and fast streaming run. Retain every attempt. Compare total frame times, tails, hitches, input, memory pressure, stability, draw coverage and upload/CPU costs. Reject any visual drift, validation error, dropped work, device loss, regression or gain inside timing noise. Roll back by discarding the private variant and retaining the existing PSO.
