//! A shader view that names levels or slices past its texture's last ones, moved onto those there are.
//!
//! The console takes such a view: its texture unit keeps every access between the first and the last level
//! the image has. The host refuses it, and the null view in its place reads zero: a black edge where a
//! pass samples the level past the end, or a black picture where only the last of the levels named was
//! missing. So a view keeps the levels its texture has, or the last one if it starts past them, and an array
//! view the slices there are: the rule for the views of a texture that is still streaming in
//! ([`crate::texevents::from_level`]).
//!
//! What is left as it is, for [`super::host::in_texture`] to refuse: a view that starts past the last slice,
//! since another slice is another picture; one of no level or slice; and every view a shader writes
//! through, since several past the end would write one level over each other.
//!
//! From LarpCity 62132415 (GPL-3.0-or-later).
use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_SHADER_RESOURCE_VIEW_DESC, ID3D12Resource};

/// Moves the shader view `desc` onto what `texture` has of it.
pub(super) fn onto_texture(texture: &ID3D12Resource, desc: &mut D3D12_SHADER_RESOURCE_VIEW_DESC) {
    // SAFETY: a live resource.
    let d = unsafe { texture.GetDesc() };
    let named = super::host::view_words(desc);
    let mut words = named;
    if !onto(&d, &mut words) {
        return;
    }
    static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if LOGGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 64 {
        tracing::warn!(
            view = ?named,
            width = d.Width,
            height = d.Height,
            depth_or_array = d.DepthOrArraySize,
            mips = d.MipLevels,
            format = d.Format.0,
            "texture view: past its host texture's last level or slice, shows the last it has"
        );
    }
    // SAFETY: the 40 bytes of a description, as `view_words` took them.
    *desc = unsafe { std::ptr::from_ref(&words).cast::<D3D12_SHADER_RESOURCE_VIEW_DESC>().read_unaligned() };
}

/// [`onto_texture`] of a description's words for a texture of description `d`; whether they changed.
fn onto(d: &D3D12_RESOURCE_DESC, words: &mut [u32; 10]) -> bool {
    let past = |first: u32, count: u32, of: u32| first >= of || (count != u32::MAX && count > of - first);
    let named = *words;
    // Texture1D to Texture2DArray, Texture3D, a cube and an array of cubes: the first level and the count are
    // words 4 and 5 of each. (Those of several samples have no levels.)
    let mips = u32::from(d.MipLevels).max(1);
    if matches!(words[1], 2..=5 | 8..=10) && words[5] != 0 && past(words[4], words[5], mips) {
        crate::texevents::from_level(words, 0, 0, mips);
        // The least level is one of the texture's own numbers too: past the last, every read gives zero.
        let least = match words[1] {
            2 | 8 | 9 => 6,
            4 => 7,
            3 | 10 => 8,
            _ => 9,
        };
        words[least] = f32::from_bits(words[least]).min((mips - 1) as f32).to_bits();
    }
    // Arrays: the first slice and the count.
    let slices = u32::from(d.DepthOrArraySize).max(1);
    if matches!(words[1], 3 | 5) && words[6] < slices && past(words[6], words[7], slices) {
        words[7] = slices - words[6];
    }
    *words != named
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = u32::MAX;

    /// The words the view of `words` gets on a texture of 5 levels and 6 slices.
    fn shown(mut words: [u32; 10]) -> [u32; 10] {
        let d = D3D12_RESOURCE_DESC { DepthOrArraySize: 6, MipLevels: 5, ..Default::default() };
        let named = words;
        assert_eq!(onto(&d, &mut words), words != named);
        words
    }

    /// A view of one picture, with its least level in the word its kind has it.
    fn one(dimension: u32, [first, count]: [u32; 2], least: f32) -> [u32; 10] {
        let mut words = [54, dimension, 0x1688, 0, first, count, 0, 0, 0, 0];
        words[match dimension {
            4 => 7,
            10 => 8,
            _ => 6,
        }] = least.to_bits();
        if dimension == 10 {
            words[7] = 1; // one cube
        }
        words
    }

    #[test]
    fn a_view_past_the_last_level_shows_the_levels_there_are() {
        for dimension in [2, 4, 8, 9, 10] {
            for (named, want) in [
                // What the texture has stays as it is named.
                ([0, 5], [0, 5]),
                ([1, ALL], [1, ALL]),
                ([4, 1], [4, 1]),
                // Some of the levels: those.
                ([0, 9], [0, 5]),
                ([3, 4], [3, 2]),
                // None of them: the last one.
                ([5, 1], [4, 1]),
                ([7, 3], [4, 1]),
                ([9, ALL], [4, ALL]),
                // No view at all.
                ([2, 0], [2, 0]),
            ] {
                assert_eq!(shown(one(dimension, named, 1.5)), one(dimension, want, 1.5), "{dimension}: {named:?}");
            }
        }
        // A least level past the last is the last, on a view that is moved.
        assert_eq!(shown(one(4, [7, 1], 7.0)), one(4, [4, 1], 4.0));
        assert_eq!(shown(one(4, [2, 3], 7.0)), one(4, [2, 3], 7.0));
    }

    #[test]
    fn an_array_view_keeps_its_slices_and_never_another_picture() {
        let array = |dimension: u32, [level, levels]: [u32; 2], [slice, slices]: [u32; 2]| {
            [54, dimension, 0x1688, 0, level, levels, slice, slices, 0, 0]
        };
        for dimension in [3, 5] {
            for (levels, slices, want) in [
                ([0, 5], [0, 6], ([0, 5], [0, 6])),
                ([6, 1], [2, 1], ([4, 1], [2, 1])),
                ([0, 5], [2, ALL], ([0, 5], [2, ALL])),
                ([0, 9], [4, 6], ([0, 5], [4, 2])),
                // Past the last slice: refused later, not another slice.
                ([0, 5], [6, 1], ([0, 5], [6, 1])),
                ([0, 5], [7, ALL], ([0, 5], [7, ALL])),
            ] {
                assert_eq!(shown(array(dimension, levels, slices)), array(dimension, want.0, want.1));
            }
        }
        // Of several samples: slices stand where the others have levels, and are not taken for them.
        for dimension in [6, 7] {
            let samples = [54, dimension, 0x1688, 0, 7, 9, 0, 0, 0, 0];
            assert_eq!(shown(samples), samples);
        }
    }
}
