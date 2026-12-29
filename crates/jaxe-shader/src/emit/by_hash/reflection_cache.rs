// Three more of the reflections' temporal resolves whose cache of reflection texels is too small for
// reflections of the screen's size. The cache, why it runs over and the layout that replaces it are those
// of 71883e40620a567a, the first entry of `reflection_code.rs`: 16 entries a column in place of 8, three
// passes of the fill in place of one, the positions behind the colours, 4,608 bytes (`LDS_BYTES`).
//
// - 0ffd3b911e35e7d0, CS_TemporalResolve1_Opaque_FrameStatistics: the colours are at 260 + 12 * entry, as
//   there, and the positions at 4 + 4 * entry. The header asks for 1,536 bytes.
// - 6547aeeef562cc81, CS_TemporalResolve1_Opaque, and cdaa46da629ca631, CS_TemporalResolve1_Water: no flag in
//   LDS[0], so the colours are at 256 + 12 * entry and the positions at 4 * entry. With the header's 1,024
//   bytes a group that reads 12 x 12 texels reads past its memory, which the host does not define. The water's
//   build has the loop over the columns taken twice (two shifts of a column, two times three reads).
//
// Each index of the fill (v1, v8, v9) is written again right after its loop (0x424, 0x414, 0x3a4).
//
// The words are NEAT's (clemthohere, 0a8b11c), which Tequila compared with the title's code, and the Coroq
// contributors' by way of LarpCity (00ef2250). The two agree in every word. GPL-3.0-or-later.
{
    const OPAQUE_STATISTICS: (usize, u64) = (8512, 0x7e3c_ed6b_269c_dc97);
    const OPAQUE: (usize, u64) = (7168, 0x1b47_fc62_14f0_1eab);
    const WATER: (usize, u64) = (6272, 0x9182_a516_b505_e2ab);

    const fn at((len, fnv): (usize, u64), from: usize, words: &'static [u32]) -> Code {
        Code { len, fnv, from, to: from + 4 * words.len(), words, every_host: true }
    }
    // ds_read_b32 vN, vN offset:3332 (offset:4, offset:0)
    const V30: &[u32] = &[0xD8D8_0D04, 0x1E00_001E];
    const V32: &[u32] = &[0xD8D8_0D04, 0x2000_0020];
    const V33: &[u32] = &[0xD8D8_0D04, 0x2100_0021];

    &[
        // v_and_b32 v11, 15, v1 (7): x; v_lshrrev_b32 v12, 4, v1 (3): y
        at(OPAQUE_STATISTICS, 0x230, &[0x3616_028F, 0x2C18_0284]),
        // v_lshl_add_u32 v11, v11, 4, v12 (3): the entry written
        at(OPAQUE_STATISTICS, 0x330, &[0xD746_000B, 0x0431_090B]),
        // ds_write_b32 v19, v12 offset:3332 (4); v_cmpx_le_u32 exec, 128, v1 (gt 0xffffffc0)
        at(OPAQUE_STATISTICS, 0x400, &[0xD834_0D04, 0x0000_0C13, 0x7DA6_02FF, 0x0000_0080]),
        // v_lshl_add_u32 v1, v12, 4, v13 (3): the pixel's own entry
        at(OPAQUE_STATISTICS, 0x5a0, &[0xD746_0001, 0x0435_090C]),
        // v_add_lshl_u32 v25, s7, v12, 4 (3): the entries of column x + s7
        at(OPAQUE_STATISTICS, 0x710, &[0xD747_0019, 0x0212_1807]),
        at(OPAQUE_STATISTICS, 0x770, V30),
        at(OPAQUE_STATISTICS, 0x840, V30),
        at(OPAQUE_STATISTICS, 0x910, V30),
        at(OPAQUE_STATISTICS, 0x9e0, V30),
        at(OPAQUE_STATISTICS, 0xab0, V32),
        // v_and_b32 v11, 15, v8; v_lshrrev_b32 v12, 4, v8
        at(OPAQUE, 0x220, &[0x3616_108F, 0x2C18_1084]),
        at(OPAQUE, 0x320, &[0xD746_000B, 0x0431_090B]),
        // ds_write_b32 v19, v12 offset:3332 (0); v_cmpx_le_u32 exec, 128, v8
        at(OPAQUE, 0x3f0, &[0xD834_0D04, 0x0000_0C13, 0x7DA6_10FF, 0x0000_0080]),
        // v_lshl_add_u32 v8, v6, 4, v7
        at(OPAQUE, 0x594, &[0xD746_0008, 0x041D_0906]),
        // v_add_lshl_u32 v29, s7, v6, 4
        at(OPAQUE, 0x700, &[0xD747_001D, 0x0212_0C07]),
        at(OPAQUE, 0x760, V33),
        at(OPAQUE, 0x830, V33),
        at(OPAQUE, 0x900, V33),
        at(OPAQUE, 0x9d0, V33),
        at(OPAQUE, 0xaa0, V32),
        // v_and_b32 v12, 15, v9; v_lshrrev_b32 v13, 4, v9
        at(WATER, 0x210, &[0x3618_128F, 0x2C1A_1284]),
        // v_lshl_add_u32 v12, v12, 4, v13
        at(WATER, 0x2b4, &[0xD746_000C, 0x0435_090C]),
        // ds_write_b32 v19, v13 offset:3332 (0); v_cmpx_le_u32 exec, 128, v9
        at(WATER, 0x388, &[0xD834_0D04, 0x0000_0D13, 0x7DA6_12FF, 0x0000_0080]),
        // v_lshl_add_u32 v6, v8, 4, v9
        at(WATER, 0x688, &[0xD746_0006, 0x0425_0908]),
        // v_add_lshl_u32 v29, s7, v8, 4, for each of the two columns of a pass
        at(WATER, 0x838, &[0xD747_001D, 0x0212_1007]),
        at(WATER, 0x8a0, V33),
        at(WATER, 0x978, V33),
        at(WATER, 0xa50, V32),
        at(WATER, 0xad0, &[0xD747_001D, 0x0212_1007]),
        at(WATER, 0xb38, V33),
        at(WATER, 0xc10, V33),
        at(WATER, 0xce8, V32),
    ]
}
