// Generated into private scratch. No live mappings, CI game files or GPU calls.
mod capture;
mod writer {
    use crate::capture::{self, N};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, Mutex};
    use std::thread;

    mod jaxe_shader {
        pub(super) mod emit {
            pub const SLOT_STRIDES_COUNT: u32 = 1025;
            pub const SLOT_STRIDE_CBV: u32 = 0x3fff_ffff;
            pub fn host_is_amd_vendor() -> bool {
                true
            }
        }
    }

    // +SHIFTS

    enum View {
        Constant(),
    }

    struct HostHeap {
        made: Mutex<Vec<u64>>,
        strides_held: Box<[AtomicU32]>,
        shifts: Option<((), u64, Arc<Shifts>)>,
        strides: Option<((), u64, usize)>,
        sampler: bool,
        count: u32,
        dynamic_base: u32,
    }

    impl HostHeap {
        // +METHODS
        fn note(&self, index: u32, stride: Option<u32>, view: Option<View>) {
            // +STRIDE
        }
        fn observed(&self, index: usize) -> [u32; 2] {
            [
                self.strides_held[index].load(Relaxed),
                u32::from(self.shifts.as_ref().unwrap().2.held[index].load(Relaxed)),
            ]
        }
    }

    pub fn exercise() {
        let mut stride_mapping = [0u32; N + 1];
        let mut shift_mapping = [0u32; N + 1];
        let mut h = HostHeap {
            made: Mutex::new(vec![0; N]),
            strides_held: (0..N).map(|_| AtomicU32::new(0)).collect(),
            shifts: Some(((), 0, Arc::new(Shifts::new(shift_mapping.as_mut_ptr())))),
            strides: Some(((), 0, stride_mapping.as_mut_ptr() as usize)),
            sampler: false,
            count: N as u32,
            dynamic_base: N as u32 + 1,
        };
        let empty = h.capture_prefix().unwrap();
        assert_eq!(empty.pairs.as_slice(), &[[0, 0]; N]);
        assert_eq!(empty.keys.as_slice(), &[0; N]);
        assert!(empty.heap > 0 && empty.serial > empty.heap);
        assert!(
            capture::Identity::new()
                .capture(
                    &h.made,
                    &h.strides_held[..N - 1],
                    &h.shifts.as_ref().unwrap().2.held
                )
                .is_none()
        );
        assert!(
            capture::Identity::new()
                .capture(
                    &h.made,
                    &h.strides_held,
                    &h.shifts.as_ref().unwrap().2.held[..N - 1]
                )
                .is_none()
        );
        h.sampler = true;
        assert!(h.capture_prefix().is_none());
        h.sampler = false;
        h.count -= 1;
        assert!(h.capture_prefix().is_none());
        h.count += 1;
        h.dynamic_base = h.count;
        assert!(h.capture_prefix().is_none());
        h.dynamic_base += 1;
        let absent = h.strides.take();
        assert!(h.capture_prefix().is_none());
        h.strides = absent;
        let shifts = h.shifts.take();
        assert!(h.capture_prefix().is_none());
        h.shifts = shifts;
        let last = N - 1;
        let slot = last as u32;
        for i in 0..N {
            let mut made = h.made.lock().unwrap();
            made[i] = 1 << 32 | i as u64;
            h.note(i as u32, Some(4), None);
            h.title_shift(i as u32, 4);
        }
        // Force a reader in the publication gap in BOTH store orders.
        // Old independent loads observe [8,4] each time. The new path
        // rejects without waiting for the writer to release the lock.
        for first in [true, false] {
            let mut guard = h.made.lock().unwrap();
            if first {
                h.note(slot, Some(8), None);
            } else {
                h.title_shift(slot, 4);
            }
            thread::scope(|s| {
                s.spawn(|| {
                    assert_eq!(h.observed(last), [8, 4]);
                    assert!(h.capture_prefix().is_none());
                })
                .join()
                .unwrap();
            });
            if first {
                h.title_shift(slot, 8);
            } else {
                h.note(slot, Some(4), None);
            }
            guard[last] += 1 << 32;
            drop(guard);
            let fresh = h.capture_prefix().unwrap();
            assert!(fresh.heap == empty.heap && fresh.serial > empty.serial);
            assert_eq!(fresh.pairs[last], if first { [8, 8] } else { [4, 4] });
        }
        assert_eq!(empty.pairs[last], [0, 0]);
        // A held maker lock is insufficient evidence of an entire range.
        {
            let outer = capture::Copying::begin();
            {
                let _nested = capture::Copying::begin();
                assert!(h.capture_prefix().is_none());
            }
            assert!(h.capture_prefix().is_none());
            drop(outer);
        }
        let stable = h.capture_prefix().unwrap();
        // Force slot reuse across observed changes, with an independent reader.
        let mut previous = stable.serial;
        thread::scope(|s| {
            let hw = &h;
            s.spawn(move || {
                for i in 4..=65_539u64 {
                    let mut keys = hw.made.lock().unwrap();
                    let n = (i as u32 % 3 + 1) * 4;
                    hw.note(slot, Some(n), None);
                    hw.title_shift(slot, n);
                    keys[last] = i << 32 | slot as u64;
                }
            });
            for _ in 0..4096 {
                if let Some(copy) = h.capture_prefix() {
                    let n = copy.pairs[last][0];
                    assert_eq!(n, copy.pairs[last][1]);
                    assert!(copy.serial > previous);
                    previous = copy.serial;
                    let generation = copy.keys[last] >> 32;
                    if generation >= 4 {
                        assert_eq!(n, (generation as u32 % 3 + 1) * 4);
                    }
                }
            }
        });
        let latest = h.capture_prefix().unwrap();
        assert_eq!(latest.keys[last] >> 32, 65_539);
        assert_eq!(
            latest.pairs[last],
            [stride_mapping[last], shift_mapping[last]]
        );
        assert_eq!(stable.pairs[last], [4, 4]);
        for key in [0, u64::from(u32::MAX)] {
            h.made.lock().unwrap()[last] = key;
            assert!(h.capture_prefix().is_none());
        }
        {
            let mut guard = h.made.lock().unwrap();
            guard[last] = 9 << 32;
            h.note(slot, None, Some(View::Constant()));
            h.title_shift(slot, 0x80);
        }
        assert_eq!(h.capture_prefix().unwrap().pairs[last], [0x3fff_ffff, 0x80]);
        let s = h.shifts.as_ref().unwrap().2.as_ref();
        write_shift(Some(s), N as u32, 12);
        assert!(h.capture_prefix().is_some());
        write_shift(Some(s), slot, 4);
        assert!(h.capture_prefix().is_none());
        // A u32 outside the shadow domain may truncate to a valid byte.
        let mut storage = [0; N + 1];
        h.shifts = Some(((), 0, Arc::new(Shifts::new(storage.as_mut_ptr()))));
        assert_ne!(h.capture_prefix().unwrap().heap, empty.heap);
        h.title_shift(slot, 260);
        assert_eq!(storage[last], 260);
        assert_eq!(h.observed(last)[1], 4);
        assert!(h.capture_prefix().is_none());
        h.title_shift(slot, 4);
        assert!(h.capture_prefix().is_none());
        let mut storage2 = [0; N + 1];
        h.shifts = Some(((), 0, Arc::new(Shifts::new(storage2.as_mut_ptr()))));
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        assert!(
            std::panic::catch_unwind(|| {
                let _guard = h.made.lock().unwrap();
                panic!("simulated partial maker");
            })
            .is_err()
        );
        std::panic::set_hook(hook);
        assert!(h.capture_prefix().is_none());
        capture::exhaustion();
        println!("PASS 1024 slots, 65536 rewrites, 4096 concurrent attempts, two forced gaps");
        println!(
            "PASS nested copies, missing mirrors, stale keys, staging, truncation, exhaustion and poison"
        );
    }
}
fn main() {
    writer::exercise();
}
