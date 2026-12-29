//! The place of a pixel's ray record, counted in whole numbers.
//!
//! The rays of reflections, bounced light and shadows leave three dwords for each pixel, from
//! `3 * index` on. The programs of materials read them at the whole number. The programs here make
//! the index as a float, `width * y + x`, and multiply it by 3.0 before they convert it. The index
//! is exact; the product is not past 2^24. From pixel 5,592,407 on (3840x2160: line 1456) every odd
//! pixel's record is a dword early or late, over a part of its neighbour's.
//!
//! The replacements of twelve of these programs (`shaders/replace`) count the same way: a writer
//! and a reader of one record must agree, so the two change together
//! (`tests/replacement_math.rs`).
//!
//! The programs and the shape of the product are Tequila's `WHOLE_PLACES` and `float_place`
//! (GPL-3.0). LarpCity 3a4abe1f (GPL-3.0-or-later) names them by their code and converts the index
//! before the product, as here. This file is a part of each program's cache key.
use crate::emit::bitcode::V;
use std::collections::{HashMap, HashSet};

/// By the program's hash; the twelve with a replacement are marked.
pub(super) const PROGRAMS: &[u64] = &[
    0x0494_59e0_c78e_0d50,
    0x06bb_6e72_8c7c_99bf,
    0x0873_f80d_d84a_3c5c, // replaced
    0x08e5_0a38_1bf0_a55d, // replaced
    0x0fa0_a1fc_b90a_8d21, // replaced
    0x130d_3d04_172e_5456,
    0x381b_0f53_73ee_35d4,
    0x381e_f164_94cc_782d, // replaced
    0x3b91_b8b7_fbd3_6f87,
    0x41d9_4341_5588_0e8a, // replaced
    0x47c4_6db3_87f3_0d7e, // replaced
    0x4be5_9685_cba3_5bdf,
    0x51ad_a146_938b_49a2, // replaced
    0x6254_3c14_e97e_7ed7,
    0x645f_9200_02a6_a43f, // replaced
    0x6d7f_e774_5ab9_c6d8, // replaced
    0x7168_dd78_1ca7_efb9,
    0x8e5d_070d_8d47_93ea, // replaced
    0xa647_8bc7_f371_1c07,
    0xbb85_ae39_b748_72a7,
    0xbe1e_7049_f0bd_75d0, // replaced
    0xc446_97c4_f620_d86e, // replaced
    0xd1dd_30f4_25ea_54d4,
    0xf8f7_1293_0c60_6707,
    0xfd83_93c7_f4e0_e3da,
];

/// Keys the programs of the list, and no other, by the rule as it is written here.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let selected = PROGRAMS.contains(&hash);
    if selected {
        f.0.update(b"whole-ray-record-places-v1");
        f.0.update(include_bytes!("whole_places.rs"));
    }
    selected
}

/// What the lowering of one of the programs has made so far on the way to a record's place. A
/// value is followed only as the instructions below give it: a modifier, a merge or any other step
/// between makes another value, and the title's own arithmetic stays.
#[derive(Default)]
pub struct Places {
    /// Integers turned into floats.
    whole: HashSet<V>,
    /// Products with one of them.
    rows: HashSet<V>,
    /// `width * y + x`, `y` or the width and `x` of [`Self::whole`].
    indices: HashSet<V>,
    /// The index by its product with 3.0.
    tripled: HashMap<V, V>,
}

impl Places {
    /// For the program being lowered ([`super::current_hash`]).
    pub fn of_current() -> Option<Self> {
        PROGRAMS.contains(&super::current_hash()).then(Self::default)
    }

    /// Instruction `name` made `r` of `xs`; `k` gives a float constant's value.
    pub fn follow(&mut self, name: &str, r: V, xs: &[V], k: impl Fn(V) -> Option<f32>) {
        match (name, xs) {
            ("v_cvt_f32_u32" | "v_cvt_f32_i32", _) => {
                self.whole.insert(r);
            }
            ("v_mul_f32" | "v_mul_legacy_f32", &[a, b]) => {
                for (a, b) in [(a, b), (b, a)] {
                    if k(a) == Some(3.0) && self.indices.contains(&b) {
                        self.tripled.insert(r, b);
                    }
                }
                if self.whole.contains(&a) || self.whole.contains(&b) {
                    self.rows.insert(r);
                }
            }
            ("v_add_f32", &[a, b]) => {
                if [(a, b), (b, a)].iter().any(|(a, b)| self.rows.contains(a) && self.whole.contains(b)) {
                    self.indices.insert(r);
                }
            }
            // a * b + c
            (_, &[a, b, c]) => {
                if self.whole.contains(&c) && (self.whole.contains(&a) || self.whole.contains(&b)) {
                    self.indices.insert(r);
                }
            }
            _ => {}
        }
    }

    /// The index `v` is three times of, where `v` is a record's place.
    pub fn index_of(&self, v: V) -> Option<V> {
        self.tripled.get(&v).copied()
    }
}
