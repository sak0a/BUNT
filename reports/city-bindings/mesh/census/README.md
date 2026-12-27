# Private mesh admission census

This optional test answers a narrower question than the DXIL scan in #66. It reruns the real translator on saved **guest** containers and checks for the new host fields. One input corresponds to one saved mesh program, with no frequency or duration weighting. The capture is taken before shader replacement. A candidate may never run or may be replaced. No timing, picture or driver claim follows.

Use a separate, disposable checkout of #66 with both mesh patches applied. Keep private captures outside the checkout. The command needs offline Cargo dependencies, the normal build toolchain and Python 3. It reads a flat, trusted directory of original `JAXE_SHADER_SAVE` pairs named `<16 lowercase hex>.mesh.cdxil` and `<same>.mesh.dxil`. Ordinary unpacked cache DXIL alone is insufficient. No game, current benchmark or device is required. Do not copy game files into the report.

From the already patched scratch checkout, in PowerShell, with `$kit` pointing to this folder and `$capture` to the private directory, use

```powershell
New-Item -ItemType Directory -Force crates/jaxe-shader/examples | Out-Null
Copy-Item "$kit/census.rs" crates/jaxe-shader/examples/census.rs
python -B "$kit/census.py" --self-test
python -B "$kit/census.py" "$capture"
```

The wrapper clears inherited `JAXE_*` settings in its children and fixes `JAXE_SHADER_OPT=16712191`. It uses AMD RDNA defaults, maximum wave 64, native 16-bit, no RX 6000 or RDNA 2 policy, and 999999 / 606782 view limits. It checks each guest against its BLAKE3 filename and requires the disabled arm to reproduce its paired translated DXIL **byte for byte**. The second pass requires the private field pair if and only if DXIL changed, with the original eight-word root budget. The wrapper compares the two private input fingerprints in memory. Publish only its three counts. Avoid running the internal Rust helper directly.

Any missing pair for a selected guest, rejected translation, unexpected hash, mismatch, ordinary read error or empty set gives no score. The scan does not recurse and cannot establish completeness of a capture. A different translation profile or build can also cause refusal. Match that offline profile and repeat both arms before using any count. The self-test covers the aggregate and mismatch logic only.

## Synthetic end-to-end check on Linux

This optional smoke test needs no private files. It assembles four synthetic GFX10 mesh programs with #66's guest fixture, wraps them in minimal XDAT/XBCH/FSSM containers, replays both feature arms through `emit::translate`, and deliberately corrupts one reference. Expected results are two admissions, two controls, then refusal.

From a **fresh** disposable checkout with both patches applied, feature off by default, `census.rs` copied as above and offline dependencies available, set `kit` to this folder's absolute path and `control` to the `fixed-base` directory produced by the mesh test. The script creates one Rust example in this scratch tree. On Linux, reuse the existing report's link shims.

```bash
cc -c reports/wave64/linux.c -o "$PWD/linux.o"
export RUSTFLAGS="-Clink-arg=$PWD/linux.o"
python3 -B "$kit/smoke.py" "$PWD" "$control"
```
