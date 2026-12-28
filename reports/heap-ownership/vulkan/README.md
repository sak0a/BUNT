# Can a private generation survive a pending draw?

**Yes in this software Vulkan test.** The original two-lookup shader and the exact #67 prefix shader produced identical color, depth and stencil for all 1,152 draw pairs. Each positive pair published a newer version while the old submission was pending. Each early attempt to write the occupied bank and each repeat of the new version was refused. Across both runs of the suite the result was reproducible. Counts below describe one run.

- 18,874,368 pixel positions at 128 × 128. No observed mismatch or validation diagnostic.
- Two generic and four AMD-profile synthetic Wave64 fixtures, pinned by SHA-256. They cover the admitted plain and quad-mask, indexed and offset-only forms. Both admissions and the exact 1,024-entry manifest are required. Guest-width duplicates are excluded. The RDNA2 profile had no V2 admissions.
- Six slots (0, 1, 2, 5, 7 and 1023), all 16 masks, two bank orders per case. The shader receives high source bits set and must use the proved 10-bit index. The test covers multiplication wrap, AMD null and CBV sentinel skips, generation-specific data and a CPU oracle for the fetched word and visibility.
- 56 deliberate mixed-table draws and 56 deliberate mixed-payload draws were all detected. Only idle banks are mixed and commands are recorded afresh. These checks simulate the observable stale-data result without issuing an illegal in-flight descriptor update.

## Protocol

The [patch](generations.patch) builds on the [#67 raster harness](../../city-bindings/drivers/README.md) at `412e3007ae58d1cb4707d2417d8fff97eaa9ba70`. Each bank owns a descriptor set, 1,024 payload descriptors, independent coherent memory for all inputs, the two legacy tables within the exercised domain, a typed R32G32_UINT view covering exactly 8,192 bytes and its own completion fence. Both sets use one CPU-managed descriptor pool held until final retirement.

1. Draw the original split-buffer control and wait for its fence.
2. Submit the paired shader with the same bank, blocked on a fresh timeline value. Check the real fence with zero timeout. Try to retire the bank and republish into it. Both must fail.
3. Before releasing the first draw, rewrite the other bank including its descriptors, table and payload. Check that the old fence is still pending. Signal the timeline from the CPU, then retire only through the submitted bank's fence. Compare target bytes and CPU expectations. Reverse the banks for the second pass.
4. With both banks idle, deliberately point the typed view at the other generation, then separately use the other generation's payload descriptors. On each eligible full-mask control the fetched word must differ. Restore the bank.

The synchronization validation layer caught a write-after-write hazard on the harness's shared readback buffer during development. A transfer-write to transfer-write barrier now orders repeat copies. An initial smoke test also used leftover wide-mask shaders. That failed the high-bit oracle. The runner requires the reviewed prefix digests, pinned controls, matching manifest and descriptor mapping before it runs a draw. It rejects unexpected output, assertion failures and timeouts.

## Reproduce

On Linux, use the [V2 output directory](../../city-bindings/prefix_emit/README.md) and the `pixel-tools` directory from [the #67 driver replay](../../city-bindings/drivers/README.md). Provide a CPU llvmpipe ICD, Khronos validation with synchronization validation available, Git, Python 3.10+, DXC and DXV, spirv-tools, a C++17 compiler and the Vulkan headers and loader. Use the same pinned dxil-spirv converter as #67. The scratch directory must be new and outside the checkout.

```sh
kit="$PWD/reports/heap-ownership/vulkan"
python3 -B "$kit/run.py" "$PWD" "$prefix" "$driver_replay/pixel-tools" "$LVP_ICD" "$(mktemp -d)/run" > actual.txt
diff -u "$kit/results.txt" actual.txt
```

The recorded llvmpipe/LLVM version may differ across distributions. The runner requires CPU Vulkan and checks exact counts locally.

## Scope

This exercises one queue, one host producer, two private banks and one pending submission at a time. The second bank is written while the first is pending. It does not submit overlapping GPU draws. No live BUNT heap, D3D12 lease, lost-device recovery, indirect work, multi-queue access or multiwriter capture is certified by this test. The 8 KiB figure is the typed view per bank. Each bank also needs its own descriptors and retained resources. No allocation, throughput, latency, frame-time or gameplay parity claim follows. Keep live use on hold pending immutable producer ownership, PSO verification, native lifetime checks and matched hardware tests.
