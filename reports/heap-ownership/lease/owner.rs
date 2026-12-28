//! Moved CPU input for one exact raw-buffer PS. No descriptors or D3D handles.
use super::{COUNT, Epoch, TABLE_COUNT, Writer};

pub(crate) enum Slot {
    Null,
    Raw {
        stride: u32,
        shift: u32,
        words: Box<[u32]>,
    },
}

pub(crate) struct Scene {
    root: [u32; 4],
    rows: Vec<[u32; 2]>,
    // One raw view per live slot, indexed by dword relative to the single
    // owned upload arena. Zero length denotes an actual null descriptor.
    views: Vec<(u32, u32)>,
    payload: Vec<u32>,
}

pub(crate) const LEGACY: usize = 2 * TABLE_COUNT;

pub(crate) fn seal(slots: Vec<Slot>, b0: [u32; 4]) -> Option<Scene> {
    if slots.len() != COUNT {
        return None;
    }
    let mut scene = Scene {
        root: b0,
        rows: Vec::new(),
        views: Vec::new(),
        payload: Vec::new(),
    };
    scene.rows.try_reserve_exact(COUNT).ok()?;
    scene.views.try_reserve_exact(COUNT).ok()?;
    let capacity = slots.iter().try_fold(0usize, |n, slot| match slot {
        Slot::Null => Some(n),
        Slot::Raw { words, .. } if (1..=512).contains(&words.len()) => {
            n.checked_next_multiple_of(4)?.checked_add(words.len())
        }
        _ => None,
    })?;
    scene.payload.try_reserve_exact(capacity).ok()?;
    for (i, slot) in slots.into_iter().enumerate() {
        let Slot::Raw {
            stride,
            shift,
            words,
        } = slot
        else {
            scene.rows.push([0, 0]);
            scene.views.push((0, 0));
            continue;
        };
        if !matches!(words.len(), 1..=512)
            || !matches!(shift, 0 | 4 | 8 | 12)
            || !(4..=65536).contains(&stride)
            || stride % 4 != 0
        {
            return None;
        }
        let count = u32::try_from(words.len()).ok()?;
        if i == (b0[1] & 1023) as usize {
            // Refuse the overflow and clamp paths, even where shader arithmetic
            // could fold them back into range.
            let byte = b0[0].checked_mul(stride)?.checked_add(shift)?;
            if byte / 4 >= count {
                return None;
            }
        }
        let start = scene.payload.len().checked_next_multiple_of(4)?;
        scene.payload.resize(start, 0);
        scene.rows.push([stride, shift]);
        scene
            .views
            .push((u32::try_from(LEGACY.checked_add(start)?).ok()?, count));
        scene.payload.extend_from_slice(&words);
    }
    Some(scene)
}

impl Scene {
    pub(crate) fn root(&self) -> [u32; 4] {
        self.root
    }
    pub(crate) fn rows(&self) -> &[[u32; 2]] {
        &self.rows
    }
    pub(crate) fn views(&self) -> &[(u32, u32)] {
        &self.views
    }
    pub(crate) fn bytes(&self) -> usize {
        (LEGACY + self.payload.len()) * size_of::<u32>()
    }

    // One sealed source for both original arrays and the V2 Writer. The
    // GPU upload destination is write-only. No pointer into it escapes.
    pub(crate) fn populate(&self, out: &mut [std::mem::MaybeUninit<u32>]) {
        assert_eq!(size_of_val(out), self.bytes());
        out[COUNT..TABLE_COUNT].fill(std::mem::MaybeUninit::new(0));
        out[TABLE_COUNT + COUNT..LEGACY].fill(std::mem::MaybeUninit::new(0));
        for (i, &[x, y]) in self.rows().iter().enumerate() {
            out[i].write(x);
            out[TABLE_COUNT + i].write(y);
        }
        for (dst, word) in out[LEGACY..].iter_mut().zip(&self.payload) {
            dst.write(*word);
        }
    }
    pub(crate) fn emit(&self, epoch: Epoch, writer: &mut Writer) -> bool {
        self.rows()
            .iter()
            .enumerate()
            .all(|(i, &[x, y])| writer.pair(epoch, i as u32, x, y))
    }
}

// Check the diagnostic interval after fetching completion and before
// allowing the bank to release anything, even for an apparent success.
pub(crate) fn checked_completion(
    fence: impl FnOnce() -> u64,
    healthy: impl FnOnce() -> bool,
) -> u64 {
    let value = fence();
    if healthy() { value } else { u64::MAX }
}
