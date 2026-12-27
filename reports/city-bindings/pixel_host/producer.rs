// Included inside the generated "real" module, with the original writer
// bodies. The private RAM mappings below model distinct t255/t253 tables.
use super::{COUNT, Epoch, Lease, Writer};
use std::sync::atomic::{AtomicU8, AtomicU32};
enum View {
    Constant(()),
}
fn host_is_amd_vendor() -> bool {
    true
}
struct Mirror {
    strides: Option<((), (), usize)>,
    strides_held: Box<[AtomicU32]>,
}
pub struct Frozen {
    epoch: Epoch,
    null_from: Option<usize>,
    stride: Box<[AtomicU32]>,
    shift: Box<[AtomicU8]>,
}
// SAFETY: all writers and mapping pointers have been dropped. These CPU
// shadows are unique to this fixture. There are no live device resources.
unsafe impl Lease for Frozen {
    fn epoch(&self) -> Epoch {
        self.epoch
    }
    fn emit(&self, out: &mut Writer) -> bool {
        out.frozen_mirrors(self.epoch, &self.stride, &self.shift, self.null_from)
    }
}
pub fn make(epoch: Epoch) -> (Frozen, Vec<u32>, Vec<u32>) {
    assert_eq!(
        (SLOT_STRIDES, SLOT_SHIFTS, SLOT_STRIDES_COUNT),
        (255, 253, COUNT as u32)
    );
    let mut x = vec![0u32; COUNT];
    let mut y = vec![0u32; COUNT];
    let null_from = (epoch.version == 2).then_some(COUNT - 4096);
    let used = null_from.unwrap_or(COUNT);
    let mirror = Mirror {
        strides: Some(((), (), x.as_mut_ptr() as usize)),
        strides_held: (0..used).map(|_| AtomicU32::new(0)).collect(),
    };
    let shifts = Shifts::new(y.as_mut_ptr());
    for i in 0..used as u32 {
        let u = i
            .wrapping_mul(2654435761)
            .wrapping_add(epoch.version as u32);
        let shift = raw_window(0, (u >> 8) as u64, 1, 4).unwrap().2;
        let (stride, view, shift) = match u % 16 {
            0 => (None, None, 0),
            1 => (None, Some(View::Constant(())), 0),
            2 => (None, None, SHIFT_STRUCTURE),
            3 => (Some(u32::MAX), None, shift),
            4 => (Some(1u32 << 31), None, shift),
            _ => (Some(u), None, shift),
        };
        // Include partial writes, reuse, and repeated identical writes.
        if i % 7 == 0 {
            mirror.write(i, Some(4), None);
            write_shift(Some(&shifts), i, 12);
        }
        mirror.write(i, stride, view.as_ref());
        write_shift(Some(&shifts), i, shift);
        if i % 11 == 0 {
            write_shift(Some(&shifts), i, shift);
            mirror.write(i, stride, view.as_ref());
        }
    }
    let frozen = Frozen {
        epoch,
        null_from,
        stride: mirror.strides_held,
        shift: shifts.held,
    };
    // Only the offline oracle reads the private mappings after final writes.
    assert!(x.contains(&SLOT_STRIDE_CBV) && x.contains(&u32::MAX));
    for v in [0, 4, 8, 12, SHIFT_STRUCTURE] {
        assert!(y.contains(&v));
    }
    (frozen, x, y)
}

pub fn truncated(epoch: Epoch, issue: &str) -> Frozen {
    let shifts: Box<[AtomicU8]> = (0..COUNT).map(|_| AtomicU8::new(0)).collect();
    if issue == "tail_write" {
        shifts[COUNT - 1].store(4, std::sync::atomic::Ordering::Relaxed);
    }
    if issue == "out_of_domain" {
        shifts[0].store(7, std::sync::atomic::Ordering::Relaxed);
    }
    let null_from = match issue {
        "uncertified" => None,
        "wrong" => Some(2),
        _ => Some(1),
    };
    Frozen {
        null_from,
        epoch,
        stride: if issue == "empty" {
            Box::new([])
        } else {
            Box::new([AtomicU32::new(1)])
        },
        shift: if issue == "short" {
            Box::new([])
        } else {
            shifts
        },
    }
}
