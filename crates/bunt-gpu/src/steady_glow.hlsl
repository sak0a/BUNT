// Lamps whose glow goes smoothly from one frame to the next (steady_glow.rs), after hustler-amd 2c18bfe3
// (Qempie, GPL-3.0-or-later). An entry for each pass.
//
// Behind the upscaler `moves` keeps, for each 8 by 8 texels of its picture, how the brightest of them moves. Behind
// the title's first step of its bloom, on that step's picture: `gather` sums what is brighter than a limit in cells
// of 4 by 4 texels, `across` and `down` blur it to a lamp's light, `follow` compares it with the frame before's,
// where the lamp was then, and keeps by how much the lamp has to be made brighter or darker for a smooth course.
// `back` does that to the bright texels alone. Nothing is spread: a lamp keeps its shape.
#define ROOT "RootConstants(num32BitConstants = 12, b0), DescriptorTable(SRV(t0, numDescriptors = 2), UAV(u0)), UAV(u1), UAV(u2), UAV(u3), UAV(u4), UAV(u5), UAV(u6)"
#define SEEN 8
#define CELL 4
#define REACH 7
#define MOST 65000.0f

cbuffer Settings : register(b0)
{
    int2 Shown;       // the picture: the upscaler's in `moves`, the bloom's in the others
    int2 Cells;       // those this pass fills
    int2 Drawn;       // what the motion is of: what was drawn in `moves`, the cells of `moves` in `gather`
    float2 Scale;     // the motion's, to texels of what is drawn
    float Limit;      // brighter than this is a lamp's
    float Forget;     // how much of the way to the light it has now, each frame
    float Farthest;   // the logarithm of the most it is made brighter or darker by
    uint Fresh;       // there is no frame before
};

Texture2D<float4> Picture : register(t0);
Texture2D<float4> Motion : register(t1);
RWTexture2D<float4> Half : register(u0);
// The way to where it was, in parts of the picture.
RWStructuredBuffer<float2> Moves : register(u1);
// Of each cell: its light above the limit and below it, both in limits, and its way in cells.
RWStructuredBuffer<float4> Light : register(u2);
RWStructuredBuffer<float2> Across : register(u3);
RWStructuredBuffer<float2> Blurred : register(u4);
// Of each cell: both of those blurred, and the logarithm of what a lamp there is multiplied by. This frame's, and
// that of the one before.
RWStructuredBuffer<float4> Known : register(u5);
RWStructuredBuffer<float4> Before : register(u6);

float Lum(float3 c) { return dot(c, float3(0.2126f, 0.7152f, 0.0722f)); }
float Weight(int d) { return exp(-d * d / 12.5f); }
uint Cell(int2 p) { return uint(p.y * Cells.x + p.x); }

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void moves(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Cells))
        return;
    float best = -1;
    int2 brightest = p * SEEN;
    [loop] for (int y = 0; y < SEEN; y++)
        [loop] for (int x = 0; x < SEEN; x++)
        {
            int2 at = p * SEEN + int2(x, y);
            if (any(at >= Shown))
                continue;
            float v = Lum(Picture[at].rgb);
            if (v > best)
            {
                best = v;
                brightest = at;
            }
        }
    int2 from = min(int2((brightest + 0.5f) * float2(Drawn) / float2(Shown)), Drawn - 1);
    Moves[Cell(p)] = Motion[from].xy * Scale / float2(Drawn);
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void gather(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Cells))
        return;
    float sum = 0, dim = 0;
    [loop] for (int y = 0; y < CELL; y++)
        [loop] for (int x = 0; x < CELL; x++)
        {
            int2 at = p * CELL + int2(x, y);
            if (any(at >= Shown))
                continue;
            float v = Lum(Half[at].rgb);
            // (What is no number is nought.)
            v = v > 0 ? min(v, MOST) : 0;
            sum += max(v - Limit, 0);
            dim += min(v, Limit);
        }
    int2 seen = min(int2((p + 0.5f) * float2(Drawn) / float2(Cells)), Drawn - 1);
    float2 way = Moves[uint(seen.y * Drawn.x + seen.x)];
    Light[Cell(p)] = float4(float2(sum, dim) / (CELL * CELL) / Limit, way * float2(Shown) / CELL);
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void across(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Cells))
        return;
    float2 sum = 0;
    float whole = 0;
    // (At the picture's edge: of what there is.)
    [loop] for (int i = max(-REACH, -p.x); i <= min(REACH, Cells.x - 1 - p.x); i++)
    {
        whole += Weight(i);
        sum += Light[Cell(p + int2(i, 0))].xy * Weight(i);
    }
    Across[Cell(p)] = sum / whole;
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void down(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Cells))
        return;
    float2 sum = 0;
    float whole = 0;
    [loop] for (int i = max(-REACH, -p.y); i <= min(REACH, Cells.y - 1 - p.y); i++)
    {
        whole += Weight(i);
        sum += Across[Cell(p + int2(0, i))] * Weight(i);
    }
    Blurred[Cell(p)] = sum / whole;
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void follow(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Cells))
        return;
    float2 now = Blurred[Cell(p)];
    float gain = 0;
    [branch] if (now.x > 1e-5f && Fresh == 0)
    {
        // It moves as the brightest near by does.
        float best = -1;
        float2 way = 0;
        [loop] for (int y = -3; y <= 3; y++)
            [loop] for (int x = -3; x <= 3; x++)
            {
                int2 at = p + int2(x, y);
                if (any(at < 0) || any(at >= Cells))
                    continue;
                float4 cell = Light[Cell(at)];
                float v = cell.x * Weight(x) * Weight(y);
                if (v > best)
                {
                    best = v;
                    way = cell.zw;
                }
            }
        float2 from = p + way;
        // (Never true of what is no number.)
        if (all(from >= 0) && all(from <= Cells - 1))
        {
            int2 i = int2(floor(from));
            float2 f = from - i;
            float3 then = 0;
            [loop] for (int n = 0; n < 4; n++)
            {
                int2 o = int2(n & 1, n >> 1);
                then += Before[Cell(min(i + o, Cells - 1))].xyz * (o.x ? f.x : 1 - f.x) * (o.y ? f.y : 1 - f.y);
            }
            gain = (1 - Forget) * (then.z + log((then.x + 0.007f) / (now.x + 0.007f)));
            gain = clamp(gain, -Farthest, Farthest);
        }
    }
    Known[Cell(p)] = float4(now, gain, 0);
}

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void back(uint3 id : SV_DispatchThreadID)
{
    int2 p = int2(id.xy);
    if (any(p >= Shown))
        return;
    float4 c = Half[p];
    float v = Lum(c.rgb);
    [branch] if (v > Limit)
    {
        float2 from = (p + 0.5f) / CELL - 0.5f;
        int2 i = int2(floor(from));
        float2 f = from - i;
        float3 lamp = 0;
        [loop] for (int n = 0; n < 4; n++)
        {
            int2 o = int2(n & 1, n >> 1);
            lamp += Known[Cell(clamp(i + o, 0, Cells - 1))].xyz * (o.x ? f.x : 1 - f.x) * (o.y ? f.y : 1 - f.y);
        }
        // What is bright far around is no lamp but a sky or a wall.
        float by = exp(lamp.z * saturate((0.6f - lamp.y) / 0.2f));
        c.rgb = min(c.rgb * lerp(1, by, 1 - Limit / v), MOST);
        Half[p] = c;
    }
}
