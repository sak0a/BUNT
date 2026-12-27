use std::{cell::Cell, io::Write, rc::Rc};

struct Fault {
    epoch: Cell<Epoch>,
    issue: &'static str,
    dropped: Rc<Cell<bool>>,
}
impl Drop for Fault {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}
// Deliberately adversarial fixture. No device or live resource access.
unsafe impl Lease for Fault {
    fn epoch(&self) -> Epoch {
        self.epoch.get()
    }
    fn emit(&self, w: &mut Writer) -> bool {
        let e = self.epoch();
        let other = Epoch {
            version: e.version + 1,
            ..e
        };
        let count = COUNT - usize::from(self.issue == "partial");
        for i in 0..count {
            let epoch = if i == 5 && self.issue == "mixed" {
                other
            } else {
                e
            };
            let index = if i == 5 && self.issue == "duplicate" {
                4
            } else {
                i as u32
            };
            let _ = w.pair(epoch, index, i as u32, u32::MAX);
        }
        match self.issue {
            "extra" => {
                let _ = w.pair(e, COUNT as u32, 0, 0);
            }
            "changed" => self.epoch.set(other),
            "aborted" => return false,
            _ => {}
        }
        true
    }
}
fn fault(epoch: Epoch, issue: &'static str, drop: Rc<Cell<bool>>) -> Box<dyn Lease> {
    Box::new(Fault {
        epoch: Cell::new(epoch),
        issue,
        dropped: drop,
    })
}
fn reject(req: Request<'_>, owner: Box<dyn Lease>) {
    let mut b = Bank::<()>::new();
    assert_eq!(
        b.submit(
            req,
            owner,
            |_| panic!("prepared invalid data"),
            |_| panic!("bound")
        ),
        Route::Original
    );
    assert!(b.active.is_none());
}
fn negative(r: Request<'_>) {
    assert_eq!(descriptor(512, 1024, 32, 8, 7), Some((736, 1248)));
    assert_eq!(descriptor(512, 1024, 32, 8, 8), None);
    assert_eq!(descriptor(usize::MAX - 31, 1024, 32, 8, 1), None);
    assert_eq!(descriptor(512, u64::MAX - 31, 32, 8, 1), None);
    assert_eq!(descriptor(512, 1024, 0, 8, 0), None);
    assert_eq!(descriptor(0, 1024, 32, 8, 0), None);
    println!("PASS final descriptor, capacity and CPU/GPU handle overflow checks");
    let epoch = r.epoch;
    let dropped = Rc::new(Cell::new(false));
    for req in [
        Request {
            manifest: &r.manifest[..r.manifest.len() - 1],
            ..r
        },
        Request {
            budget_bytes: 2 * BYTES - 1,
            ..r
        },
        Request {
            indirect: true,
            ..r
        },
        Request {
            async_use: true,
            ..r
        },
        Request {
            exclusive_direct: false,
            ..r
        },
        Request {
            variant_verified: false,
            ..r
        },
        Request {
            epoch: Epoch { heap: 2, ..epoch },
            ..r
        },
        Request {
            epoch: Epoch {
                version: 2,
                ..epoch
            },
            ..r
        },
    ] {
        reject(req, fault(epoch, "good", dropped.clone()));
    }
    for issue in [
        "uncertified",
        "wrong",
        "tail_write",
        "out_of_domain",
        "short",
        "empty",
    ] {
        reject(r, Box::new(real::truncated(epoch, issue)));
    }
    for issue in [
        "duplicate",
        "partial",
        "extra",
        "mixed",
        "aborted",
        "changed",
    ] {
        reject(r, fault(epoch, issue, dropped.clone()));
    }
    let mut b = Bank::<()>::new();
    dropped.set(false);
    assert_eq!(
        b.submit(
            r,
            fault(epoch, "good", dropped.clone()),
            |v| {
                assert_eq!(v[COUNT - 1][1], u32::MAX);
                None
            },
            |_| panic!("recorded after creation failure")
        ),
        Route::Original
    );
    assert!(dropped.get());
    assert_eq!(b.health(Route::Original, true), Route::Original);
    assert_eq!(b.health(Route::Original, false), Route::Stop);
    assert_eq!(b.health(Route::Original, true), Route::Stop);
    assert!(!b.retire(|_| panic!("no fence after failed prepare")));
    assert_eq!(
        b.submit(
            r,
            fault(epoch, "good", Default::default()),
            |_| panic!("prepared on lost device"),
            |_| panic!("bound on lost device"),
        ),
        Route::Stop
    );
    for completion in [u64::MAX, 2, 0] {
        let mut b = Bank::<()>::new();
        let pinned = Rc::new(Cell::new(false));
        let result = b.submit(
            r,
            fault(epoch, "good", pinned.clone()),
            |_| Some(()),
            |_| completion != 0,
        );
        assert_eq!(
            result,
            if completion == 0 {
                Route::Stop
            } else {
                Route::Submitted
            }
        );
        assert!(!b.retire(|_| completion));
        assert!(!b.retire(|_| 1));
        assert!(b.stopped());
        let next = Epoch { version: epoch.version + 1, ..epoch };
        assert_eq!(
            b.submit(
                Request { epoch: next, ..r },
                fault(next, "good", Default::default()),
                |_| panic!("prepared after fault"),
                |_| panic!("replayed after fault")
            ),
            Route::Stop
        );
        drop(b);
        assert!(!pinned.get());
    }
    println!(
        "PASS bad ABI/budget/ownership/epoch, indirect, async, missing mirror, duplicate, partial, excess, mixed, aborted, changed, creation, fence and queue faults"
    );
}
fn dump(f: &mut std::fs::File, data: &[u32]) {
    // All values are initialized and have no padding, and the test checks
    // little-endian first.
    let bytes =
        unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), size_of_val(data)) };
    f.write_all(bytes).unwrap();
}
fn edges(data: &[[u32; 2]], x: &[u32], y: &[u32]) {
    let n = COUNT as u32;
    for raw in [0, n - 2, n - 1, n, n + 1, 1u32 << 29, 1u32 << 30, u32::MAX] {
        let clamped = raw.min(n - 1);
        let offset = clamped.checked_mul(8).unwrap() as usize;
        assert!(offset + 8 <= BYTES);
        if raw >= n - 1 {
            assert_eq!(offset + 8, BYTES);
        }
        let pair = data[clamped as usize];
        let index = if raw >= n { COUNT - 1 } else { raw as usize };
        assert_eq!(pair, [x[index], y[index]]);
    }
    // Same overflow rule as shifted() in the BUNT emitter. Compare against
    // widened arithmetic just below, at and above each wrap threshold.
    for shift in [0, 4, 8, 12, 128, u32::MAX] {
        for off in [
            0,
            u32::MAX - shift,
            (u32::MAX - shift).wrapping_add(1),
            u32::MAX,
        ] {
            let biased = off.wrapping_add(shift);
            let actual = if biased < shift { off } else { biased };
            assert_eq!(
                actual,
                u32::try_from(u64::from(off) + u64::from(shift)).unwrap_or(off)
            );
        }
    }
    println!("PASS final slot, past end, pre-multiply clamp, 32-bit byte-offset overflow");
}
fn main() {
    assert!(cfg!(target_endian = "little"));
    let manifest = std::env::args()
        .nth(1)
        .map(|path| std::fs::read(path).unwrap())
        .unwrap_or_else(|| ABI.to_vec());
    assert_eq!(manifest, ABI);
    let mut b = Bank::<usize>::new();
    for version in 1..=2 {
        let epoch = Epoch { heap: 1, version };
        let r = Request {
            manifest: &manifest,
            epoch,
            budget_bytes: 2 * BYTES,
            variant_verified: true,
            exclusive_direct: true,
            indirect: false,
            async_use: false,
        };
        if version == 1 {
            negative(r);
        }
        let (frozen, x, y) = real::make(epoch);
        assert_eq!(
            b.submit(
                r,
                Box::new(frozen),
                |data| {
                    edges(data, &x, &y);
                    for (i, pair) in data.iter().enumerate() {
                        assert_eq!(*pair, [x[i], y[i]]);
                    }
                    let mut f = std::fs::File::create(format!("epoch{}.bin", version - 1)).unwrap();
                    dump(&mut f, &x);
                    dump(&mut f, &y);
                    dump(&mut f, data.as_flattened());
                    Some(size_of_val(data))
                },
                |size| *size == BYTES
            ),
            Route::Submitted
        );
        assert!(!b.retire(|_| 0));
        let next = Epoch {
            version: version + 1,
            ..epoch
        };
        assert_eq!(
            b.submit(
                Request { epoch: next, ..r },
                fault(next, "good", Default::default()),
                |_| panic!("overlap"),
                |_| panic!("bound")
            ),
            Route::Original
        );
        assert!(b.retire(|_| 1));
        assert_eq!(
            b.submit(
                r,
                fault(epoch, "good", Default::default()),
                |_| panic!("replay"),
                |_| panic!("bound")
            ),
            Route::Original
        );
        println!(
            "PASS real writer storage vs paired CPU shadows epoch {version} slots {COUNT} bytes {BYTES}, overlap/replay refused"
        );
    }
}
