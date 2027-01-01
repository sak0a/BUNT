# Comparing a tight shader with today's, without the game

Runs the HLSL of a replacement shader and of its tight form (`shaders/replace/tight/`) on made-up inputs on a
software Vulkan device, compares every output bit for bit, and counts both for the RX 9070 XT's chip (`gfx1201`).
No game files, no card.

Linux, with `mesa-vulkan-drivers spirv-tools libvulkan-dev g++ python3-numpy` and
[DXC](https://github.com/microsoft/DirectXShaderCompiler/releases) with SPIR-V output. From the repository root:

```
mkdir -p target/tight && g++ -std=c++17 -O2 -o target/tight/runner tools/tight/runner.cpp -lvulkan
python3 tools/tight/compare.py                    # lists the programs that have scenes
```

The scenes come with each tight text, so there may be none yet. For one that is listed:

```
export DXC=/path/to/dxc                           # if dxc is not on the path
python3 tools/tight/compare.py <hash> --faults    # shaders/replace/tight/<hash>.compute.hlsl, or --new FILE
python3 tools/tight/compare.py <hash> --counts
python3 tools/tight/compare.py <hash> --save target/tight/scenes      # for the card
```

`--save` also works on Windows, with python and numpy alone, unless a scene runs the program to make its inputs
(a25ed0e3d4d521ba does). All scenes of all programs are several GB.

| File | What it does |
| --- | --- |
| `compare.py` | Both texts on each scene, twice: with the device's `f32tof16` and with one that cuts off, as a Radeon's. `--faults` plants the faults of the scene file, each of which has to be found |
| `scenes/<hash>.py` | The inputs of one program and its faults. They come with the program |
| `hx.py` | Compiles, runs and counts: `hx.stats` and `hx.asm` are Mesa's RADV compiler, `hx.rga` is AMD's, if `RGA` names the Radeon GPU Analyzer |
| `dyn.py` | How often the waves of 32 run each part of a program on a scene |
| `runner.cpp` | The Vulkan side |

What it proves: on these inputs both texts give the same bits. A scene in which today's program changes nothing that
is compared is an error, unless the scene file lists it in `QUIET`. An output that is bound for writing and not
compared is named as a warning. What it does not prove:

- The software device has 8 lanes a wave, and `[WaveSize]` is taken out of both texts.
- It runs the threads of a group one after another up to each barrier. A race does not show.
- A card's driver may fuse a multiplication and an addition. Only a card tells.
- The counts are of what Mesa's compiler makes, not AMD's. Fewer instructions are no proof of less time.
- There are no ray structures. The scenes of a ray program put a stand-in for `RayQuery` in both texts.

On a card: `tools/compare_tight_shaders.cpp` runs the saved scenes through Direct3D 12 with the compiled files of
`target/shader-replace`, and times both.
