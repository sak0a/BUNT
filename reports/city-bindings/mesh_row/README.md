# Mesh address predecode from the fourth root row

This optional experiment layers on the two mesh patches in #67 at `412e3007`. It replaces the eight-word experiment in the scratch build. No shipped source or default changes here.

The prior city census found packed addresses in `b0[3].x` and `.y`. V1 required `b0[0].y` plus a specific table and a second row. Those predicates cannot describe the observed sources. The listing alone does **not** establish that the packed word is a root constant or that `.w` is available. The next check is the paired guest census below. No private captures are in this kit.

## Contract

- Require the existing Wave64, native fixed-count mesh, topology, thread, optimizer and read-only checks. Reject probes, spills, auxiliary fields and layouts with any parameter extending into word 15 or beyond, even an unread one. Require a live 64-byte b0 and only constants and table entries through word 14.
- Trace a single live typed first-lane consumer and its heap and group arithmetic in optimized SSA. Require the exact b0 binding and the same word 12 or 13 behind the slot mask and the shift. Resolve that word to a unique constant slot and dword in the translator's metadata. A missing, different or ambiguous source leaves DXIL and the packet untouched. Unlike the permissive text census, this matcher expects the generator’s operand order and a direct slot mask. A surviving unsigned clamp or reordered add can still lead to refusal.
- Preserve the original slot, guard, typed access, first-lane operation and downstream address. Replace just `(word >> 6) & 0x1ffff0` with column 3 from the already loaded row. The original source remains available. No extra CB load, resource access, root expansion or GPU readback.
- Append one private origin marker carrying the source's slot and dword. Resolve its packet index once at pipeline creation. After the ordinary packet has been populated, derive word 15 from its submitted value before deduplication. Retain the #67 replacement, compile-time pairing and cache protections with a new feature key and VMP2 wire tag. Submitting through native indirect dispatch assumes the current one-argument host signature, which cannot mutate the root. Revisit this if command generation changes.

## Reproduce

Use a complete checkout, Linux, Python 3.10+, cc, DXC/DXV, Rust 1.98.1 and cached dependencies. Use fresh scratch paths outside the checkout. Give each checkout its own Cargo target directory. A stale copy of the old census example from a shared target produced no score in development. Rebuilding the current example admitted two of four synthetic guest containers and refused the corrupt control. The cross check requires the Windows MSVC Rust standard library, skips the native C++ build steps and never links or runs a Windows app.

```bash
kit="$PWD/reports/city-bindings"
out=$(mktemp -d)
python3 -B "$kit/mesh_row/check.py" "$PWD" "$out/matrix"
python3 -B "$kit/mesh/census/census.py" --self-test
bash "$kit/mesh/cross.sh" --row "$PWD" "$out/cross"
```

The check generates eight mesh shapes, two guest widths, four profiles and four arms (baseline, V1 enabled, row disabled, row enabled). It validates all 256 containers with DXV and compares metadata. The four expected rewrites use both observed channels on synthetic slot 3. The guarded branch falls from 78 to 77 static instructions and the chain from 72 to 71. Each body compares equal after substituting just the proved arithmetic and renumbering SSA values. The other 252 containers match baseline, including an unused declaration over word 15, a contradictory source, different shifts and masks, exact counts, Wave32 and disabled dead code elimination. The [extracted host replay](../mesh_host/replay.py) checks all emitted pairs through the codec and 65,536 changed sources with repeated binds on the four candidates. It checks stale packets, bad tags, replacement, signature invalidation, disabled decoding and compile-time rejection of an unpaired producer.

## Replay the existing private pairs first

In a fresh disposable checkout at this report revision, apply only the following patches in order. Supply the existing private directory described by the [paired census](../mesh/census/README.md). Never publish private files, paths or identities. The census needs no game launch.

```powershell
$kit = Resolve-Path reports/city-bindings
$env:CARGO_TARGET_DIR = Join-Path $PWD "target-mesh-row"
git apply "$kit/mesh/shader.patch" "$kit/mesh_host/host.patch"
if ($LASTEXITCODE) { throw "Mesh and host patches failed" }
git apply "$kit/mesh_row/row.patch"
if ($LASTEXITCODE) { throw "Row patch failed" }
New-Item -ItemType Directory -Force crates/jaxe-shader/examples | Out-Null
Copy-Item "$kit/mesh/census/census.rs" crates/jaxe-shader/examples/census.rs
python -B "$kit/mesh/census/census.py" --row "$capture"
if ($LASTEXITCODE) { throw "No score" }
```

The output counts programs once each, in order of exclusion. The categories are missing x/y constant, live word 15 or later, declaration crossing the boundary, another host field, further checks including stage/profile/SSA, then actual rewrites. The tool requires the same category per input in both arms, full baseline byte parity and a valid marker exactly when DXIL changes. An incorrect feature or missing pair gives no score. For the Linux synthetic check follow the existing smoke procedure in the patched scratch tree with `"$out/matrix/x-base"` as the control directory and append `--row` to the smoke command.

**Hold for verification.** The fixture models the observed channels, with synthetic native declarations. Real eligibility and any speed change remain unknown. If admissions are zero, use the exclusion counts before planning any drive. Otherwise verify private DXV, output parity and actual bindings on direct and indirect draws, including replacements and cache reloads. Compare matched warm city and control windows with separate hitch, stability and image checks. A driver may already fold this arithmetic and CPU binding could cost more than it saves. Discard the scratch build and its private cache to roll back.
