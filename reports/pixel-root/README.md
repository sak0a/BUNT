# Can an indexed pixel load skip both metadata buffers?

**Yes for two pinned synthetic shaders in a private replay.** Their only payload address is known from the final draw packet and one immutable descriptor. The CPU can pass the exact byte offset in the word previously occupied by the element index. Neither shader needs to look up stride or shift. No live city shader is admitted by this test.

This builds on the [#68 ownership experiment](../heap-ownership/README.md) at `16bbcd3e1e6fd69d58fdef56089e9ba1ae241383`. The [plan](plan.md) sets the gates. The change is confined to this report. All compiler edits are in disposable test copies. There is no runtime switch, updated application or replacement shader.

## Results

The [48-case emission test](emit.py) selects only the AMD-profile guest Wave64, indexed, ten-bit fixture, with and without quad masking. Width, profile and access mode are required **in addition to** the full control digest. The guest Wave32 control can have identical shader bytes. Both changed DXIL containers passed DXV and the private root compatibility check. The other 46 controls were byte-identical. These are selection rules for this experiment, not estimates of coverage.

| Static instruction count | Original | #67 paired | Direct offset |
|---|---:|---:|---:|
| DXIL masked | 50 | 44 | 33 |
| DXIL plain | 40 | 34 | 23 |
| GFX1201 masked, SSBO | 59 | 56 | 38 |
| GFX1201 plain, SSBO | 42 | 42 | 23 |
| GFX1201 masked, texel buffer | 67 | 60 | 42 |
| GFX1201 plain, texel buffer | 53 | 47 | 28 |

The GFX1201 rows come from Mesa RADV's offline null hardware compiler with automatic wave selection. All 12 original machine digests and metrics match the [earlier controls](../city-bindings/drivers/amd.csv). The paired column uses the earlier V1 results, identical to the V2 shader code for these cases. On Navi21, Navi31 and GFX1201 across the two mappings the [direct programs](results.csv) saved 16–25 static instructions. Partner mesh code, vector and scalar register counts, scratch and LDS stayed unchanged within each pair. The alternate mappings are compiler controls. Neither reproduces a Windows driver.

- **Paired images.** The [software raster comparison](raster.txt) used Vulkan llvmpipe with an SSBO mapping, a fullscreen triangle and a 128 × 128 float target. It matched color, depth and stencil at 9,437,184 pixel positions across 576 draw pairs. It varied 16 masks, six slots, high slot bits and three indices, including the last valid element. All 36 deliberately incorrect roots changed the result. The host refused 24 out-of-range or wrapping inputs. Legacy tables were present but perturbed during this comparison.
- **No metadata descriptors.** The [independent test](review/README.md) omitted GPU metadata resources entirely. Every slot was exercised twice with a changed shift. All 4,096 positive draws matched the CPU payload, depth and stencil oracle. All 34 stale offsets read exactly the previous word. Repeating after stripping dead SPIR-V declarations produced the same results. UBSan host checks covered 33,898,496 admitted accesses, 43,347,968 refusals and 1,843,200 guarded skips.
- **Confidence.** High for these isolated cases. Live shader frequency, CPU cost, driver code, time savings, frame tails, memory residency, motion and native visual parity remain unknown. A single uniform payload is a poor proxy for a large shader with many independent accesses.

## Contract and failure cases

[The fixture](fold.rs) replaces two ordinary metadata loads and the multiply, add and overflow logic. The dynamic descriptor still uses `b0[1] & 1023`. The original upper clamp, raw payload load, masked discard and outputs survive. [The packer](draw.inc) checks a private view up to 2,048 bytes, a four-byte multiple stride up to 65,536, shifts 0/4/8/12 and final word bounds. For an authoritative null or CBV marker it writes `UINT32_MAX` and the PS skips the raw access. No metadata key can establish that marker by itself. Use original behavior for unknown views, overflow and out-of-range requests.

A correct root signature cannot detect the wrong interpretation of `b0[0]`. Reusing an old offset after descriptor publication can silently read another valid word. The stale-root controls demonstrate this failure. The direct programs deliberately retain the original legacy SRV declarations. The D3D12 application still needs its own correct bindings and private lifetime proof. No readback or caller-managed mutable input is permitted to justify the substitution.

Do not deploy. A future host would have to prove exclusive use of the index and isolate a final per-stage packet [before the sent-constant cache](../../crates/jaxe-gpu/src/draw.rs#L4676-L4723). Never overwrite the guest constants or bypass the equality cache. Couple PSO, ABI, immutable payload generation and final packet for the entire draw. Decline indirect updates, mixed consumers, alias changes, replacements, probes and unproved backing. Rebind the complete original path on pre-submit refusal. Never replay a possibly submitted draw. Keep caches isolated.

## Reproduce

Use the [#67 Linux toolchain and driver prerequisites](../city-bindings/drivers/README.md), Rust 1.98.1 with the MSVC Rust target and offline dependencies, DXC/DXV 1.10.2611.19, Vulkan validation, spirv-opt and g++ with UBSan. Set `pixel_tools` to the built `pixel-tools` directory from that replay. Use a fresh path outside the checkout. No game files are needed.

```sh
kit="$PWD/reports/pixel-root"
out="$(mktemp -d)"
emit="$out/emit"
python3 -B "$kit/emit.py" "$PWD" "$emit"
python3 -B "$kit/replay.py" "$PWD" "$emit/amd" "$pixel_tools" "$LVP_ICD" "$RADV_ICD" "$out/replay"
python3 -B "$kit/verify.py" "$PWD" "$out/replay"
python3 -B "$kit/review/check.py" "$PWD" "$emit/amd" "$pixel_tools" "$LVP_ICD" "$out/independent"
python3 -B "$kit/suite.py" "$PWD" "$out/suite"
```

Run `python3 -B reports/pixel-root/verify.py "$PWD"` for just the saved compiler comparison. Compiler version changes can change digests. The isolated suite keeps the guarded rewrite compiled but inactive and removes the stale source alias in scratch. The emission driver runs separately with its own test-only variable and temporary fixture files. The isolated shader suite passed 185 tests with eight ignored, and the MSVC-target Rust test check passed. Putting the emission fixtures inside the suite previously tripped three source and environment discovery checks. The final harness separates the two tasks and leaves the tests intact.

## Next decision

First use the #67 coverage study to identify candidates. V2 eligibility alone is insufficient. Separately count single-use, uniform, final host-resolvable indices and whether an immutable generation is available, by actual submitted draws and aggregate GPU cost. Stop if none qualify. Require a native debug-layer replay and image and motion checks before any matched timing. Compare CPU packing and root churn as well as native GPU time, frame tails and device health. Discard these fixtures for rollback.
