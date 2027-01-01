// The console's rounding of a float to a half, for programs of this folder: to the nearest value a half holds, of two
// as near the even one. The card's own conversion (f32tof16) may cut off what is over, and AMD's does, so a value goes
// through one of these first and then loses nothing there. Below 2^-14 a half goes in steps of 2^-24. Both keep the
// sign, what is without end and what is no number.

// For any float. From 65520 up it is without end. Worked out on the bits, so a product that goes in is rounded as a
// float first, as the title's is, whatever the card makes of a product and a sum.
float Half(float x)
{
    uint bits = asuint(x);
    float near = asfloat((bits + 0xfff + ((bits >> 13) & 1)) & 0xffffe000);
    near = abs(x) < asfloat(0x38800000) ? round(x * 16777216.0) * asfloat(0x33800000) : near;
    return abs(x) >= 65520.0 ? asfloat((bits & 0x80000000) | 0x7f800000) : near;
}

// The same, shorter, for what is no product and not from 65520 up. Beside a number 2^13 times as large (and half of
// that again, for both signs) a float goes in a half's steps, and the sum is rounded to the nearest of them, as every
// float's is.
float HalfSum(float x)
{
    float large = asfloat(max(asuint(x) & 0x7f800000, 0x38800000) + 0x06c00000);
    float sum = x + large;
    return sum - large;
}
