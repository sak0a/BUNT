use super::*;
use std::sync::Barrier;
use std::thread;

fn raw(i: usize, version: u32) -> View {
    let stride = 4 * (1 + (i as u32 % 4));
    let padding = i % 4;
    let base = (i % 3) * 4;
    let data: Vec<u32> = (0..base + padding + 64)
        .map(|p| version ^ ((i as u32) << 10) ^ (p as u32))
        .collect();
    View::from_structured(
        data.into_boxed_slice(),
        ((base + padding) * 4) as u64,
        0,
        256 / stride,
        stride,
    )
    .unwrap()
}

fn source() -> Source {
    let s = Source::new();
    s.publish((0..N).map(|i| (i, Some(raw(i, 0x3500_0000)))).collect())
        .unwrap();
    s
}

fn readback(scene: &Scene) -> Option<u32> {
    let root = scene.root();
    let mut image = vec![std::mem::MaybeUninit::new(u32::MAX); scene.bytes() / 4];
    scene.populate(&mut image);
    // SAFETY: all entries start initialized, populate writes only initialized words.
    let image = unsafe { image.assume_init_ref() };
    let slot = (root[1] & 1023) as usize;
    let (begin, width) = scene.views()[slot];
    let x = image[slot];
    let y = image[super::super::TABLE_COUNT + slot];
    assert_eq!([x, y], scene.rows()[slot]);
    if x == 0 || x == 0x3fff_ffff {
        return Some(0);
    }
    let i = (root[0].checked_mul(x)?.checked_add(y)?) / 4;
    if i >= width {
        return None;
    }
    image.get((begin + i) as usize).copied()
}

#[test]
fn old_payload_survives_same_shape_reuse() {
    let s = source();
    let pins = s.freeze().unwrap();
    let root = [3, 0xffff_ffff, 17, 5];
    let first = pins.materialize(root, true).unwrap();
    assert!(Arc::ptr_eq(&pins, &s.freeze().unwrap()));
    let old_id = pins.provenance();
    let pause = Barrier::new(2);
    thread::scope(|q| {
        let p = &pins;
        q.spawn(|| {
            pause.wait();
            pause.wait();
            let old = p.materialize(root, false).unwrap();
            assert_eq!(readback(&old), readback(&first));
            assert_eq!(old.rows()[1023], first.rows()[1023]);
            assert_eq!(old.root(), root);
            assert_eq!(first.root(), root);
            assert!(first.rows()[..1023].iter().all(|&row| row == [0, 0]));
        });
        pause.wait();
        s.publish(vec![(1023, Some(raw(1023, 0x3600_0000)))])
            .unwrap();
        pause.wait();
    });
    let second = s.freeze().unwrap();
    assert_eq!(old_id.0, second.provenance().0);
    assert_ne!(old_id.1, second.provenance().1);
    let latest = second.materialize(root, true).unwrap();
    // Metadata alone cannot distinguish these generations.
    assert_eq!(latest.rows(), first.rows());
    assert_ne!(readback(&latest), readback(&first));
    drop(s);
    drop(second);
    drop(pins);
    assert_eq!(readback(&first), Some(0x3500_0000 ^ (1023 << 10) ^ 15));
}

#[test]
fn no_cross_generation_splice_and_bounded_retention() {
    let s = source();
    let mut old = Vec::new();
    for version in 1..=MAX_GENERATIONS {
        old.push(s.freeze().unwrap());
        s.publish(vec![(0, Some(raw(0, version as u32))), (N - 1, None)])
            .unwrap();
    }
    assert!(s.freeze().is_none());
    old.remove(0);
    let f = s.freeze().unwrap();
    assert_eq!(
        readback(&f.materialize([0, 1023, 0, 1], true).unwrap()),
        Some(0)
    );
    assert_eq!(
        readback(&f.materialize([0, 0, 0, 15], true).unwrap()),
        Some(MAX_GENERATIONS as u32)
    );
    let other = Source::new().freeze().unwrap();
    assert_ne!(other.provenance().0, f.provenance().0);
    let locked = s.state.lock().unwrap();
    assert!(s.freeze().is_none());
    assert!(s.publish(vec![(0, None)]).is_none());
    drop(locked);
}

