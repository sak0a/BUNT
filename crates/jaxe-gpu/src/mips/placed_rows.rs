//! The first bytes of a loaded texture as the title placed them, for the one
//! title function that reads a texture's memory itself, with no layout
//! object (`tex_rows_u32_read_from_memory_q`, replaced in `apps/jaxe`
//! `mips.rs`): the rows its width field lets that function reach.
//!
//! [`super::memory_start`] rebuilds those bytes from the texture's host
//! image. A texture the hand-out could not put on the card whole (no console
//! layout known for its description, a description the host refuses, a level
//! not where the layout has it) has no image to rebuild them from, and the
//! title was stopped at the read (0x14404D956). Its rows are kept at the
//! hand-out, while the title's memory still holds them, and given instead.
//!
//! They are the very bytes the console's function reads, so they are right
//! for as long as nothing wrote the texture since its place. Only a resource
//! object lets the title's lists do that: the rows go for good when one is
//! made at the handle ([`Kept::forget`]), and with the handle.
//!
//! Peers do the same for every loaded texture (Clancy 9149bb68, whose
//! 13-texel wide texture was stopped so; all GPL-3.0-or-later). This is
//! Jaxe's own code.

use std::collections::HashMap;
use std::sync::Arc;

/// The rows kept, by handle (a value never used twice: its generation), under
/// the handles' lock.
#[derive(Default)]
pub(super) struct Kept {
    rows: HashMap<u64, Rows>,
}

struct Rows {
    bytes: Arc<[u8]>,
    /// `bytes` are all of the placement, not only its start.
    whole: bool,
}

impl Kept {
    /// Keeps the first `len` bytes of `placed`, the memory `handle` was
    /// placed with (all of it where it is shorter).
    pub(super) fn keep(&mut self, handle: u64, placed: &[u8], len: usize) {
        let bytes = &placed[..len.min(placed.len())];
        if bytes.is_empty() {
            return;
        }
        let whole = bytes.len() == placed.len();
        self.rows.insert(
            handle,
            Rows {
                bytes: bytes.into(),
                whole,
            },
        );
    }

    /// `handle` is released, or the title's lists may write its texture from
    /// here on.
    pub(super) fn forget(&mut self, handle: u64) {
        self.rows.remove(&handle);
    }

    /// The bytes kept for `handle`, if they answer a reader of `len` bytes:
    /// that many, or all the title placed. Never a part of what was asked
    /// for while the title's memory held more.
    pub(super) fn get(&self, handle: u64, len: usize) -> Option<Arc<[u8]>> {
        let rows = self.rows.get(&handle)?;
        (rows.whole || rows.bytes.len() >= len).then(|| rows.bytes.clone())
    }
}

#[cfg(test)]
mod tests;
