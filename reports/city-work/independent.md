# Independent replay of the report bundle

The source-only bundle at BUNT #64 plus the first 14 reports passed a fresh cross-check. This check reused the original synthetic input files and the pinned dxil-spirv build. It did not rerun the entire source-to-guest preparation chain, access Windows, or measure game performance.

- All 10 packaged patch files, including the duplicate typed review copy, applied independently with git apply and GNU patch using zero fuzz. For each file the resulting edited source exactly matched the author's original patch applied to #64. Blank context-line normalization had no effect on the implementation.
- All 540 linked pipelines compiled again on the three RADV null targets using the report's two wave modes. The four compiler tables compared byte for byte with this package. The 264 format-path pipelines also reproduced their compiler and summary tables.
- The 96-link independent pixel review reproduced both CSV files. The 768-pattern literal check matched 24 cases, and the typed software test log matched after skipping its system identifier. The primitive validator control and all 320 translated pixel comparisons passed, with 72 mismatches in each group of 80 when the unmasked shader replaced the candidate. The 18 pixel codegen links reproduced their table.
- The scripts passed Python parse and shell syntax checks. No stale relative Markdown targets, personal paths, captures or binary artifacts surfaced. The example D drive paths in the pixel census use placeholders.

No blocker found for retaining this as a test-only report. Keep all candidates out of the default runtime. Hardware timing and visual qualification remain separate.
