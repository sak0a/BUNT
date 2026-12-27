# Native mesh WaveSize compatibility

**Historical #51 results.** For the current implementation and comparison harness see [Guest Wave32 first-lane preservation](GUEST32.md). Reproduce this older report from [af76d61](https://github.com/sak0a/BUNT/tree/af76d6111c164ad216b4a7aef3197980fc2e1afe).

**Partial fix. Hold before any gameplay trial.** This draft stacks on [BUNT #50](https://github.com/sak0a/BUNT/pull/50) at `53b83c7e7e6cd0e1904a77ca795af31a6a155422`. The scope is native mesh emission when the existing request `JAXE_MESH_WAVE32=1` is active. On this branch the AMD [PowerShell](../../release/jaxe.ps1#L1907) and [launcher](../../launcher/src-tauri/src/launch/switches.rs#L165) paths can reach the change even with guarded counts **off**. No launcher setting was edited.

## Cause and policy

[DXC's validator](https://github.com/microsoft/DirectXShaderCompiler/blob/9c9779de3d7a60f9ff6bf7e3fdc566dd32de8956/lib/DxilValidation/DxilValidation.cpp#L7028-L7033) accepts the WaveSize entry property only for compute and node shaders. The parent emits it for certain native `ms_6_6` shaders. The Linux validator rejects these containers before hardware scheduling can be assessed. This evidence establishes a DXIL compatibility defect. The Windows validator, driver behavior, actual failure rate and any connection to device loss remain unverified.

1. Keep the guest group and lane lowering. After any conversion to compute, consider only native mesh programs with a 32-lane request and a constants-only root layout. Require zero shared storage, apart from an exact-count publication with #50's independent proof of a single writer, no guest shared memory and explicit synchronization. Merely finding one request site cannot establish a single writer.
2. Check the final optimized module before writing metadata. An optimizer pass can introduce a wave operation. Require clear wave feature flags and a small function allowlist covering group IDs, flattened indices, root constants, scalar operations, barriers and mesh exports. Even an unrecognized dead declaration vetoes the change. Extending this set requires a new safety argument.
3. For admitted programs, clear the width at the common source of entry tag 11, PSV0 limits and the returned width. The resulting limits are 0 and `u32::MAX`. Preserve the existing compute retry contract, including the point before the Polaris cleanup at which the width is returned. No validator suppression, byte patch or replacement shader is involved.
4. Excluded programs retain #50's bytes. **They still fail this validator with the request enabled.** This draft supplies no general emulation for such meshes. Do not remove the width globally, force the launcher setting off, or skip rejected draws as a workaround.

## Why first-lane reads are excluded

The additional `readfirst` guest exports the result of `v_readfirstlane_b32` on the flat thread ID as position Z. Disassembly confirms the chain through `waveReadLaneFirst` and `uitofp` to the Z store. Consider 64 consecutive active lanes and input `64 | (1 << 12)`. Thread 32 should read 32 from the second guest wave. A single physical Wave64 covering both guest waves can give it 0. This is a modeled export discrepancy. The example uses degenerate geometry and demonstrates no image difference. Independent review identified this case and rejected a blanket removal. Unknown shared-memory ordering can also depend on wave width without a lane intrinsic.

## Linux evidence

Using Rust 1.98.1 and DXC/dxv 1.10.2611.19, the results below repeat separately with `JAXE_SHADER_OPT` unset, 16716287 and 0. Each row has 28 otherwise-valid synthetic mesh shapes at 32, 64 and 128 threads. The parent fails all 84 with the request enabled. Independent review checked the diagnostic categories, the counterexample, the group ID allowance with optimization disabled and the difference between storing counts and proving the writer.

| Counts | Repaired, byte-identical to unforced | WaveSize-only failures retained | Separate invalid position cases | Unchanged valid compute controls |
|---|---:|---:|---:|---:|
| Fixed | 69 | 15 | 3 | 2 |
| Guarded | 69 | 15 | 3 | 2 |
| Exact | 21 | 63 | 3 | 2 |

* The five excluded shapes in fixed and guarded are four guest shared-storage controls and `readfirst`. All 15 guarded positive fixtures including `masked-128` validate. Exact additionally holds back unproved shared publications. Its three malformed position controls also report WaveSize, for 66 total WaveSize diagnostics in that row. The three invalid position controls in each other row retain the position error only.
* Across all masks and count modes the candidate emitted **801 of 801 byte-identical outputs with the request absent** compared to the parent. There are 477 repaired and 279 retained WaveSize-only failures under the request across the repeated configurations. The other 27 malformed and 18 compute observations are controls. These are repeated synthetic checks. They say nothing about the share or cost of eligible game shaders.
* The compute fixtures use the normal translator with a lane instruction and assert both the returned widths and PSV limits for 32 and 64. Dead work can optimize to `ret void`. This checks width metadata and byte preservation only. Native guest Wave64, Polaris, relay execution, real descriptors, linked PSOs and driver scheduling still require separate testing.
* The ordinary library test layout with the Linux abort-on-use link shim passed 185 shader tests with eight ignored. A Linux Rust type check of the shader tests targeting `x86_64-pc-windows-msvc` with `blake3/pure` passed. Neither executes a D3D12 application.

## Reproduce

Use the [Linux prerequisites](README.md#reproduce-in-linux-scratch). From a clean checkout of this draft use a temporary directory outside the repository. The test compiles both revisions using identical synthetic fixtures and starts each setting in a fresh process. Cache dependencies before running offline Cargo.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/parent" 53b83c7e7e6cd0e1904a77ca795af31a6a155422
for mask in 16716287 unset 0
do
    python3 -B reports/guarded_mesh/wavecheck.py "$scratch/parent" "$scratch/wave-$mask" --mask "$mask" || exit 1
done
```

`wavecheck.py` checks the full filename set, cross-mode behavior, parent failure messages, compute metadata, PSV limits and exact bytes. It validates each distinct comparison outcome with dxv and writes per-case JSON. A successful regression check prints **HOLD** because some failures deliberately remain. The original `run.py --wave32` all-shaders check still fails. Use that stricter acceptance requirement for promotion.

## Decision and rollback

Confidence is high for the observed validator repair and limited for real coverage. The implementation is localized. Widening the safe set is more difficult. There is no measured speed benefit. A driver may choose a slower width, change occupancy or expose hidden assumptions. The changed sources and retired `emit/shader.rs` cache alias can invalidate translations even for the unforced path.

Keep the original binary and cache snapshot. Using the same private input set and validator, inventory the parent and draft separately with fixed and guarded counts, with the request absent and enabled. Require complete reference coverage, no validator errors, no unexpected width changes, linked PSO success and evidence that guarded counts are used on costly draws before attempting a route. Stop on any failure or zero coverage. Keep the launcher and optimizer settings fixed for real runs. Train disposable independent caches. Check geometry, depth, shadows, motion and device health before scoring. Restore the original build and matching snapshot to roll back.
