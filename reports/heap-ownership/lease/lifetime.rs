//! Exercise the real Scene, Writer and V2 Bank without D3D12 execution.
use super::*;
use owner::{Scene, Slot, seal};
use std::cell::Cell;
use std::rc::Rc;

fn raw(n: usize, stride: u32, shift: u32) -> Slot {
    Slot::Raw {
        stride,
        shift,
        words: (0..n as u32).map(|w| w ^ 0xa500_0000).collect(),
    }
}
fn slots(last: Slot) -> Vec<Slot> {
    let mut list = Vec::new();
    list.resize_with(COUNT - 1, || Slot::Null);
    list.push(last);
    list
}

#[test]
fn masked_slot_reads_last_word_in_sealed_arena() {
    let mut entries = slots(raw(512, 4, 12));
    entries[0] = raw(1, 4, 0);
    let b0 = [508, u32::MAX, 0, 15];
    let scene = seal(entries, b0).unwrap();
    let mut upload = vec![std::mem::MaybeUninit::new(u32::MAX); scene.bytes() / 4];
    scene.populate(&mut upload);
    // SAFETY: the entire backing was initialized to a sentinel above.
    let upload = upload
        .into_iter()
        .map(|w| unsafe { w.assume_init() })
        .collect::<Vec<_>>();
    let selected = scene.root()[1] as usize & 1023;
    assert_eq!(selected, COUNT - 1);
    let [stride, shift] = scene.rows()[selected];
    let (base, n) = scene.views()[selected];
    assert_eq!(base as usize, owner::LEGACY + 4);
    assert_eq!(n, 512);
    assert_eq!(upload[selected], stride);
    assert_eq!(upload[TABLE_COUNT + selected], shift);
    let word = (b0[0] * stride + shift) / 4;
    assert_eq!(upload[(base + word) as usize], 0xa500_01ff);
    assert!(upload[COUNT..TABLE_COUNT].iter().all(|&x| x == 0));
    assert!(
        upload[TABLE_COUNT + COUNT..owner::LEGACY]
            .iter()
            .all(|&x| x == 0)
    );
    assert_eq!(scene.views()[1], (0, 0));
    assert_eq!(scene.rows()[1], [0, 0]);
    assert_eq!(scene.rows()[0], [4, 0]);
}

#[test]
fn incomplete_malformed_overflow_or_unsupported_views_refuse() {
    let root = [0, 1023, 0, 15];
    for bad in [
        raw(0, 4, 0),
        raw(513, 4, 0),
        raw(4, 4, 128),
        raw(4, 3, 0),
        raw(1, 4, 4),
        raw(1, 65540, 0),
        raw(2, 0, 0),
        raw(1, 4, 1),
    ] {
        assert!(seal(slots(bad), root).is_none());
    }
    let mut short = slots(Slot::Null);
    short.pop();
    assert!(seal(short, root).is_none());
    let mut excess = slots(Slot::Null);
    excess.push(Slot::Null);
    assert!(seal(excess, root).is_none());
    for idx in [512, 1 << 30, u32::MAX] {
        assert!(seal(slots(raw(512, 4, 0)), [idx, 1023, 0, 15]).is_none());
    }
    let scene = seal(slots(Slot::Null), [u32::MAX, 1023, 0, 15]).unwrap();
    assert_eq!(scene.rows()[1023], [0, 0]);
    assert_eq!(scene.bytes(), 2 * TABLE_COUNT * 4);
}

