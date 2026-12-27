# Explicit cull flag for padded Wave64 primitives

Scratch-only code experiment against BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`. Do not deploy this patch as a default. No runtime, game assets or physical GPU timings were used.

The baseline initializes every fixed primitive slot with (0,0,0), retains that initialization on skipped paths, and also writes zeros when a dynamic guest word is explicitly culled or out of range. This prototype adds `SV_CullPrimitive` to let hardware drop those primitives without assembly. Each original index call is retained and paired with its flag, in order, under the same guard, for the same slot. Preclear means true. Dynamic rejection uses exactly the existing cull predicate. A legal but degenerate dynamic word keeps its original semantics. The proof never relies on a triangle area estimate or on inspecting past-frame geometry.

Scope is intentionally narrow. Native Wave64 fixed 128 threads, 128 vertices, 128 primitives, no other primitive output signature, no probe or relay, and 512 bytes of conservative output budget available below the 32 KiB mesh limit. The experiment is always enabled on eligible shaders in an isolated source copy. Reverting to A and its separate matching cache is the rollback. Never share shader or pipeline caches between arms.

## Reproduce

Use the #64 Linux harness dependencies, including a C compiler, Python 3.10+, cached Rust/Cargo dependencies (1.98.1 tested), dxc and dxv (1.10.2611.19 tested), libz3.so.4. Use a fresh external copy of this directory without spaces in its path.

    python3 -B replay.py /absolute/path/to/checkout
    cmp comparison.csv trial.csv
    dxc -T ms_6_6 -E main cull.hlsl -Fo sample.dxil -Fc sample.ll
    dxv sample.dxil

The harness injects a synthetic test module into private two-crate copies. The C stubs abort if a Windows validator loader is called, and external DXV validates all distinct DXIL containers. `patch.py` generates `cull.patch` and edits only the B test copy. The HLSL sample supplies an independently compiled signature reference. Its special unallocated primitive bool uses kind 30 and writes 32-bit values via opcode 172.

## Evidence

372 A/B fixture pairs on the effective optimizer mask 16712191 cover two edge policies, fixed and exact counts, unpinned Wave32 and Wave64, and three group sizes. 338 pairs were byte-identical. All 34 changed programs and all controls passed DXV. Static DXIL costs were +1 statement on two, +2 on 24 and +3 on eight. The conditional city fixture changed from 34 to 37 statements, adding two flag stores and one zero extension. For edge policy 0 the container grew from 2636 to 2921 bytes. Symbolic checks on the actual emitted code for eight dynamic fixtures verified 336 conditions including positions, topology, guards, flag values and output slots for every packed 32-bit word, count input and valid flattened lane. All 40 deliberate mutations were detected. These are models, with DXIL semantics and valid bindings assumed.

Three further boundary fixtures passed DXV on both builds. A 63-component vertex signature at 128 vertices consumes 32,256 bytes, leaving exactly 512 bytes, and qualified. A 64-component signature with no budget left was byte-identical. An existing primitive signature was likewise unchanged.

Expected impact is uncertain. This targets primitive setup, not vertex ALU, Mesh Shader invocations or CPU submission. A hardware implementation may already discard repeated-index primitives just as cheaply. Ordinary solid rasterization of these degenerates should shade no pixels. There is no evidence for a pixel-shading win. The extra stores and per-primitive output allocation could regress occupancy and frame time.

## Promotion gates

Before a hardware trial, qualify actual output signatures and output budgets, link against original pixel stages and original full pipeline states, check driver acceptance and inspect RDNA assembly. Exclude wireframe, conservative rasterization, rasterization queries or any mode where degenerate primitives can be observable unless proven equivalent. The scratch translator has no pipeline-state guard. Validate coverage, primitive IDs, depth, motion and color, including inactive lanes, cull-heavy scenes and full-occupancy controls. Record actual surviving primitive counts with culling disabled and enabled. Require repeatable savings above noise in warmed isolated ABBA tests for city and streaming scenes, stable frame tails and no regressions. None of these promotion gates are cleared by DXV.
