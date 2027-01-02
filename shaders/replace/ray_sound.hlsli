// ray_sound.hlsli: a ray with an infinity or a NaN in its origin or direction, or without a direction, meets
// nothing (BUNT_RAY_SOUND=1). apps/bunt-engine/build.rs compiles each replacement that traces once more behind this
// text, into ray-sound/. No source includes it. The translator's own queries do the same (emit/rayquery.rs).
//
// The idea and the macro are Mandy's (shaders/replace/sound_rays.hlsli, 271c2fbd, GPL-3.0-or-later).

// Told by the bits: a compiler may take a float to be a number. A NaN is above the infinity. A direction of
// nothing but numbers below the smallest normal one is zero to a card that has no others.
bool ray_is_sound(RayDesc ray)
{
    uint ox = asuint(ray.Origin.x) & 0x7fffffffu;
    uint oy = asuint(ray.Origin.y) & 0x7fffffffu;
    uint oz = asuint(ray.Origin.z) & 0x7fffffffu;
    uint dx = asuint(ray.Direction.x) & 0x7fffffffu;
    uint dy = asuint(ray.Direction.y) & 0x7fffffffu;
    uint dz = asuint(ray.Direction.z) & 0x7fffffffu;
    uint most = max(max(max(ox, oy), oz), max(max(dx, dy), dz));
    uint size = dx | dy | dz; // (a bit from 23 up in any of the three)
    bool sound = and(most < 0x7f800000u, size >= 0x00800000u);
    return sound;
}

// The card is given a ray it can trace in place of one it cannot.
RayDesc sound_ray(RayDesc ray)
{
    bool sound = ray_is_sound(ray);
    ray.Origin = select(sound, ray.Origin, 0.0f.xxx);
    ray.Direction = select(sound, ray.Direction, float3(0.0f, 0.0f, 1.0f));
    return ray;
}

// No instance has mask 0, so the ray is traced and misses. (A macro is not taken again inside itself: this is
// the query's own method.)
#define TraceRayInline(structure, flags, mask, ray) \
    TraceRayInline(structure, flags, select(ray_is_sound(ray), uint(mask), 0u), sound_ray(ray))
