//! The first use of a texture that shares memory in the alias pool (`crate::poolheap`).
//!
//! D3D12 asks that a target or a depth texture placed in a heap is cleared, discarded or copied
//! into whole before anything else uses it (`ID3D12Device::CreatePlacedResource`; the DISCARD flag
//! of a texture barrier is there "to initialize compression metadata as part of a barrier that
//! activates an aliased resource"). Until then what the card keeps beside the texels, how they are
//! compressed, is whatever stood in that memory. A texture with memory of its own comes ready. The
//! title, whose console asks nothing of the sort, takes some members of its pool into use with a
//! barrier from the undefined layout and no discard.
//!
//! Clancy (ka1qux, 6944a2dd and 848fdc1f, GPL-3.0-or-later) found it, and measured it: on an
//! RX 7800 XT with a budget of 8 GB the device was lost at the world's first frames in 12 of 62
//! runs with the pool shared, in none of 25 with every member discarded once. There, and in
//! LarpCity after it (a4d7f55), a list of the layer's discards a new member ahead of the whole
//! submission that uses it first. LarpCity leaves that off, as a member that shares the memory may
//! still be in use at the start of that submission.
//!
//! Here the title's own barrier does it. A member is made in no layout, so the first barrier that
//! names it leaves the undefined one, and at that barrier the title has put every resource that
//! shares a page with it out of use. That barrier is given the flag, for the subresources no
//! submitted list has taken into use before. Nothing is lost by it: nobody has written the texture
//! yet. (One the title's events fill, `HostTexture::fed`, is filled ahead of the lists and left
//! alone.) A list recorded before the first one is submitted gives it as well, for either may be
//! the one the card runs first.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::{LAYOUT_UNDEFINED, Read, SYNC_ALL, SYNC_NONE, subresource_in_range};
use crate::host::HostList;

/// `D3D12_TEXTURE_BARRIER_FLAG_DISCARD`.
const DISCARD: u32 = 1;

/// `JAXE_ALIAS_INIT` (on; `0` or `off`: the title's barriers go as they are).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "JAXE_ALIAS_INIT",
        "a texture that shares memory is discarded at the barrier that first takes it into use",
    )
}

/// The subresources of a texture that no submitted list has taken into use yet.
pub(crate) struct FirstUse {
    /// Whether there are any. Never set again once cleared.
    left: AtomicBool,
    /// By flattened subresource.
    each: Mutex<Vec<bool>>,
}

impl FirstUse {
    /// Of a texture with memory of its own.
    pub(crate) const fn over() -> FirstUse {
        FirstUse {
            left: AtomicBool::new(false),
            each: Mutex::new(Vec::new()),
        }
    }

    /// Of a texture of `shape` (levels, slices, planes) just placed in a heap others are in.
    pub(crate) fn to_come(shape: [u32; 3]) -> FirstUse {
        FirstUse {
            left: AtomicBool::new(true),
            each: Mutex::new(vec![true; shape.iter().product::<u32>() as usize]),
        }
    }

    fn each(&self) -> std::sync::MutexGuard<'_, Vec<bool>> {
        self.each.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a barrier over the range `sub` is the first use of any of it, in a list that `took`
    /// a subresource into use before.
    fn at(&self, shape: [u32; 3], sub: [u32; 6], took: impl Fn(u32) -> bool) -> bool {
        self.left.load(Ordering::Relaxed)
            && (0u32..)
                .zip(self.each().iter())
                .any(|(i, &left)| left && subresource_in_range(shape, sub, i) && !took(i))
    }

    /// A submitted list leaves the range `sub` in host layout `layout`: it has taken it into use,
    /// unless it only put it out of use.
    pub(crate) fn stated(&self, shape: [u32; 3], sub: [u32; 6], layout: u32) {
        if layout == LAYOUT_UNDEFINED || !self.left.load(Ordering::Relaxed) {
            return;
        }
        let mut each = self.each();
        for (i, left) in (0u32..).zip(each.iter_mut()) {
            *left &= !subresource_in_range(shape, sub, i);
        }
        if !each.contains(&true) {
            self.left.store(false, Ordering::Relaxed);
            *each = Vec::new();
        }
    }
}

/// Gives the texture barriers in `read`, about to be recorded in `list`, the discard where they
/// first take a texture that shares memory into use (module comment).
pub(super) fn discard(list: &HostList, read: &mut Read) {
    let mut given = 0;
    for (t, says) in read.textures.iter_mut().zip(read.says.iter_mut()) {
        if t.layout[0] != LAYOUT_UNDEFINED || t.layout[1] == LAYOUT_UNDEFINED || t.flags & DISCARD != 0 {
            continue;
        }
        let copy = &read.copies[says.0];
        if copy.first_use().at(copy.shape(), t.sub, |i| list.took_into_use(copy, i)) && !copy.fed() {
            t.flags |= DISCARD;
            // It writes what the card keeps beside the texels, so it waits for whoever had the memory before.
            // (`Read::texture` leaves the title's NONE to a depth texture with unordered access.)
            if t.sync[0] == SYNC_NONE {
                t.sync[0] = SYNC_ALL;
            }
            // It writes the texture, for the order between the host queues.
            says.3 = true;
            given += 1;
        }
    }
    if given != 0 {
        static ALL: AtomicU64 = AtomicU64::new(0);
        let before = ALL.fetch_add(given, Ordering::Relaxed);
        // (At each doubling: a layout has some hundreds.)
        if before == 0 || (before + given).ilog2() != before.ilog2() {
            tracing::info!(
                barriers = before + given,
                "alias pool: textures that share memory taken into use for the first time without a discard were given one \
                 (JAXE_ALIAS_INIT=0 leaves it out), since the start"
            );
        }
    }
}

#[cfg(test)]
mod tests;
