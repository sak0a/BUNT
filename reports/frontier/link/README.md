# Check a mesh and pixel shader pair

Use Python 3.9+ on two previously validated **final DXIL containers** known to be the native mesh and pixel stages of the same pipeline. Select the exact pixel variant, including any quad mask. Run from the repository root.

```sh
python3 -B reports/frontier/link/scan.py full.dxil color.dxil
python3 -B -m unittest discover -s reports/frontier/link -v
```

The CLI prints one JSON object. Exit 0 means the scanner accepted the signatures. An empty candidate list is valid. Exit 2 with `status="refused"` and a reason means coverage is unknown. Keep refusals separate from zero-candidate pairs. The Python entry point is `scan_pair(mesh_bytes, pixel_bytes)`.

The scanner checks the stage headers and compares the mesh OSG1 and pixel ISG1 against PSV0. Every declared pixel input must match the producer by semantic, index, register, component type and mask. A candidate is a user TEXCOORD occupying an entire four-component vertex row and absent from the pixel declarations. An unused input remains live even when its read mask is zero. Packed rows and other semantics stay intact. The supported subset excludes other stages, nonzero streams, primitive attributes, arrays, dynamic indexing, minimum precision mesh outputs with unwritten components, pixel depth output and system semantics beyond position and pixel targets.

`declared_bytes_upper_bound` counts four bytes per candidate component times the declared maximum vertices rounded up to 32, following [mesh_output_bytes](../../../crates/jaxe-shader/src/emit/container.rs#L124). In the [synthetic pairs](../pairs), full/color gives one TEXCOORD1 row, or 2,048 of 6,144 declared bytes at 128 vertices. Full/water keeps both rows. Lean/color has no candidate and lean/water is refused. Only three vertices are emitted in this fixture. The declared bound says nothing about actual bandwidth or elapsed time.

This read-only screen checks metadata. It cannot validate LLVM bitcode, confirm a live pipeline pairing or certify a rewrite. Keep each result local to the two reported shader hashes. Before changing a translator, check actual pair frequency, preserve rasterizer and side-effect behavior, validate regenerated stages and compare masked and unmasked color, coverage and depth against the originals. Use the original pipeline on uncertainty.
