# Tight texts

`<hash>.compute.hlsl`: a program that gives the picture of today's replacement with less work for the card.
`BUNT_TIGHT_COMPUTE_SHADERS` asks for them: `1` for all, hashes with commas between, `0` for none. Without a word an
RX 9000 runs the four that were measured ([docs/measured-shaders.md](../../../docs/measured-shaders.md)), other cards none.

- The base is `../fast-cs/<hash>.compute.hlsl`, or `../<hash>.compute.hlsl` where there is none. The build keeps the
  tight one under the hash of that compiled program. Any other program in use (own pack, Radeon lighting, denoise,
  light without ray tracing, `BUNT_RAY_SOUND`) stays as it is.
- It binds what the base binds, in the same order. Includes of `..` are found.
- With another `[WaveSize]` than the base it runs only on a Radeon that has waves of 32 and of 64.
  Name a wave size where the base does: without one it runs at any width, on any card.
- The ray programs `6d7fe7745ab9c6d8` and `f22a76fcb967ee59` keep each `#ifdef` guard of the base. On RDNA 4 the
  guarded variants are what runs. The build stops if a guard is missing, or does nothing: the plain program and its
  three variants have to be four different ones.
- Every loop of a ray program ends by a count, no later than today's, whatever its waves do. Every ray is asked for
  infinities, NaN and a direction of zeros where each of today's is. The build reads both from what DXC made of the two
  texts (`apps/bunt-engine/ray_guards.rs`), for each set of guards, and stops where one is missing at any place.
- A line `// Base: <file>, BLAKE3 <hash>` names the text it was compared with. The build stops where the base is
  another one by now, and says what to write after the next comparison. The hash is of the base's text: every version
  of DXC makes another compiled file of the same text. Includes that both take change both and do not count.
- `2dc364df5d3278b8` and `940c2635dc1312f4` give today's bits with DXC 1.9.2602.17. With 1.9.2609.5 and 1.10.2611 some of
  their light differs in the last bits. So the build warns where DXC is another one. The release takes that of the newest
  Windows Kit on its machine.
- After taking a text away or changing one of the ray programs, delete `target/shader-replace/tight` and build again.
  The old compiled files stay there otherwise, and the package check stops on them.

No list names the files: add one here, and the build, the engine, the package and the tests take it. Compare it
with the base first (`tools/tight/`), then on a card (`tools/compare_tight_shaders.cpp`).
