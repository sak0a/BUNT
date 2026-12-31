// 191ecaed66eea3b1, compute: CS_ShadowRenderTiledCascades for NVIDIA cards. The shared program with each
// fused multiply-add as a multiply and an add: crates/jaxe-shader/src/emit/by_hash/nvidia_split_fma.rs says
// why. The shared file's one use of `mad` is its `fmad`. GPL-3.0-or-later.
float split_mad(float a, float b, float c) { precise float p = a * b; precise float r = p + c; return r; }
#define mad split_mad
#include "../191ecaed66eea3b1.compute.hlsl"
