// The bounced light's history at the setting Low.
//
// The program that gathers the bounced light over several frames weighs its history by how well the four texels
// it comes from match the pixel's surface (v52, 0 until one matches), and multiplies the history's weight (v35)
// by that at 0xd84. Its constants give the comparison a tolerance (s42, a float). At Low that is 0, and the
// program skips all four comparisons: the match stays 0, the history gets no weight, and every frame starts from
// nothing, as noise that never settles.
//
// The multiplication goes behind a test of the same tolerance, in the unused words after the program's last
// instruction, and is left out where nothing was compared. With a tolerance above 0 it is done as before. (As
// integers the bits of 0.0 and of every negative float are at or below 0, and those of a float above 0 are
// over it.)
//
// Found by the Coroq contributors, from LarpCity 47007aa4 (GPL-3.0-or-later).
{
    const PROGRAM: (usize, u64) = (7808, 0xe36f_ad00_adf6_e332);
    const fn at(from: usize, words: &'static [u32]) -> Code {
        Code { len: PROGRAM.0, fnv: PROGRAM.1, from, to: from + 4 * words.len(), words, every_host: true }
    }
    &[
        at(0xd84, &[0xBF82_041D]), // s_branch 0x1dfc (v_mul_legacy_f32 v35, v35, v52)
        at(0x1dfc, &[
            0xBF05_802A, // s_cmp_le_i32 s42, 0
            0xBF85_0001, // s_cbranch_scc1 0x1e08
            0x0E46_6923, // v_mul_legacy_f32 v35, v35, v52
            0xBF82_FBDF, // 1e08: s_branch 0xd88
        ]),
    ]
}
