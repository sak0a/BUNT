# Remove the sentinel branch only for proven valid views

[Plan](PLAN.md) · [Test-only transform](valid.rs) · [Private draw replay](draw.inc) · [Retained slot mask](retained/results.csv) · [Host slot mask](host/results.csv)

The [#69 experiment](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/reports/pixel-root/README.md) reserves one byte offset as a skip sentinel and clamps the payload address. The host can rule out both cases for a smaller subset. Both new programs remove the guard, select, and upper bound in a disposable compiler fixture. The discard stays at the same position. Only two hash-pinned synthetic AMD-profile indexed 10-bit guest Wave64 programs change per experiment. No production bytecode or runtime patch is provided.

## Results

| Static operations | #69 | Retain shader slot mask | Mask slot on host |
|---|---:|---:|---:|
| DXIL masked | 33 | 28 | 27 |
| DXIL plain | 23 | 18 | 17 |
| GFX1201 SSBO masked | 38 | 32 | 31 |
| GFX1201 SSBO plain | 23 | 18 | 16 |
| GFX1201 texel masked | 42 | 35 | 33 |
| GFX1201 texel plain | 28 | 20 | 19 |

On the Mesa RADV offline compiler with automatic wave selection, the retained mask saved 5–8 instructions over #69 across twelve pairs, and host masking saved 6–9. The original controls, fixed partner mesh ISA, VGPRs, SGPRs, scratch and LDS agreed across corresponding runs. Each results file uses the original BUNT shader as control and this variant as direct. The checker joins the original digests and metrics back to #69. An initial draft left an unused DXIL declaration. DXV detected this and the final transform runs the module cleanup again. A separate probe moving discard after the load stayed at 31 on the masked GFX1201 SSBO fixture. Leave discard alone.

All 46 off-target outputs per variant stayed byte-identical including the matching Wave32 control. The transformed containers passed DXV, the private root check, SPIR-V validation and the paired llvmpipe SSBO replay. Each variant matched the original at 9,437,184 pixel positions across 576 pairs, including depth and stencil. The two variants share the same inputs. Each covered all 16 masks, six slots including 0 and 1023, deliberately set high slot bits and three indices including the last valid one in a 256-byte view. Each rejected 24 invalid indices on normal slots and used only the original for 192 null or CBV draws. All 36 deliberately wrong offsets and 36 wrong slots per variant returned the predicted wrong values. Negative controls always use valid descriptors and offsets.

## When to refuse

- Use the #69 packer on an exclusive final packet with known stride, shift, view size, backing and immutable generation. Refuse sentinel, null, CBV, invalid or unknown views. The accepted word is aligned and completely inside a view no larger than 2,048 bytes. Its byte offset cannot exceed 2,044. The shader no longer checks it.
- Both private variants consume that offset in b0[0]. The retained ABI leaves b0[1] untouched. The host ABI additionally requires exclusive use of b0[1] and writes just its low ten bits into this word. They have separate sidecars. Never feed an unmasked packet to the host ABI. The two shaders share the old root signature, so signature validation cannot enforce this contract.
- Couple the selected PSO, private ABI, final draw packet and descriptor generation atomically before issue. On refusal rebind the complete original path. Never reissue a submitted draw. Keep the payload resource alive and immutable across all consumers and retire it only after completion. No GPU readback or assumption about CPU ownership is justified by a shader match.

Prefer evaluating the retained mask first. Moving it to the host saves one further GFX1201 instruction in the masked SSBO case but exposes unbounded descriptor indices on a packet mismatch. Confidence is high in this offline result and unknown in native coverage and performance. A real trial needs actual eligible submitted draws, D3D12 validation, cache and PSO isolation, real image and motion parity, CPU packet and binding costs, stable tails and device health. No timing follows from the static counts.

## Reproduce

Use the Linux toolchain, DXC/DXV, Mesa and built pixel_tools from [the #67 checks](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/reports/city-bindings/drivers/README.md) plus a complete #69 checkout. Set kit to this directory. From the checkout root run the saved screen or the full regeneration.

```sh
python3 -B "$kit/check.py" "$PWD"
python3 -B "$kit/run.py" "$PWD" "$pixel_tools" "$LVP_ICD" "$RADV_ICD" "$(mktemp -d)/run"
```

The latter checks #69 first, instruments its scratch test emission, then compares each variant against the original. Changed toolchains may change digests. Both tests are Linux-only. Remove the disposable output to roll back.

## Independent checks

The [path and descriptor replay](review/alias.md) checked both a correct packet and a valid but incorrect descriptor. With some pixels live, the GFX1201 masked SSBO path for a valid payload went from 33 instructions on #69 to 28 with the retained mask and 27 with host masking. When the entire wave discarded, all three paths took 20 instructions. Removing the host mask from a packet intended for the host variant selected the wrong bank on every visible draw in this control. This is a reason to test 32 first.

[The boundary replay](slots.py) exercises every one of the 1,024 slots and the last two words of the maximum 2,048-byte view. It runs with the CPU software Vulkan driver and no GPU metadata bindings. Both variants matched the payload, depth and stencil oracle for 4,096 draws each across masked and plain shapes. For each variant 34 deliberately stale offsets and 34 stale slots selected the predicted wrong values. Removing the unused SPIR-V declarations repeated the same cases. No invalid address is submitted.

Retain the complete output of run.py as `out` and use two fresh scratch directories. Run these commands from the same checkout.

```sh
python3 -B "$kit/slots.py" "$PWD" "$out" "$pixel_tools" "$LVP_ICD" "$(mktemp -d)/slots"
python3 -B "$kit/review/alias.py" "$PWD" "$kit" "$out" "$pixel_tools" "$LVP_ICD" "$RADV_ICD" "$(mktemp -d)/banks"
```
