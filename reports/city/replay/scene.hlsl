// One group emits one triangle. A unique nonzero tag identifies each ordered
// primitive. The raster harness invokes the identical mesh binary in both passes.
struct Params { uint layer, scene, frame, reverse; };
#ifdef __spirv__
[[vk::push_constant]] ConstantBuffer<Params> pc;
#else
ConstantBuffer<Params> pc : register(b0);
#endif

struct Vertex {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

[outputtopology("triangle")]
[numthreads(32, 1, 1)]
void geometry(uint i : SV_GroupIndex, out vertices Vertex vertices[3], out indices uint3 indices[1]) {
    SetMeshOutputCounts(3, 1);
    uint k = pc.layer;
    float z = float(13 - k) / 16;
    // A coplanar group. Include a layer at exactly the input depth.
    if (pc.scene == 2) z = k == 0 ? 0.875 : 0.5;
    if (pc.scene == 3) z = float(k + 2) / 16;
    if (pc.scene == 4) z = 0.875;
    if (pc.reverse) z = 1 - z;
    if (i < 3) {
        float2 uv = float2(i == 1 ? 2 : 0, i == 2 ? 2 : 0);
        float2 xy = uv * 2 - 1;
        if (pc.scene == 5) {
            // Moving triangle edges and partial quads. Dyadic coordinates.
            float2 offset = float2((k * 7) % 19, (k * 11) % 17) / 32;
            xy = uv * 0.875 - 1 + offset + float2(pc.frame, 3 * pc.frame) / 128;
        }
        vertices[i].position = float4(xy, z, 1);
        vertices[i].uv = uv * float2(1 + k, 2 + k) + float2(k, pc.frame) / 16;
    }
    if (i == 0) indices[0] = uint3(0, 1, 2);
}

bool covered(uint2 p) {
    // Separate LOD fade, quad mask and material cutout. The synthetic pattern
    // exercises the decisions, not a reconstruction of any game's shader.
    uint layer = pc.layer;
    uint q = (p.x & 1) + 2 * (p.y & 1);
    bool mask = pc.scene == 0 || (0xb7du >> ((q + layer) % 12) & 1);
    bool lod = ((13 * p.x + 7 * p.y + 3 * layer + pc.frame) % 11) >= 2;
    bool cut = ((p.x / 3 + p.y / 5 + layer) % 5) != 0;
    return mask && lod && cut;
}

uint shade(Vertex input, float2 dx, float2 dy) {
    // A visible material fingerprint, including interpolation and derivatives.
    // Keep these as integer computations for an exact CPU oracle.
    uint2 uv = uint2(abs(input.uv) * 1024 + .5);
    uint2 scale = uint2(abs(float2(dx.x, dy.y)) * 1024 + .5);
    uint v = uv.x * 17 + uv.y * 313 + scale.x * 57 + scale.y * 23 + pc.layer;
    [unroll] for (int i = 0; i < 8; ++i) {
        v ^= v >> 13;
        v *= 0x85ebca6bu;
    }
    return ((pc.layer + 1) << 24) | (v & 0x00ffffffu);
}

uint reference(Vertex input) : SV_Target {
    float2 dx = ddx_fine(input.uv), dy = ddy_fine(input.uv);
    uint result = shade(input, dx, dy);
    if (!covered(uint2(input.position.xy))) discard;
    return result;
}

uint visibility(Vertex input) : SV_Target {
    if (!covered(uint2(input.position.xy))) discard;
    return pc.layer + 1;
}

Texture2D<uint> owner : register(t0);
[earlydepthstencil]
uint resolve(Vertex input) : SV_Target {
    // Depth is read only in this pass. Compute quad-dependent values outside
    // the owner branch. Never force early writes on the coverage pass.
    float2 dx = ddx_fine(input.uv), dy = ddy_fine(input.uv);
#ifdef WRONG
    // Even repeating all three coverage tests cannot resolve equal-depth ties.
    if (!covered(uint2(input.position.xy))) discard;
#else
    [branch] if (owner.Load(int3(uint2(input.position.xy), 0)) != pc.layer + 1) {
        discard;
        return 0;
    }
#endif
    return shade(input, dx, dy);
}