#[test]
fn refuse_unproved_sources_and_invalid_edits() {
    for (offset, first, count, stride) in [
        (0, 0, 0, 4),
        (1, 0, 1, 4),
        (0, u64::MAX, 1, 4),
        (0, 0, 1, 3),
        (0, 0, 2, 65536),
        (0, 0, 1, 0),
    ] {
        assert!(
            View::from_structured(vec![0; 4].into_boxed_slice(), offset, first, count, stride)
                .is_none()
        );
    }
    let s = source();
    let old = s.freeze().unwrap();
    for change in [
        vec![],
        vec![(0, None), (0, None)],
        vec![(1, None), (N, None)],
    ] {
        assert!(s.publish(change).is_none());
        assert!(Arc::ptr_eq(&old, &s.freeze().unwrap()));
    }
    for i in [65, u32::MAX, 1 << 30] {
        assert!(old.materialize([i, 0, 0, 15], true).is_none());
    }
    let mut guard = s.state.lock().unwrap();
    guard.cache = None;
    guard.stride[0].store(16, Relaxed);
    drop(guard);
    assert!(s.freeze().is_none());
    let mut guard = s.state.lock().unwrap();
    guard.stride[0].store(4, Relaxed);
    guard.made.get_mut().unwrap()[0] ^= 1;
    drop(guard);
    assert!(s.freeze().is_none());
    s.state.lock().unwrap().revision = u32::MAX;
    assert!(s.publish(vec![(3, None)]).is_none());
}

#[test]
fn single_reachable_slot_matches_full_for_every_slot() {
    let sealed = source().freeze().unwrap();
    let mut total = 0usize;
    for i in 0..N {
        let root = [3, 0xffff_fc00 | i as u32, 0, i as u32 & 15];
        let projected = sealed.materialize(root, true).unwrap();
        let slot = (root[1] & 1023) as usize;
        assert_eq!(i, slot);
        assert_eq!(projected.rows()[i], sealed.proof.pairs[i]);
        assert_eq!(
            projected
                .views()
                .iter()
                .filter(|&&(_, len)| len > 0)
                .count(),
            1
        );
        let (start, width) = projected.views()[slot];
        assert_eq!(start as usize, owner::LEGACY);
        total += width as usize * 4;
        if i % 127 == 0 || i == 1023 {
            let full = sealed.materialize(root, false).unwrap();
            let expected =
                0x3500_0000 ^ ((i as u32) << 10) ^ ((i % 3) * 4 + i % 4 + 3 * (1 + i % 4)) as u32;
            assert_eq!(readback(&projected), Some(expected));
            assert_eq!(readback(&full), Some(expected));
            assert_eq!(full.rows(), sealed.proof.pairs.as_ref());
        }
    }
    let full = sealed.materialize([3, 1023, 0, 15], false).unwrap();
    let short = sealed.materialize([3, 1023, 0, 15], true).unwrap();
    let overhead = owner::LEGACY * 4;
    println!(
        "full raw bytes incl padding {}, selected slot 1023 raw bytes {}, unpadded sum {}, retained fallback bytes {}, V2 bytes {}",
        full.bytes() - overhead,
        short.bytes() - overhead,
        total,
        overhead,
        super::super::BYTES
    );
}

