// SPDX-License-Identifier: GPL-3.0-or-later
// Base: fast-cs/191ecaed66eea3b1.compute.hlsl, BLAKE3 130b34af70eb29e2bc336233be954edee584f5c8bc84bdaa5626dc9bf49ef249
// 191ecaed66eea3b1, compute: CS_ShadowRenderTiledCascades_9945271c_Wrapped, the sun's shadow, one group per listed tile of
// 16 x 16 pixels. A tighter form of fast-cs/191ecaed66eea3b1.compute.hlsl (ported from victory-bogdy V2.4, vb-engine/shaders/
// replace, GPL-3.0-or-later; jstBRA, upstream #5603, 9e7b1c3c48; ly05010419, BOGDY #939), whose head says what the program
// does. The same bindings, and the same values in every output. What is different:
// 1. The console's old multiply (0 times anything is 0) is written so that the compilers we can run make one instruction of it
//    and not four. Where no factor can be infinite or NaN while the other is 0, and the sign of a zero ends in a compare, an
//    absolute value or a sum, it is a plain product: mul_fin, sq.
// 2. Texture samples that do not wait for each other are asked for together: the twelve of the blocker search, the four and
//    the eight of the contact march, the cascade's compares with the coloured map and the mask, the noise with the G-buffer.
//    No loop is left: every step is written out.
// 3. Work is done only where its result is used: the neighbours' depths and the normal made of them (contact offset only), the
//    mist over the sun (only where a blocker search may follow), the per-entity flags (only on surfaces turned from the sun),
//    the maps of the last cascade where the distance fade already gives full light, ray and position (only in shadow pixels).
// 4. The clear of the marks and its barrier come first, before the tile is read and not after. The marks themselves are today's.
// 5. The material's flags are bits of literals and not a table in memory; constants are read four at a time; the cascade's
//    depth scale is picked from the rows already read.

#include "view_heap_layout.hlsli"

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };   // ud[1].x table 0, .y table 1, .w Other(260)

// The lists of host view slots the tables are read through, and the bytes (0, 4, 8, 12) the raw view at
// each slot begins before the console's view.
ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);

// The immediate samplers, numbered as the translation numbers them.
SamplerState samp_0 : register(s0, space0);               // 0x0, 0x00c00000, 0x18500000, 0 (table 0 +0x2c0)
SamplerState samp_1 : register(s1, space0);               // 0x92, 0x00c00000, 0x14500000, 0
SamplerState samp_2 : register(s2, space0);               // 0x92, 0x00c00000, 0x14000000, 0
SamplerComparisonState samp_3 : register(s3, space0);     // 0x3092, 0x00c00000, 0x18500000, 0 (the compares)
SamplerState samp_4 : register(s4, space0);               // 0x1b6, 0x00c00000, 0x14000000, 0

static const uint TITLE_SLOTS_END = TITLE_LIMIT;

// What the pixels of a console wave (64 threads) tell each other before the contact march goes on: words 0..3 for path A, 4..7 for
// path B, by the thread's own number, so it does not matter which threads a wave of the card holds.
groupshared uint wave_marks[8];

// Sets of materials (bit = material number 0..31), made from the title's 27-way flag decode (0x03e0..0x05ec).
static const uint MAT_OVERLAY   = 0x20600000u;   // 21, 22, 29: the overlay's normals (flags 0x400 or 0x2000)
static const uint MAT_OVERLAY_A = 0x00600000u;   // 21, 22 of them (0x400)
static const uint MAT_SUB       = 0x101c18fcu;   // gb440.w says how much light goes through: 2..7, 11, 12, 18, 19, 20, 28
static const uint MAT_SUB_MARKS = 0x101c189cu;   // of them those that take path B where it is over 0 (all but 5 and 6)
static const uint MAT_SUB_HIGH  = 0x08000000u;   // 27: its high four bits say it
static const uint MAT_PATH_B    = 0x28600060u;   // 5, 6, 21, 22, 27, 29: path B always (flags 0x490)
static const uint MAT_ALT_DEPTH = 0x01800010u;   // 4, 23, 24 (flag 0x40)
static const uint MAT_NO_OFFSET = 0x20680000u;   // 19, 21, 22, 29 (flags 0xc20)

// 12-tap PCSS blocker search spiral (0x1db8..0x2348): (cos, sin, radius, blocker_weight).
static const float4 PCSS_TAPS[12] = {
    float4(-0.965925813f,  0.258819073f, 0.0441941731f,  0.955805838f), // 0x3f74afb1
    float4( 0.707106888f, -0.707106650f, 0.0950907245f,  0.904909253f), // 0x3f67a822
    float4(-0.258819163f,  0.965925813f, 0.1575180000f,  0.842481971f), // 0x3f57ace6
    float4(-0.258819431f, -0.965925694f, 0.2296396640f,  0.770360351f), // 0x3f453656
    float4( 0.707106769f,  0.707106829f, 0.3102931380f,  0.689706862f), // 0x3f3090a1
    float4(-0.965925694f, -0.258819491f, 0.3986558910f,  0.601344109f), // 0x3f19f1b0
    float4( 0.965926290f, -0.258817255f, 0.4941058750f,  0.505894125f), // 0x3f018247
    float4(-0.707107067f,  0.707106531f, 0.5961512920f,  0.403848708f), // 0x3ecec542
    float4( 0.258819818f, -0.965925634f, 0.7043905850f,  0.295609415f), // 0x3e975a1e
    float4( 0.258816000f,  0.965926647f, 0.8184875850f,  0.181512415f), // 0x3e39de64
    float4(-0.707105637f, -0.707107961f, 0.9381555910f,  0.061844409f), // 0x3d7d5090
    float4( 0.965925753f,  0.258819222f, 1.0631464700f, -0.063146472f), // 0xbd8152f0
};

// 12-tap PCSS penumbra annulus bounds (0x23a8..0x252c): (-ring_lo, ring_hi).
static const float2 PCSS_RINGS[12] = {
    float2(-0.00097656250f, 0.00195312488f),
    float2(-0.00195312488f, 0.00904224627f),
    float2(-0.00904224627f, 0.02481191980f),
    float2(-0.02481191980f, 0.05273437500f),
    float2(-0.05273437500f, 0.09628183390f),
    float2(-0.09628183390f, 0.15892651700f),
    float2(-0.15892651700f, 0.24414061000f),
    float2(-0.24414061000f, 0.35539636000f),
    float2(-0.35539636000f, 0.49616611000f),
    float2(-0.49616611000f, 0.66992193500f),
    float2(-0.66992193500f, 0.88013589400f),
    float2(-0.88013589400f, 1.13028038000f),
};

// ---------------------------------------------------------------------------------------------------
// Views. Every b is a multiple of 32, so (table + b) >> 5 is their quotients' sum.

uint  list_at(uint t, uint b) { return (((t == 0u ? ud[1].x : ud[1].y) >> 5u) << 2u) + (b >> 3u); }
uint  word(uint t, uint b)  { return table_lists.Load(list_at(t, b)); }
uint4 words(uint t, uint b) { return table_lists.Load4(list_at(t, b)); }
uint  view_shift(uint e)    { return view_shifts.Load(min(e, 2097151u) << 2u); }