struct Held(Rc<Cell<usize>>);
impl Drop for Held {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

struct Mock {
    epoch: Epoch,
    scene: Scene,
    _resources: [Held; 6],
}
// SAFETY: no native resources, only private, moved buffers and lifetime sentinels.
unsafe impl Lease for Mock {
    fn epoch(&self) -> Epoch {
        self.epoch
    }
    fn emit(&self, out: &mut Writer) -> bool {
        self.scene.emit(self.epoch, out)
    }
}
fn fixture(id: u64, deaths: Rc<Cell<usize>>) -> (Request<'static>, Box<Mock>) {
    let epoch = Epoch {
        heap: id,
        version: id,
    };
    let r = Request {
        epoch,
        manifest: ABI,
        ps_bytes: PINNED,
        budget_bytes: usize::MAX,
        variant_verified: true,
        exclusive_direct: true,
        indirect: false,
        async_use: false,
    };
    let owner = Box::new(Mock {
        epoch,
        scene: seal(slots(raw(20, 12, 8)), [3, 1023, 0, 3]).unwrap(),
        _resources: std::array::from_fn(|_| Held(deaths.clone())),
    });
    (r, owner)
}

#[test]
fn pending_retains_all_resources_and_prevents_reuse() {
    let deaths = Rc::new(Cell::new(0));
    let (req, owner) = fixture(1, deaths.clone());
    let mut bank = Bank::<Held>::new();
    assert_eq!(
        bank.submit(
            req,
            owner,
            |pairs| {
                assert_eq!(pairs.len(), 1024);
                assert!(pairs[..1023].iter().all(|&v| v == [0, 0]));
                assert_eq!(pairs[1023], [12, 8]);
                Some(Held(deaths.clone()))
            },
            |_| true
        ),
        Route::Submitted
    );
    assert!(!bank.retire(|_| 0));
    let (r, other) = fixture(2, Default::default());
    assert_eq!(
        bank.submit(r, other, |_| panic!(), |_| panic!()),
        Route::Original
    );
    assert_eq!(deaths.get(), 0);
    assert!(bank.retire(|_| 1));
    assert!(bank.retire(|_| panic!()));
    assert_eq!(deaths.get(), 7);
    let (r, other) = fixture(1, Default::default());
    assert_eq!(
        bank.submit(r, other, |_| panic!(), |_| panic!()),
        Route::Original
    );
}

#[test]
fn uncertain_submission_panic_or_device_loss_permanently_pins_owner() {
    for fault in 0..5 {
        let deaths = Rc::new(Cell::new(0));
        let (r, lease) = fixture(1, deaths.clone());
        let mut b = Bank::<Held>::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            b.submit(
                r,
                lease,
                |_| Some(Held(deaths.clone())),
                |_| {
                    assert_ne!(fault, 0, "simulated panic after binding");
                    fault != 1
                },
            )
        }));
        match fault {
            0 => assert!(result.is_err()),
            1 => assert_eq!(result.unwrap(), Route::Stop),
            2 => assert!(!b.retire(|_| u64::MAX)),
            3 => assert!(!b.retire(|_| 2)),
            _ => assert_eq!(b.health(result.unwrap(), false), Route::Stop),
        }
        let (req, other) = fixture(2, Default::default());
        assert_eq!(
            b.submit(req, other, |_| panic!(), |_| panic!()),
            Route::Stop
        );
        assert!(!b.retire(|_| 1));
        drop(b);
        assert_eq!(deaths.get(), 0);
    }
}

#[test]
fn failed_creation_releases_unsubmitted_owner_and_rejects_wrong_shader() {
    let mut b = Bank::<Held>::new();
    let deaths = Rc::new(Cell::new(0));
    let (req, owner) = fixture(1, deaths.clone());
    assert_eq!(
        b.submit(req, owner, |_| None, |_| panic!()),
        Route::Original
    );
    assert_eq!(deaths.get(), 6);
    let (mut req, owner) = fixture(2, deaths.clone());
    req.ps_bytes = &[0];
    assert_eq!(
        b.submit(req, owner, |_| panic!(), |_| panic!()),
        Route::Original
    );
    assert_eq!(deaths.get(), 12);
    assert!(b.retire(|_| panic!()));
}

#[test]
fn failure_observed_during_fence_read_keeps_owner() {
    let mut b = Bank::<Held>::new();
    let deaths = Rc::new(Cell::new(0));
    let (req, lease) = fixture(1, deaths.clone());
    assert_eq!(
        b.submit(req, lease, |_| Some(Held(deaths.clone())), |_| true),
        Route::Submitted
    );
    let diagnostics_changed = Cell::new(false);
    assert!(!b.retire(|_| owner::checked_completion(
        || {
            diagnostics_changed.set(true);
            1
        },
        || !diagnostics_changed.get()
    )));
    assert!(b.stopped());
    drop(b);
    assert_eq!(deaths.get(), 0);
}

#[test]
fn table_reservation_is_outside_payload_and_budget_includes_allocation() {
    let reserved = COUNT as u32;
    assert_eq!(
        descriptor(64, 128, 32, reserved + 1, reserved),
        Some((32832, 32896))
    );
    assert!(descriptor(64, 128, 32, reserved, reserved).is_none());
    assert!(descriptor(usize::MAX, 128, 32, reserved + 1, reserved).is_none());
    assert!(fits(65536 + BYTES, 65536));
    assert!(!fits(65536 + BYTES - 1, 65536));
    assert!(!fits(usize::MAX, u64::MAX));
}
