# Offline exclusions for the city depth experiment

Use a private, immutable copy of `created-pipelines.bin` from the matching build. Run from the repository root with Python 3.10 or newer. The tool opens one file in binary read mode and prints aggregate JSON. No shader container, game files or device are needed. Keep both snapshot and results private.

```sh
python -B reports/city/screen/screen.py created-pipelines.bin
python -B -m unittest discover -s reports/city/screen -v
```

A saved recipe shows a creation request. It cannot establish whether the pipeline compiled, was bound or appeared in a particular scene. Each record counts once, including duplicates. The three groups use exact mesh and pixel pairs from [amd_lod.rs](../../../crates/jaxe-shader/tests/amd_lod.rs). TREES and WATER use the pixel identifiers in [by_hash.rs](../../../crates/jaxe-shader/src/emit/by_hash.rs). The alternate pixel on the WATER mesh needs separate coverage checks. Other combinations contribute only to the file total.

- **Rejected** means the recorded request violates this experiment's narrow requirements. Require depth enabled with full writes and a less or greater comparison, strict or inclusive. Exclude stencil, requested depth bounds, forced samples, sample count or quality other than 1 and 0, no color targets, alpha to coverage, logic ops, blending and partial RGBA write masks. A partial mask on a narrow target may be harmless. The exclusion is deliberately conservative.
- **Unknown** covers every remaining record. No result grants eligibility. Reasons count records and may overlap. An uncertainty can also occur on a rejected record. Missing stream state and omitted fields give limited evidence even when the host would supply defaults. A non-full sample mask may be replaced during quad translation. The host suppresses blending on known integer targets, so that flag alone produces uncertainty there. Other blend requests are excluded even if the legacy device path could override them. Only active targets count. Shared blend descriptions use slot zero.
- Even complete saved state cannot prove the actual shader variant, resource immutability, coverage, side effects, output completeness, read-only depth binding, aliasing, bounds or safe reordering. These need independent draw and dependency evidence. Never use these counts as frequency, overdraw, timing or a performance estimate.

The format follows BUNT `703aff4` [Record and listed](../../../crates/jaxe-gpu/src/pipeline/created.rs), [stream sizes](../../../crates/jaxe-gpu/src/pipeline.rs) and [GraphicsState and host_blend](../../../crates/jaxe-gpu/src/pipeline/host.rs). Only little-endian VICPSOS1 is supported. The reader refuses incomplete framing, unknown state types, conflicting or duplicate entries, empty input and oversized data. Limits are 1 GiB total, one million records, 1 MiB per body, eight stages, eight targets and 32 layout elements. A parse failure exits nonzero without a partial summary. A cut exactly between records is indistinguishable from a complete shorter file. This is a structural check, not validation of all D3D12 fields or cache provenance.
