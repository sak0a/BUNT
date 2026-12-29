// The entries of `by_hash::CUBE_ARRAYS`: data only, read by the code there (which says what an
// entry means); not part of the translator's identity (`crate::sources`): each program's cache
// key takes what applies to it (`crate::emit::rules_for`).
//
// The far lamps: from about 80 m a lamp is drawn as a volume of light by these six. Each reads the
// light profile of its lamp once, from an array of 26 cubes, with the face of the lamp's direction
// plus 8 times the lamp's profile as the third coordinate. Programs and offsets found by
// PandaChanMan, taken from LarpCity 3d150012 (GPL-3.0-or-later).
&[
    // Point and capsule lights: on surfaces.
    (0x55e5_2a40_b5d7_9b20, 0x1600),
    (0xa885_ba5d_98ce_46bf, 0x1720),
    // In the mist.
    (0x5d43_8990_2b7a_1230, 0x1844),
    (0x84d6_9062_8d0f_4d29, 0x195c),
    // Under water.
    (0x3418_d12b_aef0_2f3c, 0x08cc),
    (0x9ef4_880c_6edb_2123, 0x0adc),
]