#[test]
fn writer_and_publisher_cannot_observe_a_split_batch() {
    let s = Source::new();
    s.publish(vec![(0, Some(raw(0, 0))), (1, Some(raw(1, 0)))])
        .unwrap();
    let done = std::sync::atomic::AtomicBool::new(false);
    let latch = Barrier::new(2);
    thread::scope(|q| {
        q.spawn(|| {
            latch.wait();
            for generation in 1..=4096 {
                while s
                    .publish(vec![
                        (0, Some(raw(0, generation))),
                        (1, Some(raw(1, generation))),
                    ])
                    .is_none()
                {
                    thread::yield_now();
                }
            }
            done.store(true, std::sync::atomic::Ordering::Release);
        });
        latch.wait();
        let mut captured = 0;
        while !done.load(std::sync::atomic::Ordering::Acquire) || captured < 32 {
            if let Some(snapshot) = s.freeze() {
                let a = snapshot.rows[0].as_ref().unwrap();
                let b = snapshot.rows[1].as_ref().unwrap();
                assert_eq!(a.key >> 32, b.key >> 32);
                assert_eq!(a.raw.words[0], b.raw.words[0] ^ 1024 ^ 4);
                captured += 1;
            }
            thread::yield_now();
        }
    });
    let last = s.freeze().unwrap();
    assert_eq!(last.rows[0].as_ref().unwrap().raw.words[0], 4096);
}
#[test]
fn exact_memo_invalidation_includes_hidden_payload_changes() {
    use owner::Memo;
    let s = source();
    let before = s.freeze().unwrap();
    let a = Arc::new(before.materialize([2, 1, 7, 5], true).unwrap());
    let charged = a.bytes().next_multiple_of(65536);
    let memo = || Memo::new(a.clone(), 91, charged).unwrap();
    let other_root = before.materialize([3, 1, 0, 9], true).unwrap();
    let mut budget = charged + 9;
    assert_eq!(memo().consume(&other_root, &mut budget), Ok(Some(91)));
    assert_eq!(budget, 9);
    assert_eq!(memo().consume(&other_root, &mut budget), Err(()));
    assert!(Memo::new(a.clone(), 92, a.bytes() - 1).is_none());
    let full = before.materialize([2, 1, 7, 5], false).unwrap();
    assert_eq!(memo().consume(&full, &mut budget), Ok(None));
    let mut raw_changed = raw(1, 0x3500_0000);
    // A bit outside today's fetched word must invalidate the arena too.
    raw_changed.words[30] ^= 1;
    s.publish(vec![(1, Some(raw_changed))]).unwrap();
    let after = s.freeze().unwrap().materialize([2, 1, 7, 5], true).unwrap();
    assert_eq!(a.rows(), after.rows());
    assert_eq!(readback(&a), readback(&after));
    assert_eq!(memo().consume(&after, &mut budget), Ok(None));
    let mut another = raw(1, 0x3500_0000);
    another.stride = 4;
    s.publish(vec![(1, Some(another))]).unwrap();
    let altered = s.freeze().unwrap().materialize([2, 1, 7, 5], true).unwrap();
    assert_ne!(a.rows(), altered.rows());
    assert_eq!(memo().consume(&altered, &mut budget), Ok(None));
    assert_eq!(budget, 9);
}
#[test]
fn placed_structured_windows_use_real_origin_and_last_element() {
    // All dwords distinct. The backing starts at shadow byte zero, and this
    // structured view starts at (offset + first * stride) within that backing.
    // A native guest RAW view has byte stride 1 and is not representable here.
    let bytes = |n: u32| (0..n).map(|i| 0x3f00_0000 | i).collect::<Box<[u32]>>();
    for pad in 0..4 {
        let offset = 16 + pad * 4;
        let first = 5;
        let stride = 12;
        let count = 7;
        let start = (offset as u32 + first as u32 * stride) / 4;
        let end = start + count * stride / 4;
        let view = |n| View::from_structured(bytes(n), offset, first, count, stride);
        assert!(view(end - 1).is_none());
        let source = Source::new();
        source
            .publish(vec![(0, Some(raw(0, 0))), (1023, Some(view(end).unwrap()))])
            .unwrap();
        let frozen = source.freeze().unwrap();
        for project in [false, true] {
            let at = |i| frozen.materialize([i, u32::MAX, u32::MAX, 15], project);
            let scene = at(count - 1).unwrap();
            assert_eq!(scene.rows()[1023], [stride, (start & 3) * 4]);
            let (origin, width) = scene.views()[1023];
            assert_eq!(origin % 4, 0);
            assert_eq!(width, end - (start & !3));
            assert_eq!((origin + width) as usize * 4, scene.bytes());
            assert_eq!(readback(&scene), Some(0x3f00_0000 | (end - stride / 4)));
            assert!(at(count).is_none());
            assert!(at(u32::MAX).is_none());
        }
    }
    assert!(View::from_structured(bytes(512), 0, 0, 512, 4).is_some());
    assert!(View::from_structured(bytes(513), 4, 0, 512, 4).is_none());
    assert!(View::from_structured(bytes(513), 0, 0, 513, 4).is_none());
    assert!(View::from_structured(bytes(512), 0, 0, 8, 1).is_none());
    assert!(View::from_structured(bytes(512), u64::MAX - 3, 1, 1, 4).is_none());
}

