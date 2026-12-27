# Proved 1,024-slot pixel metadata prefix

Offline extension of [the guarded V1 fixture](../pixel_emit/README.md) for #66. The original host and V1 test are unchanged. Apply only in the scratch runner. The additional ABI is exactly the following ASCII line with one LF.

```text
BUNT_PIXEL_METADATA_V2 t1 space8 R32G32_UINT 1024 stride shift
```

The V1 proof first establishes one typed load candidate, two equal original addresses and safe control flow. A V2 request additionally requires that the exact slot used for both reads is a bitwise AND with literal 1,023 after optimization. For every 32-bit input this yields a slot in [0, 1023]. At eight bytes per element the last possible byte is 8,191. There is no new clamp. Unproven indices, including wider masks and UMin bounds, decline before the shader changes. A declined request returns the **original** shader with no manifest.

For eligible requests the V1 and V2 shader bytes are identical. The digest alone cannot establish which capacity contract the host has verified. Require the exact requested manifest and a trusted proof for the matching shader and generation. Never feed an arbitrary V1 shader to a shortened table. Keep the two original metadata tables and the entire immutable descriptor generation available. The smaller SRV changes neither the heap slot range nor any guest payload read. A mixed batch requires every draw using that table to satisfy the bound. Otherwise use the original path.

## Reproduce

Use the Linux tools and dependencies of the V1 kit. The runner applies V1 and the optional patch to a fresh copy. It compares all 48 original, V1 and V2 translations in one test per profile, rejects three malformed contracts, validates the control and request DXIL, and checks the address operand of every typed load against the exact SSA mask. All V1 digests must match the checked-in full-table results.

```sh
out="$(mktemp -d)/prefix"
python3 -B reports/city-bindings/prefix_emit/run.py "$PWD" "$out"
diff -u reports/city-bindings/prefix_emit/results.csv "$out/results.csv"
diff -u reports/city-bindings/prefix_emit/amd-results.csv "$out/amd/results.csv"
diff -u reports/city-bindings/prefix_emit/rdna2-results.csv "$out/rdna2/results.csv"
```

| Simulated translation profile | V1 paired | V2 paired | V2 original |
|---|---:|---:|---:|
| Generic | 12 | 4 | 12 |
| AMD, portable heap | 16 | 8 | 8 |
| RDNA2 first-lane protection | 0 | 0 | 16 |

Each row counts 16 synthetic cases. Duplicate guest widths are included. No live draw coverage or timing is inferred. Compared with V1, V2 changes the required snapshot payload from 16 MiB to 8 KiB for eligible batches. The 2,048-fold reduction is a **payload ratio**. Actual allocation granularity, residency, CPU traffic and GPU time require separate measurement. The V2 compiler emits the same operations as V1 on every shared positive case.

High confidence in the narrow range proof. Unknown eligibility, live heap ownership, PSO integration and overall benefit. Reject any stale generation, malformed or mismatched proof, out-of-range access, output drift, device diagnostic or performance regression. Discard the private variant to roll back.
