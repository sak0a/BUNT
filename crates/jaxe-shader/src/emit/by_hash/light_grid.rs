// The light grid's tiles, with their edges by the picture's size.
//
// 5ad3a82b1c3cc63a is the pixel program that writes which lamps reach which tile, for what is lit without the
// G-buffer: glass and other see-through things. It is drawn over the outline of each lamp with one pixel for
// a tile of 32 x 32 pixels. The vertex programs place that outline by the picture's true size, width / (tiles
// * 32) of the grid. This program takes the edges of its tile as x / tiles and (x + 1) / tiles, tiles being the
// count of whole and part tiles. The two agree only where the size is a multiple of 32. At 1920 x 1080 there
// are 33.75 tiles in 34 rows: the edges it takes are up to 8 pixels too high toward the bottom, and a lamp is
// left out of a tile it reaches, which shows as a dark triangle on glass. (1440 rows are 45 tiles and 2160 are
// 67.5 in 68, up to 16 pixels off; a picture an upscaler starts from is off on both axes.)
//
// Here the edges are x * 32 / width and (x + 1) * 32 / width, and the same of the height. A tile that reaches
// past the picture ends at its edge, 1, where it did before: the clamp. The view's width and height are the
// dwords 0x44 and 0x48 of the constants the program reads its counts from, where the lighting tiles' program
// reads them too (`shaders/replace/191ecaed66eea3b1.compute.hlsl`).
//
// The words are the title's, moved up over the six it begins with, which do nothing, but for the seven
// marked. They are Darner's (7ff8c26d, GPL-3.0-or-later).
&[Code {
    len: 47232,
    fnv: 0xe7e7_54db_dba2_9163,
    from: 0x0,
    to: 0xf4,
    every_host: true,
    words: &[
        0xBFA0_0003, // 00 s_inst_prefetch 3
        0xBEB0_0309, // 04 s_mov_b32 s48, s9
        0xBEB1_0380, // 08 s_mov_b32 s49, 0
        0xBE89_0380, // 0c s_mov_b32 s9, 0
        0xF408_0818, 0xFA00_0000, // 10 s_load_dwordx4 s[32:35], s[48:49], 0
        0xF408_0418, 0xFA00_0060, // 18 s_load_dwordx4 s[16:19], s[48:49], 0x60
        0xF408_0704, 0xFA00_00A0, // 20 s_load_dwordx4 s[28:31], s[8:9], 0xa0
        0xF40C_0004, 0xFA00_0140, // 28 s_load_dwordx8 s[0:7], s[8:9], 0x140
        0xF408_0A04, 0xFA00_0040, // 30 s_load_dwordx4 s[40:43], s[8:9], 0x40
        0xF408_0504, 0xFA00_0080, // 38 s_load_dwordx4 s[20:23], s[8:9], 0x80
        0x7E00_0F02, // 40 v_cvt_u32_f32 v0, v2
        0xBEFC_030A, // 44 s_mov_b32 m0, s10
        0x7E04_02FF, 0x0000_0400, // 48 v_mov_b32 v2, 0x400
        0xC8A2_0002, // 50 v_interp_mov_f32 v40, p0, attr0.x
        0x7E02_0F03, // 54 v_cvt_u32_f32 v1, v3
        0x7E0C_0D00, // 58 v_cvt_f32_u32 v6, v0
        0xBE8A_047E, // 5c s_mov_b64 s[10:11], exec
        0x7E08_0D01, // 60 v_cvt_f32_u32 v4, v1
        0x060A_0CF2, // 64 v_add_f32 v5, 1.0, v6
        0x0616_08F2, // 68 v_add_f32 v11, 1.0, v4
        0xBF8C_C07F, // 6c s_waitcnt lgkmcnt(0)
        0xF428_0308, 0xFA00_0028, // 70 s_buffer_load_dwordx4 s[12:15], s[16:19], 0x28
        0xF428_0908, 0xFA00_0010, // 78 s_buffer_load_dwordx4 s[36:39], s[16:19], 0x10
        0xF424_0B08, 0xFA00_0044, // 80 s_buffer_load_dwordx2 s[44:45], s[16:19], 0x44: ours, width and height
        0xF428_0408, 0xFA00_001C, // 88 s_buffer_load_dwordx4 s[16:19], s[16:19], 0x1c
        0xE000_2000, 0x800A_1A02, // 90 buffer_load_format_x v26, v2, s[40:43], 0 idxen
        0xF428_060A, 0xFA00_050C, // 98 s_buffer_load_dwordx4 s[24:27], s[20:23], 0x50c
        0xF000_1308, 0x0000_1000, // a0 image_load v[16:17], v[0:1], s[0:7] dmask:0x3
        0xBF8C_C07F, // a8 s_waitcnt lgkmcnt(0)
        0x7E0E_562C, // ac v_rcp_iflag_f32 v7, s44: ours, of the width (s24, the columns)
        0x7E04_562D, // b0 v_rcp_iflag_f32 v2, s45: ours, of the height (s25, the rows)
        0x7E48_0C1A, // b4 v_cvt_f32_u32 v36, s26
        0x0E0E_0EFF, 0x4200_0000, // b8 v_mul_legacy_f32 v7, 32.0, v7: ours
        0x0E04_04FF, 0x4200_0000, // c0 v_mul_legacy_f32 v2, 32.0, v2: ours
        0x7E3A_5724, // c8 v_rcp_iflag_f32 v29, v36
        0x0E58_0F06, // cc v_mul_legacy_f32 v44, v6, v7: the left edge
        0xD507_802A, 0x0002_0F05, // d0 v_mul_legacy_f32 v42, v5, v7 clamp: the right edge, the clamp ours
        0xE030_200C, 0x8008_0728, // d8 buffer_load_dword v7, v40, s[32:35], 0 idxen offset:12
        0x0E56_0504, // e0 v_mul_legacy_f32 v43, v4, v2: the upper edge
        0xD507_8029, 0x0002_050B, // e4 v_mul_legacy_f32 v41, v11, v2 clamp: the lower edge, the clamp ours
        0xE034_2080, 0x8008_2628, // ec buffer_load_dwordx2 v[38:39], v40, s[32:35], 0 idxen offset:128
    ],
}]
