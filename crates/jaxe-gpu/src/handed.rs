//! What a program is told of its views where it is handed them (`JAXE_DIRECT_VIEWS`, `jaxe_shader`'s `emit/direct_views.rs`):
//! a dword for each question of its translation, answered at the bind from the stage's lists and put in a small constant
//! buffer (`SLOT_VIEW_WORDS`).

use jaxe_shader::RootType;
use jaxe_shader::emit::{
    CONSTANTS_IN_HEAP, HostShader, SLOT_STRIDES_COUNT, USER_CONSTANTS_AT, USER_VIEW_BYTES, USER_VIEW_SLOT, USER_VIEW_WORD, VIEW_WORDS,
    heap_view_slot,
};

/// One question: of entry `entry` of the table at root parameter `slot`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) slot: u8,
    pub(crate) entry: u32,
    kind: u32,
}

impl Ask {
    /// The answer, where the stage's list has `word` there and `shift` tells how far the view at a slot begins ahead: what the
    /// shader makes of the word by itself where it looks its views up (`Lower::in_heap`, `Lower::listed_shift`).
    pub(crate) fn told(self, word: u32, shift: impl Fn(u32) -> u32) -> u32 {
        // (the flag of constants and that of a buffer's bytes are one)
        let in_heap = word & CONSTANTS_IN_HEAP != 0;
        match self.kind {
            USER_VIEW_SLOT if in_heap => heap_view_slot(),
            USER_VIEW_BYTES | USER_CONSTANTS_AT if in_heap => word << 4,
            USER_VIEW_BYTES => shift(word.min(SLOT_STRIDES_COUNT - 1)),
            USER_CONSTANTS_AT => 0,
            _ => word,
        }
    }
}

/// The questions of a translation in the order of their dwords: none where it looks its views up.
pub(crate) fn asks(host: &HostShader) -> Vec<Ask> {
    let mut all = Vec::new();
    for u in host.user_data.iter().filter(|u| u.index >= VIEW_WORDS) {
        let RootType::Other(kind @ (USER_VIEW_WORD | USER_VIEW_SLOT | USER_VIEW_BYTES | USER_CONSTANTS_AT)) = u.root else { continue };
        let at = (u.index - VIEW_WORDS) as usize;
        if all.len() <= at {
            all.resize(at + 1, Ask::default());
        }
        all[at] = Ask { slot: u.slot, entry: u.dword, kind };
    }
    all
}

/// The answers to `asks`, added to `out`: `list_of` gives the list of the table at a root parameter. A place its list does not
/// reach has the null view `null`.
pub(crate) fn answer<'a>(asks: &[Ask], list_of: impl Fn(u8) -> &'a [u32], null: u32, shift: impl Fn(u32) -> u32, out: &mut Vec<u32>) {
    out.extend(asks.iter().map(|ask| ask.told(list_of(ask.slot).get(ask.entry as usize).copied().unwrap_or(null), &shift)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_told_what_it_would_make_of_the_word() {
        let of = |kind, word| Ask { slot: 1, entry: 2, kind }.told(word, |slot| slot % 16);
        for (word, slot, bytes, at) in [
            (77, 77, 13, 0),
            (0, 0, 0, 0),
            (CONSTANTS_IN_HEAP | 0x0123_4567, heap_view_slot(), 0x1234_5670, 0x1234_5670),
            (CONSTANTS_IN_HEAP, heap_view_slot(), 0, 0),
        ] {
            let got = [USER_VIEW_WORD, USER_VIEW_SLOT, USER_VIEW_BYTES, USER_CONSTANTS_AT].map(|kind| of(kind, word));
            assert_eq!(got, [word, slot, bytes, at], "{word:#x}");
        }
        // A slot past the table of shifts is taken as its last, as the shader takes it.
        assert_eq!(of(USER_VIEW_BYTES, SLOT_STRIDES_COUNT + 5), (SLOT_STRIDES_COUNT - 1) % 16);
    }

    #[test]
    fn a_place_past_its_list_has_the_null_view() {
        let asks = [(0, 1), (0, 2), (3, 0), (4, 0)].map(|(slot, entry)| Ask { slot, entry, kind: USER_VIEW_SLOT });
        let lists: [&[u32]; 2] = [&[10, 11], &[30]];
        let of = |slot: u8| match slot {
            0 => lists[0],
            3 => lists[1],
            _ => &[],
        };
        let mut out = vec![7];
        answer(&asks, of, 999, |_| 0, &mut out);
        assert_eq!(out, [7, 11, 999, 30, 999]);
    }

    #[test]
    fn the_questions_keep_the_order_of_their_dwords() {
        let word = |index, slot, root, dword| jaxe_shader::emit::UserData { index, slot, root, dword };
        let user = vec![
            word(VIEW_WORDS + 2, 0, RootType::Other(USER_VIEW_BYTES), 9),
            word(4, 0, RootType::Table, 0),
            word(VIEW_WORDS, 3, RootType::Other(USER_VIEW_WORD), 7),
            word(VIEW_WORDS + 1, 0, RootType::Other(USER_VIEW_SLOT), 9),
        ];
        let host = HostShader {
            stage: jaxe_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data: user,
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: vec![jaxe_shader::emit::SLOT_VIEW_WORDS],
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            mesh_emu: None,
        };
        let got: Vec<_> = asks(&host).iter().map(|a| (a.slot, a.entry, a.kind)).collect();
        assert_eq!(got, [(3, 7, USER_VIEW_WORD), (0, 9, USER_VIEW_SLOT), (0, 9, USER_VIEW_BYTES)]);
        assert_eq!(host.user_data_dwords(), 8);
    }
}