#[test]
fn only_checked_retirement_returns_the_exclusive_arena() {
    use super::super::{ABI, Bank, Epoch, Lease, PINNED, Request, Route, Writer};
    use owner::{Memo, checked_completion};
    use std::{cell::Cell, rc::Rc};

    // Neither the arena nor the job can be cloned. Only counters are shared.
    struct Token(Rc<Cell<usize>>);
    impl Drop for Token {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    struct Private {
        scene: Arc<Scene>,
        arena: Token,
        slot: Rc<Cell<Option<Memo<Token>>>>,
        jobs_dropped: Rc<Cell<usize>>,
    }
    const EPOCH: Epoch = Epoch {
        heap: 1,
        version: 1,
    };
    // SAFETY: immutable scene, exclusive token, no native handles or mappings.
    unsafe impl Lease for Private {
        fn epoch(&self) -> Epoch {
            EPOCH
        }
        fn emit(&self, out: &mut Writer) -> bool {
            self.scene.emit(EPOCH, out)
        }
        fn retired(self: Box<Self>) {
            assert_eq!(self.jobs_dropped.get(), 1);
            let charge = self.scene.bytes().next_multiple_of(65536);
            assert!(
                self.slot
                    .replace(Memo::new(self.scene, self.arena, charge))
                    .is_none()
            );
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Case {
        Clean,
        Reject,
        Abandon,
        Panic,
        SignalFailed,
        Lost,
        Unexpected,
        Diagnostics,
    }
    use Case::*;
    let scene = Arc::new(
        source()
            .freeze()
            .unwrap()
            .materialize([1, 0, 0, 15], true)
            .unwrap(),
    );
    for case in [
        Clean,
        Reject,
        Abandon,
        Panic,
        SignalFailed,
        Lost,
        Unexpected,
        Diagnostics,
    ] {
        let arenas = Rc::new(Cell::new(0));
        let jobs = Rc::new(Cell::new(0));
        let slot = Rc::new(Cell::new(None));
        let owner = Box::new(Private {
            scene: scene.clone(),
            arena: Token(arenas.clone()),
            slot: slot.clone(),
            jobs_dropped: jobs.clone(),
        });
        let req = Request {
            epoch: EPOCH,
            manifest: ABI,
            ps_bytes: PINNED,
            budget_bytes: usize::MAX,
            variant_verified: true,
            exclusive_direct: true,
            indirect: false,
            async_use: false,
        };
        let mut bank = Bank::new();
        let route = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bank.submit(
                req,
                owner,
                |_| (case != Reject).then(|| Token(jobs.clone())),
                |_| {
                    assert!(case != Panic, "simulated post-install panic");
                    case != SignalFailed
                },
            )
        }));
        assert!(slot.take().is_none());
        if case == Reject {
            assert_eq!(route.unwrap(), Route::Original);
            assert!(bank.retire(|_| unreachable!()));
            assert_eq!((arenas.get(), jobs.get()), (1, 0));
            continue;
        }
        match case {
            Panic => assert!(route.is_err()),
            SignalFailed => assert_eq!(route.unwrap(), Route::Stop),
            _ => {
                assert_eq!(route.unwrap(), Route::Submitted);
                assert!(!bank.retire(|_| 0));
            }
        }
        assert!(slot.take().is_none());
        assert_eq!((arenas.get(), jobs.get()), (0, 0));
        match case {
            Clean => {
                assert!(bank.retire(|_| checked_completion(|| 1, || true)));
                let memo = slot.take().unwrap();
                assert!(bank.retire(|_| unreachable!()));
                assert!(slot.take().is_none());
                let mut budget = scene.bytes().next_multiple_of(65536);
                let arena = memo.consume(&scene, &mut budget).unwrap().unwrap();
                assert_eq!((budget, arenas.get(), jobs.get()), (0, 0, 1));
                drop(arena);
                assert_eq!(arenas.get(), 1);
                continue;
            }
            Lost => assert!(!bank.retire(|_| u64::MAX)),
            Unexpected => assert!(!bank.retire(|_| 2)),
            Diagnostics => assert!(!bank.retire(|_| checked_completion(|| 1, || false))),
            _ => (),
        }
        if case != Abandon {
            assert!(bank.stopped());
            assert!(!bank.retire(|_| 1));
        }
        drop(bank);
        assert!(slot.take().is_none());
        assert_eq!((arenas.get(), jobs.get()), (0, 0));
    }
}
// The first slot's missing second word is identical to alignment padding in
// the shorter case. Bytes and metadata match. SRV bounds still must match.
#[test]
fn view_limits_are_part_of_the_key() {
    use owner::Memo;
    let build = |words: Vec<u32>| {
        let mut v = Vec::new();
        for w in [words, vec![8]] {
            v.push(Slot::Raw {
                stride: 4,
                shift: 0,
                words: w.into_boxed_slice(),
            });
        }
        v.resize_with(N, || Slot::Null);
        Arc::new(owner::seal(v, [0, 0, 0, 15]).unwrap())
    };
    let a = build(vec![1]);
    let b = build(vec![1, 0]);
    assert_eq!(a.rows(), b.rows());
    assert_eq!(a.bytes(), b.bytes());
    assert_ne!(a.views(), b.views());
    let charge = a.bytes();
    let mut budget = charge;
    assert_eq!(
        Memo::new(a, 1, charge).unwrap().consume(&b, &mut budget),
        Ok(None)
    );
    assert_eq!(budget, charge);
}

