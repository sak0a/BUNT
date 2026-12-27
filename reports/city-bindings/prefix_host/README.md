# Short paired table for 10-bit pixel slots

Optional offline experiment on BUNT #66 at `64b4941d913584ec617fcde1d2009a884c8c5450`. [Plan](PLAN.md) and [output](results.txt). The runner copies the [V1 host](../pixel_host/README.md) into scratch and applies [this patch](prefix.patch). The normal engine and the full V1 contract are unchanged.

## Reproduce

Use the combined prerequisites of [prefix_emit](../prefix_emit/README.md) and [pixel_host](../pixel_host/README.md). Linux, Python 3.10+, Git, DXC, DXV, cc and Rust with the MSVC target and cached dependencies are required. The host check here needs no Vulkan device.

```sh
out="$(mktemp -d)/prefix"
python3 -B reports/city-bindings/prefix_emit/run.py "$PWD" "$out"
python3 -uB reports/city-bindings/prefix_host/check.py "$PWD" "$out"
```

## Admission and scope

The script checks the exact V2 manifest, profile, file, SHA256SUMS, both reviewed admission lists and the actual typed address in DXC disassembly. The only typed load must use the result of an AND with 1023. Each scratch binary embeds that specific approved DXIL and checks the submitted shader bytes and ABI before publishing. Matching shader bytes alone cannot select this capacity because admitted V1 and V2 code can be identical.

The original t255 and t253 backing tables retain 2,097,152 entries. After all writers stop, only slots 0 through 1023 of the two CPU shadows are interleaved. There is no new shader clamp. For example, masked input 1024 selects slot 0. The two u32 fields preserve the complete stride and shift. The CPU staging buffer and D3D12 upload width both request 8,192 bytes. The typed R32G32_UINT SRV has 1,024 elements. The separate full-table oracle in the test continues to exercise BUNT's original writers over the larger domain.

The V1 exclusive lease still owns **the entire heap generation**. The prefix changes neither the descriptor range reachable by other shaders nor the lifetime of the original tables. Every draw on the private list must use the same verified PSO. The caller must prove PSO identity, immutable owner, all writer exclusions and descriptor reservation and provide scoped creation diagnostics. These are unsafe native preconditions. No live BUNT owner has been implemented. Decline unsupported work before binding. Device loss, uncertain submission or invalid fence completion permanently stop this adapter. Never replay.

## Results and limits

* The suite admitted 4 of 16 generic and 8 of 16 AMD portable-heap fixtures. All 16 RDNA2-protected fixtures retained their original path. These are synthetic cases with duplicate shader bytes across guest widths. They give no live draw coverage.
* Each of the 12 admitted filenames exercised two sealed generations, checked 1,024 CPU pairs per generation and produced exactly 8,192 bytes each time. Negative checks included 21-bit controls, stale or renamed DXIL, wrong profile, V1 sidecar, missing prefix entry, bad epochs, unavailable ownership, device loss and fence reuse.
* One representative build per admitted profile passed the MSVC type check. This host test does not execute native D3D12 draws. Hardware timing, residency, pixel output and shared-heap compatibility remain unverified.

The payload falls from 16 MiB to 8 KiB, a factor of 2,048 against the V1 prototype. Actual committed memory may be far larger than the requested width. The adapter calls GetResourceAllocationInfo and checks its reported size plus staging against the supplied budget. For example, a 64 KiB allocation would need at least 72 KiB including staging. This guard excludes allocator overhead and all other lifetime costs. Measure actual residency and batching before considering integration. Keep the V1 visual, stability and matched hardware gates. Roll back by discarding the private variant.