ByteAddressBuffer heap_bab(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
Buffer<uint> heap_buffer(uint i) { Buffer<uint> r = ResourceDescriptorHeap[i]; return r; }
RWBuffer<uint> heap_rwbuffer(uint i) { RWBuffer<uint> r = ResourceDescriptorHeap[i]; return r; }
Texture2D<float4> heap_texture(uint i) { Texture2D<float4> r = ResourceDescriptorHeap[i]; return r; }
Texture2DArray<float4> heap_texture_array(uint i) { Texture2DArray<float4> r = ResourceDescriptorHeap[i]; return r; }
RWTexture2D<float4> heap_rwtexture(uint i) { RWTexture2D<float4> r = ResourceDescriptorHeap[i]; return r; }

// Bytes of a view: .x heap slot, .y where its first byte lies there. cbv: a constant view's dword (in place in the heap view
// where the top bit is set). raw: a raw view and its shift. The base text holds places at 0x7fffffc0: the engine ends the heap
// view at 0x7fff0000 (CONSTANTS_REACH), so past it both read 0. Places made from an index stay far below 2^31.
uint2 cbv(uint e) { bool placed = (e >> 31u) != 0u; return uint2(min(placed ? HEAP_VIEW_SLOT : e, NULL_SLOT), placed ? e << 4u : 0u); }
uint2 raw(uint e) { return uint2(min(e, NULL_SLOT), view_shift(e)); }
uint   u1(uint2 v, uint b) { return heap_bab(v.x).Load(v.y + b); }
float  f1(uint2 v, uint b) { return asfloat(heap_bab(v.x).Load(v.y + b)); }
float2 f2(uint2 v, uint b) { return asfloat(heap_bab(v.x).Load2(v.y + b)); }
float3 f3(uint2 v, uint b) { return asfloat(heap_bab(v.x).Load3(v.y + b)); }
float4 f4(uint2 v, uint b) { return asfloat(heap_bab(v.x).Load4(v.y + b)); }

Texture2D<float4> tex(uint e) { return heap_texture(min(e, NULL_SLOT)); }
Texture2DArray<float4> tex_array(uint e) { return heap_texture_array(min(e, NULL_SLOT)); }
RWTexture2D<float4> rwtex(uint e) { return heap_rwtexture(min(e, NULL_SLOT)); }

// ---------------------------------------------------------------------------------------------------
// Arithmetic.

float fadd(float a, float b) { precise float r = a + b; return r; }
float fsub(float a, float b) { precise float r = a - b; return r; }
float fmul(float a, float b) { precise float r = a * b; return r; }
float fneg(float a) { precise float r = -0.0f - a; return r; }
float fmad(float a, float b, float c) { precise float r = mad(a, b, c); return r; }
// 0 times anything is 0. Keep `==` and the order: this spelling becomes one v_mul_dx9_zero_f32, `!=` does not.
float mul_legacy(float a, float b) { precise float r = (b == 0.0f ? 0.0f : a) * (a == 0.0f ? 0.0f : b); return r; }
// By a constant the compilers do not fold it: today's spelling, so that half of -0 is +0 (1/x sees it).
float half_of(float a) { precise float r = a * 0.5f; return a == 0.0f ? 0.0f : r; }
// A plain product: the same where neither factor is infinite or NaN while the other is 0, but for the sign of a zero, which nothing
// behind it sees. A normal may be NaN (an overlay on an empty frame record, or an infinite detail texel), a distance infinite:
// products with those keep mul_legacy. So does the sun's way.
float mul_fin(float a, float b) { precise float r = a * b; return r; }
float sq(float a) { precise float r = a * a; return r; }   // never the wrong zero: (-0)(-0) = +0
float vmax(float a, float b) { precise float r = max(a, b); return r; }
float vmin(float a, float b) { precise float r = min(a, b); return r; }
float rcp_(float a) { precise float r = 1.0f / a; return r; }
float rsq_(float a) { precise float r = rsqrt(a); return r; }
float sqrt_(float a) { precise float r = sqrt(a); return r; }
float exp2_(float a) { precise float r = exp2(a); return r; }
float log2_(float a) { precise float r = log2(a); return r; }
float frac_pos(float a) { precise float r = frac(a); return r; }   // of a number >= 0: below 1 without a test

float sin_part(float part) { precise float r = sin(part * 6.28318548f); return abs(part) == 0.5f ? 0.0f : r; }
float cos_part(float part) { precise float r = cos(part * 6.28318548f); return abs(part) == 0.25f ? 0.0f : r; }

uint bfe_u32(uint a, uint off, uint w) { return (a >> off) & ((1u << w) - 1u); }
uint clamp_i(uint a, uint top) { return uint(max(0, min(int(a), int(top)))); }
uint mul_hi_u32(uint a, uint b) { return uint((uint64_t(a) * uint64_t(b)) >> 32u); }

// ---------------------------------------------------------------------------------------------------

// Octahedral 12-bit normal decode (0x02c0..0x03dc and 0x0a64..0x0b24). The squares' sum is at least 1/3 (the three parts' sizes
// add up to 1), so the root is finite, and no part is -0 (ox and oy are never 0, a difference of equals is +0).
float3 decode_oct_normal(float3 rgb)
{
    uint b0 = uint(fmul(255.0f, rgb.x));
    uint b1 = uint(fmul(255.0f, rgb.y));
    uint b2 = uint(fmul(255.0f, rgb.z));
    uint lo = (b1 << 8u) | b0;
    uint hi = (b2 << 16u) | lo;
    float ox = fmad(0.000488400517f, float(lo & 0xfffu), -1.0f);
    float oy = fmad(0.000488400517f, float(bfe_u32(hi, 12u, 12u)), -1.0f);
    float oz = fsub(fsub(1.0f, abs(ox)), abs(oy));
    float fold = saturate(fneg(oz));
    float ny = fadd((0.0f <= oy) ? fneg(fold) : fold, oy);
    float nx = fadd((0.0f <= ox) ? fneg(fold) : fold, ox);
    float inv_len = rsq_(fmad(oz, oz, fmad(nx, nx, sq(ny))));
    return float3(mul_fin(nx, inv_len), mul_fin(ny, inv_len), mul_fin(inv_len, oz));
}

// Normalize a 3-vector using the console's exact y^2 + x^2 + z^2 order. Two normals may blend to nothing: 0 times infinity.
float3 normalize_yxz(float x, float y, float z)
{
    float inv = rsq_(fmad(z, z, fmad(x, x, sq(y))));
    return float3(mul_legacy(inv, x), mul_legacy(inv, y), mul_legacy(inv, z));
}

// Cascade Z-edge metric adjustment (0x1474..0x1490, 0x1544..0x1560, 0x1598..0x15b4, 0x15ec..0x1608).
float cascade_edge(float3 p, bool use_z)
{
    float e = vmax(abs(p.x), abs(p.y));
    return use_z ? vmax(fmul(5.00000048f, vmax(fadd(-0.4f, abs(fadd(-0.5f, p.z))), 0.0f)), e) : e;
}

// Region A2 (0x0a10..0x0fdc): overlay, wetness and hair. Returns how much light goes through.
float overlay_normal(inout float3 norm, uint mat_bit, uint2 p, float target_w, float gb560_x, float4 gb440)
{
    int3 pix_coord = int3(p, 0);
    uint lin_idx = uint(fmad(target_w, float(p.y), float(p.x)));
    uint mask_bit = (1u << (lin_idx & 31u)) & heap_buffer(min(word(0u, 0xa0u), NULL_SLOT)).Load(lin_idx >> 5u);
    float4 gb480 = tex(word(0u, 0x480u)).Load(pix_coord);
    float4 gb740 = tex(word(0u, 0x740u)).Load(pix_coord);

    float3 ov_n = decode_oct_normal(gb480.xyz);
    float  ov_w = fsub(1.0f, gb480.w);
    float  blend_w = 0.0f;
    bool   apply_ov = bfe_u32(uint(fmul(255.0f, gb560_x)), 6u, 1u) != 0u;
    float  through = 0.0f;
    if ((mat_bit & MAT_OVERLAY_A) != 0u)
    {
        uint b740_y = uint(fmul(255.0f, gb740.y));
        uint b740_x = uint(fmul(255.0f, gb740.x));
        uint frame_idx = ((b740_y << 8u) & 0x700u) | b740_x;
        float det_mask = ((b740_y & 8u) == 0u) ? gb740.z : 0.0f;
        uint2 cb_840 = cbv(word(0u, 0x840u));

        float3 fn_base = float3(0.0f, 0.0f, 1.0f);
        float3 ft_vec  = float3(1.0f, 0.0f, 0.0f);
        float3 fb_vec  = float3(0.0f, 0.0f, 0.0f);
        float3 pert_n  = norm;
        if (frame_idx != 0x7ffu)
        {
            uint2 frames = raw(word(0u, 0x1e0u));
            float3 f0 = f3(frames, frame_idx * 32u);
            fn_base = f3(frames, frame_idx * 32u + 12u);

            float d01 = fmad(f0.z, fn_base.z, fmad(f0.x, fn_base.x, mul_legacy(f0.y, fn_base.y)));
            float tx = fmad(fn_base.x, fneg(d01), f0.x);
            float ty = fmad(fn_base.y, fneg(d01), f0.y);
            float tz = fmad(fn_base.z, fneg(d01), f0.z);
            float t_inv = rsq_(fmad(tz, tz, fmad(tx, tx, sq(ty))));
            ft_vec = float3(mul_legacy(tx, t_inv), mul_legacy(ty, t_inv), mul_legacy(tz, t_inv));

            float bx = fmad(fn_base.z, f0.y, fneg(mul_legacy(fn_base.y, f0.z)));
            float by = fmad(fn_base.x, f0.z, fneg(mul_legacy(fn_base.z, f0.x)));
            float bz = fmad(fn_base.y, f0.x, fneg(mul_legacy(fn_base.x, f0.y)));
            float b_inv = rsq_(fmad(bz, bz, fmad(bx, bx, sq(by))));
            fb_vec = float3(mul_legacy(bx, b_inv), mul_legacy(by, b_inv), mul_legacy(bz, b_inv));

            if (1.0f > gb740.z)
            {
                float2 det = f2(cb_840, 56u);                                           // how strong, how often
                float det_w = fsub(1.0f, gb740.z);
                float2 det_uv = float2(mul_legacy(det.y, gb440.y), mul_legacy(det.y, gb440.z));
                float2 det_s = tex(word(0u, 0x2c0u)).SampleLevel(samp_0, det_uv, 0.0f).xy;
                float dnx = mul_legacy(det.x, fmad(det_s.x, 2.0f, -1.0f));
                float dny = mul_legacy(det.x, fmad(det_s.y, 2.0f, -1.0f));
                float px_p = fmad(dnx, ft_vec.x, mul_legacy(dny, fb_vec.x));
                float py_p = fmad(dnx, ft_vec.y, mul_legacy(dny, fb_vec.y));
                float pz_p = fmad(dnx, ft_vec.z, mul_legacy(dny, fb_vec.z));
                float rx_p = fmad(px_p, det_w, norm.x);
                float ry_p = fmad(py_p, det_w, norm.y);
                float rz_p = fmad(pz_p, det_w, norm.z);
                float rp_inv = rsq_(fmad(rz_p, rz_p, fmad(rx_p, rx_p, sq(ry_p))));
                pert_n = float3(mul_legacy(rx_p, rp_inv), mul_legacy(ry_p, rp_inv), mul_legacy(rz_p, rp_inv));
            }
        }

        // Blend ov_n with pert_n (0x0d48..0x0d94).
        float ox_b = fmad(fsub(ov_n.x, pert_n.x), ov_w, pert_n.x);
        float oy_b = fmad(fsub(ov_n.y, pert_n.y), ov_w, pert_n.y);
        float oz_b = fmad(fsub(ov_n.z, pert_n.z), ov_w, pert_n.z);
        ov_n = normalize_yxz(ox_b, oy_b, oz_b);

        if (frame_idx != 0x7ffu && 0.0196078438f < det_mask)
        {
            float uy = fmad(gb440.z, 2.0f, -1.0f);
            float ux = fmad(gb440.y, 2.0f, -1.0f);
            float3 pk = f3(cb_840, 80u);
            float mag = sqrt_(fmad(ux, ux, sq(uy)));
            float pw = exp2_(mul_legacy(pk.z, log2_(saturate(mul_legacy(pk.x, mag)))));
            float wx = fmad(fb_vec.x, uy, mul_legacy(ft_vec.x, ux));
            float wy = fmad(fb_vec.y, uy, mul_legacy(ft_vec.y, ux));
            float wz = fmad(fb_vec.z, uy, mul_legacy(ft_vec.z, ux));
            float winv = rsq_(fmad(wz, wz, fmad(wx, wx, sq(wy))));

            float dx_b = fmad(fneg(wx), winv, fneg(fn_base.x));
            float dy_b = fmad(fneg(wy), winv, fneg(fn_base.y));
            float dz_b = fmad(fneg(wz), winv, fneg(fn_base.z));
            float bx_f = fmad(fneg(pw), mul_legacy(pk.y, dx_b), fmad(pk.y, dx_b, fn_base.x));
            float by_f = fmad(fneg(pw), mul_legacy(pk.y, dy_b), fmad(pk.y, dy_b, fn_base.y));
            float bz_f = fmad(fneg(pw), mul_legacy(pk.y, dz_b), fmad(pk.y, dz_b, fn_base.z));

            float binv = rsq_(fmad(bz_f, bz_f, fmad(bx_f, bx_f, sq(by_f))));
            float nx_m = fmad(fmad(bx_f, binv, fneg(norm.x)), det_mask, norm.x);
            float ny_m = fmad(fmad(by_f, binv, fneg(norm.y)), det_mask, norm.y);
            float nz_m = fmad(fmad(bz_f, binv, fneg(norm.z)), det_mask, norm.z);
            float ninv = rsq_(fmad(nz_m, nz_m, fmad(nx_m, nx_m, sq(ny_m))));
            norm = float3(mul_legacy(nx_m, ninv), mul_legacy(ny_m, ninv), mul_legacy(nz_m, ninv));
        }
        blend_w = ov_w;
    }
    else
    {
        if (mask_bit != 0u)
        {
            blend_w = ov_w;
            float ox_b = fmad(ov_w, fsub(ov_n.x, norm.x), norm.x);
            float oy_b = fmad(ov_w, fsub(ov_n.y, norm.y), norm.y);
            float oz_b = fmad(ov_w, fsub(ov_n.z, norm.z), norm.z);
            ov_n = normalize_yxz(ox_b, oy_b, oz_b);
        }
        else
        {
            apply_ov = false;
        }
        through = gb740.w;
    }
    if (apply_ov)
    {
        float nx_f = fmad(blend_w, fsub(ov_n.x, norm.x), norm.x);
        float ny_f = fmad(blend_w, fsub(ov_n.y, norm.y), norm.y);
        float nz_f = fmad(blend_w, fsub(ov_n.z, norm.z), norm.z);
        norm = normalize_yxz(nx_f, ny_f, nz_f);
    }
    return through;
}

// The geometry's normal from the pixel's place and two neighbours' depths (0x05ec..0x0814). Depths may be at infinity.
float3 geometry_normal(uint e_depth, uint2 view, uint2 p, float2 target, float2 inv_target, float3 pos, float proj_a, float denom)
{
    float max_x_f = fadd(target.x, -1.0f);
    float max_y_f = fadd(target.y, -1.0f);
    float px_f = float(p.x), py_f = float(p.y);
    uint  max_x_i = uint(int(max_x_f));
    uint  max_y_i = uint(int(max_y_f));
    uint dx_step = (px_f == max_x_f) ? 0xffffffffu : 1u;
    uint dy_step = (py_f == max_y_f) ? 0xffffffffu : 1u;
    Texture2D<float4> depth = tex(e_depth);
    float d_nx = depth.Load(int3(clamp_i(dx_step + p.x, max_x_i), clamp_i(p.y, max_y_i), 0)).x;
    float d_ny = depth.Load(int3(clamp_i(p.x, max_x_i), clamp_i(dy_step + p.y, max_y_i), 0)).x;

    float ndc_x0 = fmad(fmul(fadd(px_f, 0.5f), 2.0f), inv_target.x, -1.0f);
    float ndc_y0 = fmad(fneg(fmul(fadd(py_f, 0.5f), 2.0f)), inv_target.y, 1.0f);
    float ndc_x1 = fmad(fmul(float(int(dx_step)), 2.0f), inv_target.x, ndc_x0);
    float ndc_y1 = fmad(fneg(fmul(float(int(dy_step)), 2.0f)), inv_target.y, ndc_y0);

    float3 pm0 = f3(view, 16u), pm1 = f3(view, 28u), pm2 = f3(view, 40u);
    float z_nx = mul_legacy(proj_a, rcp_(fsub(denom, abs(d_nx))));
    float ex_x = fmad(fmad(pm0.x, ndc_x1, fmad(pm0.y, ndc_y0, pm0.z)), z_nx, fneg(pos.x));
    float ex_y = fmad(fmad(pm1.x, ndc_x1, fmad(pm1.y, ndc_y0, pm1.z)), z_nx, fneg(pos.y));
    float ex_z = fmad(fmad(pm2.x, ndc_x1, fmad(ndc_y0, pm2.y, pm2.z)), z_nx, fneg(pos.z));

    float z_ny = mul_legacy(proj_a, rcp_(fsub(denom, abs(d_ny))));
    float ey_x = fmad(fmad(pm0.x, ndc_x0, fmad(pm0.y, ndc_y1, pm0.z)), z_ny, fneg(pos.x));
    float ey_y = fmad(fmad(pm1.x, ndc_x0, fmad(pm1.y, ndc_y1, pm1.z)), z_ny, fneg(pos.y));
    float ey_z = fmad(fmad(pm2.x, ndc_x0, fmad(ndc_y1, pm2.y, pm2.z)), z_ny, fneg(pos.z));

    float cx = fmad(ey_y, ex_z, fneg(mul_legacy(ey_z, ex_y)));
    float cy = fmad(ey_z, ex_x, fneg(mul_legacy(ey_x, ex_z)));
    float cz = fmad(ey_x, ex_y, fneg(mul_legacy(ey_y, ex_x)));

    float c_inv = mul_fin(rsq_(fmad(cz, cz, fmad(cx, cx, sq(cy)))), dx_step != dy_step ? -1.0f : 1.0f);
    float gx = mul_legacy(c_inv, cx);
    float gy = mul_legacy(c_inv, cy);
    float gz = mul_legacy(c_inv, cz);
    float g_inv = rsq_(fmad(gz, gz, fmad(gx, gx, sq(gy))));
    return float3(mul_legacy(gx, g_inv), mul_legacy(gy, g_inv), mul_legacy(gz, g_inv));
}

// What the mist between the sun and the place takes (0x17dc..0x1b1c); soft_att: what the clouds took.
float mist_shadow(float soft_att, float3 world_pos, uint2 cb_e0, uint2 cb_100, float s70)
{
    uint2 cb_860 = cbv(word(0u, 0x860u));
    float3 cam_o = f3(cb_100, 192u);
    float4 top   = f4(cb_860, 1856u);
    uint   flags = u1(cb_860, 1852u);
    float  rel_z = fsub(world_pos.z, cam_o.z);
    if (((flags & 3u) != 0u) && (top.w > rel_z))
    {
        float3 col_a0 = f3(cb_860, 1840u);
        float3 col_a = col_a0;
        float3 col_b = top.xyz;
        if ((flags & 8u) != 0u)
        {
            float dx_w = fsub(world_pos.x, cam_o.x);
            float dy_w = fsub(world_pos.y, cam_o.y);
            uint2 cb_8a0 = cbv(word(0u, 0x8a0u));
            float4 lo = f4(cb_8a0, 0u), hi = f4(cb_8a0, 16u);

            float bx_c = saturate(mul_legacy(abs(fsub(fmad(-0.5f, hi.z, dx_w), hi.x)), rcp_(half_of(hi.z))));
            float by_c = saturate(mul_legacy(abs(fsub(fmad(-0.5f, hi.w, dy_w), hi.y)), rcp_(half_of(hi.w))));
            float bf = saturate(fmul(5.00000048f, fadd(-0.8f, vmax(bx_c, by_c))));
            bf = mul_fin(sq(bf), fadd(fmul(-2.0f, bf), 3.0f));

            float2 uv_hi = float2(mul_legacy(fsub(dx_w, hi.x), rcp_(hi.z)), fmad(fneg(fsub(dy_w, hi.y)), rcp_(hi.w), 1.0f));
            float2 uv_lo = float2(mul_legacy(fsub(dx_w, lo.x), rcp_(lo.z)), fmad(fneg(fsub(dy_w, lo.y)), rcp_(lo.w), 1.0f));

            float4 t4c0 = tex(word(0u, 0x4c0u)).SampleLevel(samp_1, uv_hi, 0.0f);
            float4 t380 = tex(word(0u, 0x380u)).SampleLevel(samp_1, uv_lo, 0.0f);
            float4 t720 = tex(word(0u, 0x720u)).SampleLevel(samp_1, uv_hi, 0.0f);
            float4 t340 = tex(word(0u, 0x340u)).SampleLevel(samp_1, uv_lo, 0.0f);
            float4 b0 = float4(fmad(bf, fsub(t380.x, t4c0.x), t4c0.x), fmad(bf, fsub(t380.y, t4c0.y), t4c0.y),
                               fmad(bf, fsub(t380.z, t4c0.z), t4c0.z), fmad(bf, fsub(t380.w, t4c0.w), t4c0.w));
            float4 b1 = float4(fmad(bf, fsub(t340.x, t720.x), t720.x), fmad(bf, fsub(t340.y, t720.y), t720.y),
                               fmad(bf, fsub(t340.z, t720.z), t720.z), fmad(bf, fsub(t340.w, t720.w), t720.w));
            col_a = float3(mul_legacy(b0.x, b0.w), mul_legacy(b0.y, b0.w), mul_legacy(b0.z, b0.w));
            col_b = float3(mul_legacy(b1.x, b1.w), mul_legacy(b1.y, b1.w), mul_legacy(b1.z, b1.w));
        }
        if ((flags & 0x28u) == 0x28u)
        {
            col_a = float3(mul_legacy(col_a0.x, col_a.x), mul_legacy(col_a0.y, col_a.y), mul_legacy(col_a0.z, col_a.z));
            col_b = float3(mul_legacy(top.x, col_b.x), mul_legacy(top.y, col_b.y), mul_legacy(top.z, col_b.z));
        }
        if ((flags & 0x10u) != 0u)
        {
            float4 to_a = f4(cb_860, 1792u);
            float3 to_b = f3(cb_860, 1808u);
            col_a = float3(fmad(to_a.w, fsub(to_a.x, col_a.x), col_a.x), fmad(to_a.w, fsub(to_a.y, col_a.y), col_a.y),
                           fmad(to_a.w, fsub(to_a.z, col_a.z), col_a.z));
            col_b = float3(fmad(to_a.w, fsub(to_b.x, col_b.x), col_b.x), fmad(to_a.w, fsub(to_b.y, col_b.y), col_b.y),
                           fmad(to_a.w, fsub(to_b.z, col_b.z), col_b.z));
        }
        float sum_c = fadd(fadd(vmax(col_b.y, col_a.y), vmax(col_b.x, col_a.x)), vmax(col_b.z, col_a.z));
        float path_d = vmax(mul_legacy(fsub(top.w, rel_z), rcp_(vmax(0.0001f, fneg(s70)))), 0.0f);
        float ext_k = f1(cb_e0, 76u);
        float att = fsub(1.0f, exp2_(mul_legacy(ext_k, mul_legacy(fmul(-1.442695f, sum_c), path_d))));
        soft_att = vmax(soft_att, att);
    }
    return soft_att;
}

// Everything that repeats is written out: DXC left one of these loops, with an array on the stack, where it was told to unroll.
#define FOUR(X)   X(0) X(1) X(2) X(3)
#define EIGHT(X)  FOUR(X) X(4) X(5) X(6) X(7)
#define TWELVE(X) EIGHT(X) X(8) X(9) X(10) X(11)

// The blocker search. TAP_DEPTH asks for a tap's depth, TAP_TEST adds its weight where it is in front, TAP_RING lets the light of
// its ring through where it is not.
float2 tap_uv(float4 tap, float2 sm, float sx, float sy, float tx, float ty)
{
    float dx = fmad(tap.y, sy, fmul(tap.x, sx));
    float dy = fmad(tap.y, tx, fneg(fmul(tap.x, ty)));
    return float2(fmad(tap.z, dx, sm.x), fmad(tap.z, dy, sm.y));
}
#define TAP_DEPTH(k) float d##k = shadow_map.SampleLevel(samp_2, tap_uv(PCSS_TAPS[k], float2(sm_u, sm_v), sx, sy, tx, ty), 0.0f).x;
#define TAP_TEST(k)  bool hit##k = fmad(fneg(PCSS_TAPS[k].z), dz_scale, sm_z) > d##k; wt = hit##k ? PCSS_TAPS[k].w : 0.0f; \
                     sum_wd = k == 0 ? mul_legacy(wt, d##k) : fmad(wt, d##k, sum_wd); sum_w = k == 0 ? wt : fadd(sum_w, wt);
#define TAP_RING(k)  acc_lit = fadd(acc_lit, hit##k ? 0.0f : saturate(fadd(PCSS_RINGS[k].x, vmin(PCSS_RINGS[k].y, pen_r2))));

// The contact march: NEXT_* goes a step on, STEP_DEPTH asks for the depth there. STEP_SLAB and STEP_BALL take away from acc what a
// hit darkens: a depth in front of the ray and not too far, or one within a thickness that grows. The depth's sign says another kind
// of surface (.x of keep and bias); keep: 1 less how dark.
#define NEXT_UV      uv = float2(fadd(uv.x, d_uv.x), fadd(uv.y, d_uv.y)); d_uv = float2(fmul(d_uv.x, cs_scale), fmul(d_uv.y, cs_scale));
#define NEXT_Z       pos_z = fadd(pos_z, step_z); step_z = fmul(step_z, cs_scale);
#define STEP_DEPTH(k) float sd##k = far_depth.SampleLevel(samp_4, float2(fmad(d_uv.x, cs_jitter, uv.x), fmad(d_uv.y, cs_jitter, uv.y)), 0.0f).x;
float step_slab(float acc, float samp, float ray_z, float k_one, float2 keep, float2 bias)
{
    bool  other = 0.0f > samp;
    float depth = asfloat(0x7fffffffu & asuint(samp));
    bool  hit = (fsub(k_one, ray_z) < mul_fin(other ? bias.x : bias.y, fsub(k_one, depth))) && !(depth < ray_z);
    return hit ? mul_fin(acc, other ? keep.x : keep.y) : acc;
}
float step_ball(float acc, float samp, float ray_z, float step_t, float thick, float2 keep)
{
    float depth = asfloat(0x7fffffffu & asuint(samp));
    bool  hit = abs(fsub(fmad(thick, step_t, ray_z), depth)) < mul_fin(thick, step_t);
    return hit ? mul_fin(acc, 0.0f > samp ? keep.x : keep.y) : acc;
}
#define STEP_SLAB(k) acc = step_slab(acc, sd##k, fmad(step_z, cs_jitter, pos_z), k_one, cs_keep, cs_bias);
#define STEP_BALL(k) acc = step_ball(acc, sd##k, fmad(step_z, cs_jitter, pos_z), step_t, cs_thick, cs_keep);
#define GO_UV(k)     NEXT_UV STEP_DEPTH(k)
#define GO_SLAB(k)   NEXT_Z STEP_SLAB(k)
#define GO_BALL(k)   NEXT_Z step_t = fmul(step_t, cs_scale); STEP_BALL(k)

// The cloud and terrain shadow (0x1100..0x124c) from its sample.
float cloud_light(float3 cl_s, float cl_z, float edge_fade, float2 cl_p)
{
    float cl_d = vmin(cl_s.z, vmax(fmad(cl_s.y, cl_z, fneg(cl_s.x)), 0.0f));
    float cl_vis = saturate(fadd(exp2_(fmul(-1.442695f, cl_d)), cl_p.y));
    return fmad(fsub(cl_p.x, cl_vis), edge_fade, cl_vis);
}

[WaveSize(32)]
[numthreads(256, 1, 1)]
void main(uint3 group_id : SV_GroupID, uint gi : SV_GroupIndex)
{
    // The marks are cleared before any wave can set one.
    if (gi < 8u)
        wave_marks[gi] = 0u;
    GroupMemoryBarrierWithGroupSync();

    uint4 w_0_780 = words(0u, 0x780u);                // .x the tile list, .z and .w the targets
    uint2 view   = raw(word(1u, 0x80u));
    uint2 cb_120 = cbv(word(1u, 0x120u));
    uint  tiles  = min(w_0_780.x, NULL_SLOT);

    // ---- 0x00-0x110: Tile metadata ----
    uint tile_x, tile_y, tile_flags;
    {
        uint k = (u1(cbv(word(1u, 0xc0u)), 0u) & 31u) << 3u;
        uint at = u1(raw(word(1u, 0x20u)), k) + group_id.x + ud[1].w;
        uint tile = WaveReadLaneFirst(heap_rwbuffer(tiles)[min(at, 134217727u)]);
        tile_x = (tile & 0xffu) << 4u;
        tile_y = ((tile >> 8u) & 0xffu) << 4u;
        tile_flags = tile >> 16u;
    }

    // Target dimensions and pixel coordinates (0x00fc..0x013c).
    float4 size = f4(view, 68u);                      // width, height, 1 / width, 1 / height
    uint2  p = uint2(tile_x + (gi & 15u), tile_y + (gi >> 4u));
    float  px_f = float(p.x), py_f = float(p.y);
    bool   in_bounds = (size.x > px_f) && (size.y > py_f);

    uint cs_flags_base = u1(cb_120, 252u);
    bool mode1 = (cs_flags_base & 0x20u) != 0u;       // the march goes on only where a far sample met the other kind of surface
    bool slab = (cs_flags_base & 0x200u) == 0u;       // how a step of it tells a hit

    float  out_v8 = 0.0f;
    float3 out_rgb = float3(0.0f, 0.0f, 0.0f);
    bool   in_shadow_pass = false, used_pcss = false, contact = false, path_b = false, far_hit = false;

    // The contact march's state after its first four steps.
    float  cs_acc = 1.0f, cs_scale = 0.0f, cs_jitter = 0.0f, cs_thick = 0.0f, cs_z = 0.0f, cs_front = 0.0f, cs_far = 0.0f;
    float3 cs_pos = float3(0.0f, 0.0f, 0.0f);
    float4 cs_step = float4(0.0f, 0.0f, 0.0f, 0.0f);
    float2 cs_keep = float2(0.0f, 0.0f), cs_bias = float2(0.0f, 0.0f);

    if (in_bounds)
    {
        // ---- G-buffer loads (0x0158..0x03dc) ----
        int3  pix_coord = int3(p, 0);
        uint  e_0_540 = word(0u, 0x540u);
        uint2 w_0_420 = words(0u, 0x420u).xy;         // .x the coloured map's depth, .y gb440
        float4 gb680 = tex(word(0u, 0x680u)).Load(pix_coord);
        float  gb3c0_w = tex(word(0u, 0x3c0u)).Load(pix_coord).w;
        float4 gb560 = tex(word(0u, 0x560u)).Load(pix_coord);
        uint   stencil_y = asuint(tex(word(0u, 0x320u)).Load(pix_coord).y);
        float4 gb440 = tex(w_0_420.y).Load(pix_coord);
        float  depth_abs = asfloat(0x7fffffffu & asuint(tex(e_0_540).Load(pix_coord).x));
        float  bn_raw = tex_array(word(0u, 0x5e0u)).Load(int4(p.x & 63u, p.y & 63u, 0, 0)).x;
        float3 light_dir = f3(raw(word(1u, 0u)), 272u);

        uint stencil_lo = stencil_y & 7u;
        if (stencil_lo != 7u)
        {
            float3 norm = decode_oct_normal(gb680.yzw);
            uint   mat_id = uint(fmul(255.0f, gb3c0_w)) & 0x1fu;
            uint   mat_bit = 1u << mat_id;
            bool   overlay = (mat_bit & MAT_OVERLAY) != 0u;

            // ---- Material-flag tweaks & overlay/decal normal decode (0x0814..0x0fe0) ----
            // has_sub: light goes through the surface. It sends some materials down path B.
            bool has_sub = (0.0f < gb440.w) && (mat_bit & MAT_SUB) != 0u;
            path_b = (mat_bit & MAT_PATH_B) != 0u || ((0.0f < gb440.w) && (mat_bit & MAT_SUB_MARKS) != 0u);
            if ((mat_bit & MAT_SUB_HIGH) != 0u)
                has_sub = (uint(fmul(255.0f, gb440.w)) & 0xf0u) != 0u;
            if (overlay)
                has_sub = 0.0f < overlay_normal(norm, mat_bit, p, size.x, gb560.x, gb440);

            // ---- Shadow evaluation (0x0fe0..0x7d74 unified across Path A & Path B) ----
            in_shadow_pass = path_b;
            if (!path_b)
            {
                float ndotl = fmad(fneg(norm.z), light_dir.z, fmad(norm.x, fneg(light_dir.x), fneg(mul_legacy(light_dir.y, norm.y))));
                in_shadow_pass = (0.0f <= fadd(0.01f, ndotl));
            }

            if (in_shadow_pass)
            {
                uint2  cb_e0 = cbv(word(1u, 0xe0u));
                uint2  cb_100 = cbv(word(1u, 0x100u));
                uint2  cb_140 = raw(word(0u, 0x140u));

                float2 proj = f2(view, 8u);
                float  denom = fadd(proj.y, 1.0f);
                float  lin_z = mul_legacy(proj.x, rcp_(fsub(denom, depth_abs)));

                // View ray.
                float4 m16 = f4(cb_120, 0u), m20 = f4(cb_120, 16u);
                float3 s_cam = f3(cb_120, 32u);
                float4 cam = f4(cb_120, 48u);         // the camera's place, and one less than the depth's far end
                float2 jit = f2(cb_120, 64u);
                float uv_x = mul_fin(size.z, fadd(0.5f, px_f));
                float uv_y = mul_fin(size.w, fadd(0.5f, py_f));
                float rx = mul_fin(m16.w, fadd(jit.x, fmad(uv_x, 2.0f, -1.0f)));
                float ry = mul_fin(m20.w, fadd(jit.y, fmad(uv_y, -2.0f, 1.0f)));
                float ray_x = fsub(fmad(m20.x, ry, mul_fin(m16.x, rx)), s_cam.x);
                float ray_y = fsub(fmad(m20.y, ry, mul_fin(m16.y, rx)), s_cam.y);
                float ray_z = fsub(fmad(m20.z, ry, mul_fin(m16.z, rx)), s_cam.z);

                // Alternate depth for roughness == 0 && (mat_flags & 0x40) (0x1084..0x10fc).
                float z_eval = lin_z;
                if ((mat_bit & MAT_ALT_DEPTH) != 0u && (0.0f == fsub(1.0f, gb680.x)))
                    z_eval = mul_legacy(proj.x, rcp_(fsub(denom, tex(word(0u, 0x4a0u)).Load(pix_coord).x)));
                float3 world_pos = float3(fmad(z_eval, ray_x, cam.x), fmad(z_eval, ray_y, cam.y), fmad(z_eval, ray_z, cam.z));

                // ---- Cloud / terrain macro shadow (0x1100..0x124c) ---- asked for here, waited for where it is used.
                bool  cloudy = (tile_flags & 0x8u) != 0u;
                float3 cl_s = float3(0.0f, 0.0f, 0.0f);
                float cl_z = 0.0f, edge_fade = 1.0f;
                float2 cl_p = float2(0.0f, 0.0f);
                if (cloudy)
                {
                    cl_p = f2(raw(word(0u, 0x120u)), 580u);
                    float4 cm0 = f4(cb_e0, 528u), cm1 = f4(cb_e0, 544u), cm2 = f4(cb_e0, 560u);
                    float cl_u = fadd(cm0.w, fmad(cm0.z, world_pos.z, fmad(cm0.y, world_pos.y, mul_legacy(cm0.x, world_pos.x))));
                    float cl_v = fadd(cm1.w, fmad(cm1.z, world_pos.z, fmad(cm1.y, world_pos.y, mul_legacy(cm1.x, world_pos.x))));
                    cl_z = fadd(cm2.w, fmad(cm2.z, world_pos.z, fmad(cm2.y, world_pos.y, mul_legacy(cm2.x, world_pos.x))));
                    float au = abs(fmad(cl_u, 2.0f, -1.0f));
                    float av = abs(fmad(cl_v, 2.0f, -1.0f));
                    if (au <= 1.0f && av <= 1.0f)
                    {
                        edge_fade = saturate(fmul(10.0f, fadd(-0.9f, vmax(au, av))));
                        cl_s = tex(word(0u, 0x4e0u)).SampleLevel(samp_1, float2(cl_u, cl_v), 1.0f).xyz;
                    }
                }

                // ---- Blue noise (0x1250..0x1390) ---- jitter is in [0, 1), so it is its own part of a turn.
                uint  frame_id = u1(cb_140, 1520u);
                float jitter = frac_pos(fmad(0.618034f, float(frame_id & 0x3fu), bn_raw));
                float ndotl_pos = fmad(light_dir.z, norm.z, fmad(light_dir.x, norm.x, mul_legacy(light_dir.y, norm.y)));
                bool  turned = (0.0f < ndotl_pos);    // from the sun

                // ---- Cascade shadow map evaluation (0x1380..0x2654) ----
                float cascade_fade = 0.0f;
                float csm_vis = 0.0f;
                out_rgb = float3(1.0f, 1.0f, 1.0f);
                if (u1(cb_e0, 60u) != 0u)
                {
                    float4 l8 = f4(cb_e0, 0u), l12 = f4(cb_e0, 16u), s68 = f4(cb_e0, 32u);
                    float3 lray = float3(
                        fmad(s68.x, ray_z, fmad(l12.x, ray_y, mul_fin(l8.x, ray_x))),
                        fmad(s68.y, ray_z, fmad(l12.y, ray_y, mul_fin(l8.y, ray_x))),
                        fmad(s68.z, ray_z, fmad(l12.z, ray_y, mul_fin(l8.z, ray_x))));
                    float3 lpos = float3(mul_legacy(z_eval, lray.x), mul_legacy(z_eval, lray.y), mul_legacy(z_eval, lray.z));

                    float4 pen_a = f4(cb_e0, 80u), pen_radius = f4(cb_e0, 96u);
                    float4 taps = f4(cb_e0, 336u);    // .z and .w: a texel of the map
                    float4 sc0 = f4(cb_e0, 144u), sc1 = f4(cb_e0, 160u), sc2 = f4(cb_e0, 176u), sc3 = f4(cb_e0, 192u);
                    float4 of0 = f4(cb_e0, 208u), of1 = f4(cb_e0, 224u), of2 = f4(cb_e0, 240u), of3 = f4(cb_e0, 256u);
                    bool   use_z_metric = (u1(cb_e0, 452u) != 0u);

                    // Cascade 0..3 projected coords and containment metrics (0x1450..0x160c).
                    float3 c0_p = float3(fmad(sc0.x, lpos.x, of0.x), fmad(sc0.y, lpos.y, of0.y), fmad(sc0.z, lpos.z, of0.z));
                    float3 c1_p = float3(fmad(sc1.x, lpos.x, of1.x), fmad(sc1.y, lpos.y, of1.y), fmad(sc1.z, lpos.z, of1.z));
                    float3 c2_p = float3(fmad(sc2.x, lpos.x, of2.x), fmad(sc2.y, lpos.y, of2.y), fmad(sc2.z, lpos.z, of2.z));
                    float3 c3_p = float3(fmad(sc3.x, lpos.x, of3.x), fmad(sc3.y, lpos.y, of3.y), fmad(sc3.z, lpos.z, of3.z));
                    float c0_m = cascade_edge(c0_p, use_z_metric);
                    float c1_m = cascade_edge(c1_p, use_z_metric);
                    float c2_m = cascade_edge(c2_p, use_z_metric);
                    float c3_m = cascade_edge(c3_p, use_z_metric);

                    float thr_base = fmad(fneg(s68.w), jitter, 0.5f);
                    bool is_c0 = c0_m < fmad(pen_radius.x, fneg(taps.z), thr_base);
                    if (is_c0 && u1(cb_140, 1324u) != 0x3f800000u)
                    {
                        uint bit_idx = uint(size.x) * p.y + p.x;
                        is_c0 = (u1(raw(word(0u, 0x220u)), (bit_idx >> 5u) << 2u) & (1u << (bit_idx & 31u))) != 0u;
                    }
                    bool is_c1 = !is_c0 && c1_m < fmad(pen_radius.y, fneg(taps.z), thr_base);
                    bool is_c2 = !is_c0 && !is_c1 && c2_m < fmad(pen_radius.z, fneg(taps.z), thr_base);
                    bool is_c3 = !(is_c0 || is_c1 || is_c2);

                    // ---- Cascade distance fade (0x25b4..0x2644) ----
                    cascade_fade = 1.0f;
                    float fade_add = 0.0f;
                    uint2 fade = asuint(f2(cb_e0, 136u));
                    if (fade.x != 0u)
                    {
                        float min_m = vmin(1.0f, vmin(vmin(c0_m, c1_m), c2_m));
                        if (int(asfloat(fade.y)) != 3)
                            min_m = vmin(min_m, c3_m);
                        float f_k = asfloat(0x41855556u);
                        cascade_fade = saturate(fmad(min_m, f_k, -6.0f));
                        fade_add = sq(saturate(fmad(min_m, f_k, -7.0f)));
                    }

                    // Per-entity flags (0x12f0..0x1390): both of them only change pixels turned from the sun.
                    bool ent_dim = false, ent_off = false;
                    if (turned && has_sub && (stencil_lo == 0u))
                    {
                        uint entity = (uint(fmul(255.0f, gb560.w)) << 8u) | uint(fmul(255.0f, gb560.z));
                        uint e_idx = u1(raw(word(0u, 0x260u)), entity * 48u + 12u) >> 16u;
                        uint e_w = u1(raw(word(0u, 0x60u)), e_idx * 32u + 24u);
                        ent_dim = (e_w & 0x100000u) != 0u;
                        ent_off = is_c0 && (e_w & 0x300000u) == 0x200000u;
                    }

                    // Past the last cascade the fade alone gives 1 in every output, whatever the maps say (they hold no
                    // negative numbers), and the last cascade never searches for blockers.
                    csm_vis = 1.0f;
                    if (!(is_c3 && fade_add >= 1.0f))
                    {
                        // Slope-based receiver bias (0x139c..0x1408).
                        float s88_slope = f1(cb_140, 308u);
                        float half_slope = mul_fin(s88_slope, 0.5f);
                        float rough_bias = overlay ? 0.0f : mul_fin(s88_slope, mul_fin(
                            fmad(gb560.x, asfloat(0x40b84a12u), -2.879521f), abs(fmad(gb560.x, 2.0f, -1.0f))));
                        float ndotv = fmad(fneg(norm.z), ray_z, fmad(norm.x, fneg(ray_x), fneg(mul_fin(norm.y, ray_y))));
                        float cl_bias = vmax(vmin(mul_legacy(ndotv, rough_bias), abs(half_slope)), -abs(half_slope));
                        float base_bias = (mat_id != 6u) ? fmul(vmin(abs(rough_bias), half_slope), 0.5f) : 0.0f;
                        float recv_bias = fmad(1.5f, abs(cl_bias), base_bias);

                        // The cascade's numbers (0x161c..0x17e8).
                        float4 pen_z = f4(cb_e0, 112u), b_lo4 = f4(cb_e0, 272u), b_hi4 = f4(cb_e0, 288u), b_mx4 = f4(cb_e0, 304u);
                        float3 sel_p = c3_p;
                        float cas_f = 3.0f, cas_z_scale = sc3.z, b_lo = b_lo4.w, b_hi = b_hi4.w, b_mx = b_mx4.w, pen_r = pen_radius.w, pen_z_s = pen_z.w;
                        if (is_c2) { sel_p = c2_p; cas_f = 2.0f; cas_z_scale = sc2.z; b_lo = b_lo4.z; b_hi = b_hi4.z; b_mx = b_mx4.z; pen_r = pen_radius.z; pen_z_s = pen_z.z; }
                        if (is_c1) { sel_p = c1_p; cas_f = 1.0f; cas_z_scale = sc1.z; b_lo = b_lo4.y; b_hi = b_hi4.y; b_mx = b_mx4.y; pen_r = pen_radius.y; pen_z_s = pen_z.y; }
                        if (is_c0) { sel_p = c0_p; cas_f = 0.0f; cas_z_scale = sc0.z; b_lo = b_lo4.x; b_hi = b_hi4.x; b_mx = b_mx4.x; pen_r = pen_radius.x; pen_z_s = pen_z.x; }

                        float sm_u = fadd(0.5f, sel_p.x);
                        float sm_v = fmul(0.25f, fadd(fadd(0.5f, cas_f), sel_p.y));
                        float dist_w = saturate(fmul(-0.05f, fadd(-35.0f, z_eval)));
                        float inv_cas_scale = rcp_(fmad(fadd(cas_f, cas_f), dist_w, 1.0f));
                        float slope_bias = vmin(fmad(mul_legacy(saturate(fadd(ndotl_pos, 1.0f)), rcp_(taps.x)), b_hi, b_lo), b_mx);
                        float sm_z = fmad(fneg(mul_fin(inv_cas_scale, recv_bias)), cas_z_scale, sel_p.z);
                        float bias_mul = jitter;
                        float extra_bias = b_lo;
                        if (ent_off)
                        {
                            float k_ang = fmad(7.0f, fsub(1.0f, abs(ndotl_pos)), 2.0f);
                            bias_mul = fadd(k_ang, jitter);
                            extra_bias = mul_legacy(k_ang, b_lo);
                        }
                        sm_z = fmad(fneg(slope_bias), bias_mul, fsub(sm_z, extra_bias));

                        // ---- 3-tap hardware PCF compare (0x1cb0..0x1d60), with the coloured map and the mask ----
                        float part = fsub(jitter, round(jitter));
                        float j_sin = sin_part(part);
                        float j_cos = cos_part(part);
                        Texture2D<float4> shadow_map = tex(word(0u, 0x360u));
                        float cmp0 = shadow_map.SampleCmpLevelZero(samp_3,
                            float2(fmad(taps.z, fadd(j_sin, j_sin), sm_u), fmad(taps.w, fmul(0.5f, j_cos), sm_v)), sm_z);
                        float cmp1 = shadow_map.SampleCmpLevelZero(samp_3,
                            float2(fmad(taps.z, fneg(j_cos), sm_u), fmad(taps.w, fmul(0.25f, j_sin), sm_v)), sm_z);
                        float cmp2 = shadow_map.SampleCmpLevelZero(samp_3,
                            float2(fmad(taps.z, fmul(0.5f, j_sin), sm_u), fmad(taps.w, fmul(-0.125f, j_cos), sm_v)), sm_z);
                        float col_sm_d = tex(w_0_420.x).SampleLevel(samp_2, float2(sm_u, sm_v), 0.0f).x;
                        float pen_mask = 1.0f;
                        if (!is_c3 && (stencil_y & 8u) == 0u)
                            pen_mask = tex(word(0u, 0x760u)).Load(pix_coord).x;

                        float cmp_sum = fadd(fadd(cmp0, cmp1), cmp2);
                        float sm_vis = fmul(0.333333343f, cmp_sum);

                        // ---- Colored shadow tint (0x2568..0x25b4) ----
                        float3 tint = float3(1.0f, 1.0f, 1.0f);
                        if (col_sm_d < sm_z)
                            tint = tex(word(0u, 0x3e0u)).SampleLevel(samp_1, float2(sm_u, sm_v), 0.0f).xyz;

                        // ---- Penumbra radius & coarse-shadow early skip (0x1b08..0x1ca4) ----
                        float pcss_blend = 0.0f;
                        if (0.0f < pen_mask)
                        {
                            pen_r = mul_fin(fmad(fadd(pen_a.z, -1.0f), pen_mask, 1.0f), pen_r);
                            pcss_blend = pen_mask;
                        }
                        bool search = !is_c3 && !(2.0f > pen_r);
                        bool has_coarse_sm = (u1(cb_120, 292u) != 0u);
                        float coarse_dz = 0.0f;
                        if (has_coarse_sm && search)
                        {
                            float2 coarse_d = tex(word(0u, 0x520u)).SampleLevel(samp_2, float2(sm_u, sm_v), 0.0f).xy;
                            coarse_dz = fsub(sm_z, coarse_d.x);
                            // All blocked, or nothing in front that could count with the widest sun (the mist only widens it).
                            bool widens = pen_a.x >= 0.0f && pen_a.y >= 0.0f && pen_z_s >= 0.0f;
                            search = !(sm_z > fmad(0.5f, cas_z_scale, coarse_d.y)) && !(widens && coarse_dz * (pen_z_s * (pen_a.x + pen_a.y)) < 1.99f);
                        }
                        if (search)
                        {
                            float soft_att = saturate(fmul(1.33333337f, fsub(1.0f, cloudy ? cloud_light(cl_s, cl_z, edge_fade, cl_p) : 1.0f)));
                            soft_att = mist_shadow(soft_att, world_pos, cb_e0, cb_100, s68.z);
                            float pcss_scale = fmad(pen_a.y, saturate(soft_att), pen_a.x);
                            float pcss_z_mul = mul_fin(pcss_scale, pen_z_s);
                            if (!has_coarse_sm || 2.0f < mul_fin(coarse_dz, pcss_z_mul))
                            {
                                // ---- 12-tap PCSS blocker search + penumbra rings (0x1d64..0x2564) ----
                                used_pcss = true;
                                float pcss_out = 0.0f;
                                if (!turned || (0.0001f <= sm_vis))
                                {
                                    float pcss_vscale = fmul(0.25f, taps.w);
                                    float r_scale = fmul(fmad(pcss_blend, 0.5f, 0.5f), 2.0f);
                                    float sc_sin = mul_fin(pen_r, j_sin);
                                    float sc_cos = mul_fin(pen_r, j_cos);
                                    float dz_scale = mul_fin(mul_fin(pen_r, r_scale), b_lo);
                                    float sx = mul_fin(taps.z, sc_sin);
                                    float sy = mul_fin(taps.z, sc_cos);
                                    float tx = mul_fin(sc_sin, pcss_vscale);
                                    float ty = mul_fin(sc_cos, pcss_vscale);

                                    TWELVE(TAP_DEPTH)
                                    float sum_wd, sum_w, wt;
                                    TWELVE(TAP_TEST)

                                    float avg_z = fmad(rcp_(vmax(0.000010f, sum_w)), fneg(sum_wd), sm_z);
                                    float pen = ((0.0f < sum_w) || (0.0f > sum_w)) ? mul_fin(avg_z, pcss_z_mul) : 0.0f;
                                    pen = vmax(0.031250f, saturate(mul_fin(pen, rcp_(pen_r))));
                                    float pen_r2 = sq(pen);
                                    float blend_k = mul_fin(saturate(fmul(3.0f, pen)), pcss_blend);
                                    float acc_lit = turned ? asfloat(0x3a800000u) : fmul(0.000325520843f, cmp_sum);

                                    // At the smallest radius every ring is 0 (0.03125 squared ends before the second and
                                    // where the first begins), so also where no tap is blocked; where all are, none counts.
                                    if (pen > 0.031250f && !(hit0 && hit1 && hit2 && hit3 && hit4 && hit5 && hit6 && hit7 && hit8 && hit9 && hit10 && hit11))
                                    {
                                        TWELVE(TAP_RING)
                                    }

                                    float vis = mul_fin(acc_lit, rcp_(pen_r2));
                                    if (turned)
                                        vis = mul_fin(vis, sm_vis);
                                    float vis2 = sq(vis);
                                    float sm_v2 = fmad(vis, -2.0f, 3.0f);
                                    pcss_out = fmad(blend_k, fmad(vis2, sm_v2, fneg(vis2)), vis2);
                                }
                                sm_vis = pcss_out;
                            }
                        }

                        float vis_f = saturate(fadd(fade_add, sm_vis));
                        float vis_s = saturate(fadd(fade_add, 1.0f));
                        out_rgb = float3(saturate(fadd(fade_add, tint.x)), saturate(fadd(fade_add, tint.y)), saturate(fadd(fade_add, tint.z)));
                        csm_vis = mul_fin(vis_s, vis_f);
                    }

                    // Per-entity smoothstep modulation (0x2664..0x26b4).
                    if (ent_dim)
                    {
                        float t_s = saturate(fmul(5.0f, ndotl_pos));
                        float t_ss = saturate(fmad(fneg(sq(t_s)), fadd(fmul(-2.0f, t_s), 3.0f), 1.0f));
                        csm_vis = mul_fin(t_ss, csm_vis);
                    }
                }

                out_v8 = csm_vis;
                if (cloudy && 0.0001f < csm_vis)
                    out_v8 = mul_fin(csm_vis, cloud_light(cl_s, cl_z, edge_fade, cl_p));

                // ---- Half-res bilateral shadow/AO blend (0x26cc..0x2aac) ----
                float inv_fade = fsub(1.0f, cascade_fade);
                if ((tile_flags & 0x2004u) != 0u && 0.0001f < out_v8)
                {
                    uint e_0_6e0 = word(0u, 0x6e0u);
                    float ao_base;
                    if ((u1(cb_120, 280u) & 2u) == 0u)
                    {
                        // The places and the turn are of numbers >= 0; no turn passes 0.45.
                        uint2 w_jit = asuint(f2(cb_140, 1532u));
                        float jx_s = frac_pos(fmul(0.333333343f, float(w_jit.x + p.x)));
                        float jy_s = frac_pos(fmul(0.333333343f, float(w_jit.y + p.y)));
                        uint pat_idx = frame_id + uint(int(fmad(9.0f, jy_s, fmul(3.0f, jx_s))));
                        uint q9 = mul_hi_u32(0x38e38e39u, pat_idx) >> 1u;
                        uint rem9 = pat_idx - ((q9 << 3u) + q9);
                        float ang_v = asfloat(0x3f666666u);
                        if (rem9 != 0u)
                            ang_v = fmul(0.1f, float((0x18476352u >> (((rem9 << 2u) + 0x1cu) & 0x1cu)) & 0xfu));
                        float half_ang = fmul(ang_v, 0.5f);
                        float half_part = fsub(half_ang, round(half_ang));
                        float sa = sin_part(half_part);
                        float ca = cos_part(half_part);

                        uint x_m = uint(fmad(-1.05f, ca, px_f)) >> 1u;
                        uint x_p = uint(fmad( 1.05f, ca, px_f)) >> 1u;
                        uint x_s = uint(fmad( 1.05f, sa, px_f)) >> 1u;
                        uint y_s = uint(fmad( 1.05f, sa, py_f)) >> 1u;
                        uint y_m = uint(fmad(-1.05f, sa, py_f)) >> 1u;
                        uint y_p = uint(fmad( 1.05f, ca, py_f)) >> 1u;

                        Texture2D<float4> half_z = tex(word(0u, 0x6a0u));
                        Texture2D<float4> half_s = tex(e_0_6e0);
                        float hd0 = half_z.Load(int3(x_m, y_s, 0)).x;
                        float hd1 = half_z.Load(int3(x_s, y_p, 0)).x;
                        float hd2 = half_z.Load(int3(x_p, y_m, 0)).x;
                        float hd3 = half_z.Load(int3(x_m, y_m, 0)).x;
                        uint hs1 = asuint(half_s.Load(int3(x_s, y_p, 0)).x);
                        uint hs0 = asuint(half_s.Load(int3(x_m, y_s, 0)).x);
                        uint hs2 = asuint(half_s.Load(int3(x_p, y_m, 0)).x);
                        uint hs3 = asuint(half_s.Load(int3(x_m, y_m, 0)).x);
                        uint hsc = asuint(half_s.Load(int3(p >> 1u, 0)).x);

                        float z_a = abs(z_eval);
                        float w0 = (0.075f > abs(fmad(fneg(z_a), rcp_(abs(hd0)), 1.0f))) ? 1.0f : 0.0f;
                        float w1 = (0.075f > abs(fmad(fneg(z_a), rcp_(abs(hd1)), 1.0f))) ? 1.0f : 0.0f;
                        float w2 = (0.075f > abs(fmad(fneg(z_a), rcp_(abs(hd2)), 1.0f))) ? 1.0f : 0.0f;
                        float w3 = (0.075f > abs(fmad(fneg(z_a), rcp_(abs(hd3)), 1.0f))) ? 1.0f : 0.0f;

                        float s0_v = sq(fmul(0.00392156886f, float(hs0 & 0xffu)));
                        float s1_v = sq(fmul(0.00392156886f, float(hs1 & 0xffu)));
                        float s2_v = sq(fmul(0.00392156886f, float(hs2 & 0xffu)));
                        float s3_v = sq(fmul(0.00392156886f, float(hs3 & 0xffu)));
                        float sc_v = sq(fmul(0.00392156886f, float(hsc & 0xffu)));

                        float w_sum = fadd(fadd(fadd(w0, w1), w2), w3);
                        float s_acc = fmad(s3_v, w3, fmad(s2_v, w2, fmad(s0_v, w0, mul_fin(s1_v, w1))));
                        bool any_b13 = ((hs0 | hs1 | hs2 | hs3 | hsc) & 0x2000u) != 0u;
                        float ao_val = (0.0f == w_sum) ? (any_b13 ? 0.0f : sc_v) : mul_fin(s_acc, rcp_(w_sum));
                        ao_base = any_b13 ? ao_val : saturate(fadd(ao_val, inv_fade));
                    }
                    else
                    {
                        float sc_v = fmul(0.00392156886f, float(asuint(tex(e_0_6e0).Load(pix_coord).x) & 0xffu));
                        ao_base = saturate(fmad(sc_v, sc_v, 0.0f));
                    }
                    out_v8 = mul_fin(ao_base, out_v8);
                }

                // ---- Contact-shadow setup & march (0x2ab0..0x46b0) ----
                if (0.0001f < out_v8)
                {
                    contact = true;
                    float cs_fade = saturate(fadd(fmul(inv_fade, -2.0f), 1.0f));
                    bool st_b3 = ((stencil_y & 8u) != 0u);
                    bool fade_zero = (0.0f == cs_fade);
                    bool cs_special = ((stencil_y & 3u) == 1u || st_b3) && fade_zero;

                    float4 c96 = f4(cb_120, 96u), c112 = f4(cb_120, 112u), c240 = f4(cb_120, 240u), c256 = f4(cb_120, 256u);
                    float2 c152 = f2(cb_120, 152u), c180 = f2(cb_120, 180u), c272 = f2(cb_120, 272u);

                    float3 pos_v = float3(mul_legacy(lin_z, ray_x), mul_legacy(lin_z, ray_y), mul_legacy(lin_z, ray_z));
                    float3 ray_orig = float3(
                        fmad(c96.w, mul_legacy(norm.x, lin_z), pos_v.x),
                        fmad(c96.w, mul_legacy(norm.y, lin_z), pos_v.y),
                        fmad(c96.w, mul_legacy(norm.z, lin_z), pos_v.z));

                    float cs_v21, cs_v27, cs_v22, cs_v28;
                    if (cs_special)
                    {
                        cs_v21 = c180.y;
                        cs_v27 = c152.x;
                        cs_v22 = c240.z;
                        cs_v28 = c180.x;
                    }
                    else
                    {
                        cs_v21 = fmad(c112.y, cs_fade, c96.y);
                        cs_v27 = fmad(c112.z, cs_fade, c96.z);
                        cs_v22 = fmad(c240.y, cs_fade, c240.x);
                        cs_v28 = fmad(c112.x, cs_fade, c96.x);
                    }
                    if (!fade_zero)
                    {
                        float t_d = saturate(mul_legacy(fsub(lin_z, c256.x), rcp_(fsub(c256.y, c256.x))));
                        t_d = mul_fin(sq(t_d), fadd(fmul(-2.0f, t_d), 3.0f));
                        cs_v27 = fmad(fsub(c272.x, cs_v27), t_d, cs_v27);
                        cs_v28 = fmad(fsub(c256.w, cs_v28), t_d, cs_v28);
                        cs_v22 = fmad(t_d, fsub(c256.z, cs_v22), cs_v22);
                    }

                    bool do_geo_off = (stencil_y & 64u) != 0u || cs_special
                        || (has_sub && (mat_bit & MAT_NO_OFFSET) == 0u && stencil_lo != 5u);
                    if (do_geo_off)
                    {
                        float3 geo_n = geometry_normal(e_0_540, view, p, size.xy, size.zw, pos_v, proj.x, denom);
                        float gdot = fmad(geo_n.z, norm.z, fmad(geo_n.x, norm.x, mul_legacy(geo_n.y, norm.y)));
                        float g2 = sq(gdot);
                        float off_k = mul_fin(saturate(fmad(fneg(g2), g2, 1.0f)), fmad(0.005f, jitter, asfloat(0x3ba3d70au)));
                        ray_orig = float3(fmad(off_k, geo_n.x, ray_orig.x), fmad(off_k, geo_n.y, ray_orig.y), fmad(off_k, geo_n.z, ray_orig.z));
                    }

                    float z_len = mul_legacy(vmax(lin_z, cs_special ? asfloat(0x3ecccccdu) : 2.5f), cs_v28);
                    float ray_len;
                    uint  cs_flags = cs_flags_base;
                    if (fade_zero)
                    {
                        ray_len = vmin(cs_special ? asfloat(0x3e4ccccdu) : 8.0f, z_len);
                    }
                    else
                    {
                        ray_len = fmad(fmad(z_len, fmad(0.65f, cs_fade, 1.0f), -8.0f), cs_fade, 8.0f);
                        if (cs_fade > jitter)
                            cs_flags &= 0xffffffefu;
                    }

                    // Project ray start and ray end into screen space (0x2f18..0x30a0).
                    float3 ray_end = float3(
                        fsub(ray_orig.x, mul_legacy(light_dir.x, ray_len)),
                        fsub(ray_orig.y, mul_legacy(light_dir.y, ray_len)),
                        fsub(ray_orig.z, mul_legacy(light_dir.z, ray_len)));
                    float4 vp0 = f4(cb_120, 496u), vp1 = f4(cb_120, 512u), vp2 = f4(cb_120, 528u), vp3 = f4(cb_120, 544u);
                    float clip_w = fadd(vp3.w, fmad(vp2.w, ray_end.z, fmad(vp1.w, ray_end.y, mul_legacy(vp0.w, ray_end.x))));
                    float clip_y = fsub(fneg(vp3.y), fmad(vp2.y, ray_end.z, fmad(vp1.y, ray_end.y, mul_legacy(vp0.y, ray_end.x))));
                    float clip_x = fadd(vp3.x, fmad(vp2.x, ray_end.z, fmad(vp1.x, ray_end.y, mul_legacy(vp0.x, ray_end.x))));
                    float clip_z = fadd(vp3.z, fmad(vp2.z, ray_end.z, fmad(vp1.z, ray_end.y, mul_legacy(vp0.z, ray_end.x))));
                    float inv_cw = rcp_(clip_w);
                    float half_u = fmul(fadd(clip_x, clip_w), 0.5f);
                    float half_v = fmul(fadd(clip_y, clip_w), 0.5f);
                    float end_z = mul_legacy(clip_z, inv_cw);

                    float2 z0 = f2(cb_100, 360u), z1 = f2(cb_100, 376u), z2 = f2(cb_100, 392u), z3 = f2(cb_100, 408u);
                    float start_zw = fadd(z3.y, fmad(z2.y, ray_orig.z, fmad(z1.y, ray_orig.y, mul_legacy(z0.y, ray_orig.x))));
                    float start_zn = fadd(z3.x, fmad(z2.x, ray_orig.z, fmad(z1.x, ray_orig.y, mul_legacy(z0.x, ray_orig.x))));
                    float inv_szw = rcp_(start_zw);

                    float step_scale = cs_special ? asfloat(0x3f933333u) : 1.25f;
                    float inv_steps = rcp_(cs_special ? 6.0f : 32.0f);
                    float step_mult = u1(cb_120, 296u) != 0u ? 2.0f : 1.0f;
                    float3 d_pos = float3(
                        mul_fin(fmad(half_u, inv_cw, fneg(uv_x)), inv_steps),
                        mul_fin(fmad(half_v, inv_cw, fneg(uv_y)), inv_steps),
                        mul_fin(fmad(inv_szw, fneg(start_zn), end_z), inv_steps));
                    float pix_dx = mul_fin(size.x, d_pos.x);
                    float pix_dy = mul_fin(size.y, d_pos.y);
                    float pix_inv = rsq_(fmad(pix_dx, pix_dx, sq(pix_dy)));
                    float3 pos = float3(
                        fmad(mul_fin(d_pos.x, step_mult), pix_inv, uv_x),
                        fmad(mul_fin(d_pos.y, step_mult), pix_inv, uv_y),
                        fmad(mul_fin(d_pos.z, step_mult), pix_inv, mul_legacy(start_zn, inv_szw)));

                    // How dark a hit is and how far behind it still counts: .x for depths with the sign set, .y for the others.
                    bool  cs_b2 = (cs_flags_base & 4u) != 0u;
                    float op_neg = sqrt_(cs_v27);
                    float op_pos = cs_b2 ? (st_b3 ? asfloat(0x3f666666u) : c272.y) : op_neg;
                    float2 keep = float2(fsub(1.0f, op_neg), fsub(1.0f, op_pos));
                    float2 bias = float2(cs_b2 ? cs_v22 : cs_v21, cs_v21);

                    // Steps 0..3: their places first, all samples at once, then the tests.
                    Texture2D<float4> far_depth = heap_texture(min(u1(cbv(word(0u, 0x880u)), 536u) & 0x07ffffffu, TITLE_SLOTS_END));
                    cs_scale = step_scale;
                    cs_jitter = jitter;
                    float2 uv = pos.xy, d_uv = d_pos.xy;
                    STEP_DEPTH(0) GO_UV(1) GO_UV(2) GO_UV(3)
                    // Mode 1 probe (0x3f70): one sample on the way to the ray's end.
                    float probe_d = 0.0f;
                    if (mode1)
                    {
                        float eu = fadd(uv.x, d_uv.x);
                        float ev = fadd(uv.y, d_uv.y);
                        float end_u = mul_legacy(half_u, inv_cw);
                        float end_v = mul_legacy(half_v, inv_cw);
                        probe_d = tex(e_0_540).SampleLevel(samp_4, float2(fmad(fsub(end_u, eu), jitter, eu), fmad(fsub(end_v, ev), jitter, ev)), 0.0f).x;
                    }
                    float pos_z = pos.z, step_z = d_pos.z, step_t = inv_steps, acc = 1.0f;
                    cs_keep = keep;
                    cs_bias = bias;
                    if (slab)
                    {
                        float k_one = fadd(cam.w, 1.0f);
                        STEP_SLAB(0) GO_SLAB(1) GO_SLAB(2) GO_SLAB(3)
                    }
                    else
                    {
                        float dz_end = fsub(end_z, pos.z);
                        cs_thick = vmax(abs(dz_end), fsub(pos.z, dz_end));
                        STEP_BALL(0) GO_BALL(1) GO_BALL(2) GO_BALL(3)
                    }
                    far_hit = 0.0f > probe_d;

                    cs_acc = acc;
                    cs_pos = float3(uv, pos_z);
                    cs_step = float4(d_uv, step_z, step_t);
                    if (mode1 || (cs_flags & 0x10u) != 0u)
                        cs_keep.y = 1.0f;             // from here on only the other kind darkens
                    cs_z = lin_z;
                    cs_front = (-0.0f > ndotl_pos) ? 1.0f : 0.0f;
                    cs_far = (!cs_special && ((stencil_lo + 0xfffffffdu) > 1u)) ? c152.y : asfloat(0x3c4ccccdu);
                }
            }
        }
    }

    // What one console wave's pixels met (0x3f88 and 0x7610): set by atomic ors before the barrier, read behind it. Every wave comes
    // to the barrier, whatever the mode. The word's place is worked out on both sides of the barrier, as today: kept over it, it made a software
    // device's translation of the DXIL end at an empty address, with the same values.
    if (mode1)
    {
        if (far_hit)
            InterlockedOr(wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)], 1u);
    }
    GroupMemoryBarrierWithGroupSync();
    bool go_on = true;
    if (mode1)
        go_on = wave_marks[(path_b ? 4u : 0u) + (gi >> 6u)] != 0u;

    // Contact-shadow tail (steps 4..11) + combine (0x3f88..0x46b0). Nothing brings back what is fully dark.
    if (contact)
    {
        float acc = cs_acc;
        if (go_on && acc != 0.0f)
        {
            Texture2D<float4> far_depth = heap_texture(min(u1(cbv(word(0u, 0x880u)), 536u) & 0x07ffffffu, TITLE_SLOTS_END));
            float2 uv = cs_pos.xy, d_uv = cs_step.xy;
            EIGHT(GO_UV)
            float pos_z = cs_pos.z, step_z = cs_step.z, step_t = cs_step.w;
            // Where only the other kind darkens and no sample is of it (none has the sign), acc stays as it is.
            uint signs = asuint(sd0) | asuint(sd1) | asuint(sd2) | asuint(sd3) | asuint(sd4) | asuint(sd5) | asuint(sd6) | asuint(sd7);
            if (cs_keep.y == 1.0f && (signs >> 31u) == 0u)
            {
            }
            else if (slab)
            {
                float k_one = fadd(f1(cb_120, 60u), 1.0f);
                EIGHT(GO_SLAB)
            }
            else
            {
                EIGHT(GO_BALL)
            }
        }

        float cs_k = fmad(fadd(-1.0f, acc), cs_front, 1.0f);
        float cs_d = saturate(mul_legacy(cs_far, cs_z));
        out_v8 = mul_fin(saturate(fmad(fsub(acc, cs_k), cs_d, cs_k)), out_v8);
    }

    // Shadow ambient lift blend (0x46b4..0x46ec / 0x7d3c..0x7d74).
    if (in_shadow_pass)
    {
        float lift = f1(cb_120, 88u);
        out_v8    = fmad(lift, fsub(1.0f, out_v8),    out_v8);
        out_rgb.x = fmad(lift, fsub(1.0f, out_rgb.x), out_rgb.x);
        out_rgb.y = fmad(lift, fsub(1.0f, out_rgb.y), out_rgb.y);
        out_rgb.z = fmad(lift, fsub(1.0f, out_rgb.z), out_rgb.z);
    }

    // Output stores (0x7d78..0x7db8).
    if (in_bounds)
    {
        float s_sqrt = sqrt_(out_v8);
        rwtex(w_0_780.w)[p] = float4(s_sqrt, s_sqrt, s_sqrt, s_sqrt);
        rwtex(w_0_780.z)[p] = float4(out_rgb.x, out_rgb.y, out_rgb.z, out_rgb.x);
    }

    // ---- 0x7d9c-0x7e68: Set tile flag bit 14 if any pixel in the wave had the PCSS mark (-1) ----
    if (WaveActiveAnyTrue(used_pcss) && WaveIsFirstLane())
    {
        uint nx = (uint(size.x) + 15u) >> 4u;
        uint ny = (uint(size.y) + 15u) >> 4u;
        uint i = (nx * (tile_y >> 4u) + (tile_x >> 4u)) + ((ny * nx) << 1u);
        InterlockedOr(heap_rwbuffer(tiles)[min(i, 134217727u)], 0x4000u);
    }
}