#[test]
fn controlled_upload_accounting() {
    use owner::Memo;
    for period in [1, 16, 64] {
        let source = source();
        let mut cache: Option<Memo<usize>> = None;
        let (mut misses, mut cold, mut written) = (0, 0, 0);
        for sequence in 0..64 {
            if sequence % period == 0 {
                source
                    .publish(vec![(1023, Some(raw(1023, 0x3500_0000 ^ sequence)))])
                    .unwrap();
            }
            let scene = Arc::new(
                source
                    .freeze()
                    .unwrap()
                    .materialize([sequence % 15, u32::MAX, 0, 15], true)
                    .unwrap(),
            );
            let bytes = scene.bytes();
            let charge = bytes.next_multiple_of(65536);
            let mut budget = charge;
            let reusable = cache
                .take()
                .and_then(|v| v.consume(&scene, &mut budget).unwrap());
            cold += bytes;
            if reusable.is_none() {
                written += bytes;
                misses += 1;
                assert_eq!(sequence % period, 0);
                assert_eq!(budget, charge);
            } else {
                assert_ne!(sequence % period, 0);
                assert_eq!(budget, 0);
            }
            // Model a fully checked completion, using a token instead of a device.
            cache = Memo::new(scene, bytes, charge);
        }
        assert_eq!(misses, 64 / period);
        assert_eq!(written * period as usize, cold);
        println!(
            "period {period}, misses {misses}/64, uncached arena bytes {cold}, modeled arena writes {written}, separate V2 writes {}",
            super::super::BYTES * 64
        );
    }
}
