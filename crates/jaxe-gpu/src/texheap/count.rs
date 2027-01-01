//! What lies in each heap of the streamed textures, for the log: the bytes taken, those of them
//! that are only kept (`crate::mips`, "Kept textures"), the largest free range, and from that the
//! heaps that could go back to the system whole, their textures moved into the others.
//!
//! A heap goes back only when it is empty, and how much lies free in all of them
//! (`crate::hostmem`'s line) does not say whether moving textures would give anything back. This
//! does. Nothing is moved here.
//!
//! Counted with a line of `crate::hostmem`'s, every 10 s at the most, if `JAXE_VRAM_TRACE=1` or
//! `debug` lines ask for it or the card is so full that kept textures are dropped. In an ordinary
//! run on a card with room it is not counted. It is done on a thread of its own. The handles' lock
//! is held for a look at each kept texture, and a pool gives no piece while its heaps are looked
//! at. The line says how long the two took.

use std::collections::{BTreeMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// What `jaxe_d3d12ma_pieces` calls with each piece (`d3d12ma/shim.cpp`).
pub(super) type Told = unsafe extern "C" fn(
    to: *mut c_void,
    pool: i32,
    heap: usize,
    size: u64,
    at: u64,
    bytes: u64,
    texture: *mut c_void,
);

#[derive(Clone, Copy, Debug)]
struct Piece {
    at: u64,
    bytes: u64,
    kept: bool,
}

/// A heap: its bytes and the pieces taken, in no order.
#[derive(Clone, Debug, Default)]
struct Heap {
    size: u64,
    pieces: Vec<Piece>,
}

impl Heap {
    fn taken(&self) -> u64 {
        self.pieces.iter().map(|p| p.bytes).sum()
    }

    fn kept(&self) -> u64 {
        self.pieces.iter().filter(|p| p.kept).map(|p| p.bytes).sum()
    }

    /// The bytes of each free range.
    fn free(&self) -> Vec<u64> {
        let mut pieces: Vec<_> = self.pieces.iter().map(|p| (p.at, p.bytes)).collect();
        pieces.sort_unstable();
        pieces.push((self.size, 0));
        let mut from = 0;
        let mut free = Vec::new();
        for (at, bytes) in pieces {
            if at > from {
                free.push(at - from);
            }
            from = at + bytes;
        }
        free
    }
}

/// Heaps that could go back, their bytes, and the bytes to move for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Back {
    heaps: usize,
    bytes: u64,
    moved: u64,
}

/// The heaps of one pool that could go back whole, the least taken first: each piece of one has to
/// find a free range in a heap that stays, with a quarter of what was moved left free there in all.
/// With `drop` what is only kept in them is let go instead of moved. One in which pieces were put
/// stays. An empty heap counts too: the allocator keeps one a pool for the next texture. (WingVIn and Tequila choose so, each with limits of its own on what it does at a time,
/// GPL-3.0-or-later; no code of theirs is here.)
fn could_go(heaps: &[Heap], drop: bool) -> Back {
    let leaves = |heap: &Heap| -> Vec<u64> {
        heap.pieces.iter().filter(|p| !(drop && p.kept)).map(|p| p.bytes).collect()
    };
    let mut order: Vec<(u64, usize)> = heaps.iter().enumerate().map(|(i, h)| (leaves(h).iter().sum(), i)).collect();
    order.sort_unstable();
    // The free ranges of the heaps that stay, by their bytes: each the heap it is of.
    let mut ranges: BTreeMap<(u64, usize), usize> = BTreeMap::new();
    let mut add = |ranges: &mut BTreeMap<(u64, usize), usize>, bytes: u64, heap: usize, n: usize| {
        *ranges.entry((bytes, heap)).or_default() += n;
    };
    let frees: Vec<Vec<u64>> = heaps.iter().map(Heap::free).collect();
    let mut spare: u64 = frees.iter().flatten().sum();
    for (heap, free) in frees.iter().enumerate() {
        free.iter().for_each(|&bytes| add(&mut ranges, bytes, heap, 1));
    }
    let take = |ranges: &mut BTreeMap<(u64, usize), usize>, key: (u64, usize)| {
        let n = ranges.get_mut(&key).expect("a range that is there");
        *n -= 1;
        if *n == 0 {
            ranges.remove(&key);
        }
    };
    let mut takes_in = vec![false; heaps.len()];
    let mut back = Back::default();
    for (bytes, heap) in order {
        if takes_in[heap] {
            continue;
        }
        let own: u64 = frees[heap].iter().sum();
        let moved = back.moved + bytes;
        if spare - own < bytes + moved / 4 {
            // (each further one has more to move)
            break;
        }
        frees[heap].iter().for_each(|&bytes| take(&mut ranges, (bytes, heap)));
        let mut pieces = leaves(&heaps[heap]);
        pieces.sort_unstable_by(|a, b| b.cmp(a));
        // (the range taken and what was left of it)
        let mut put = Vec::new();
        let fits = pieces.iter().all(|&piece| {
            let Some((&key, _)) = ranges.range((piece, 0)..).next() else {
                return false;
            };
            take(&mut ranges, key);
            if key.0 > piece {
                add(&mut ranges, key.0 - piece, key.1, 1);
            }
            put.push((key, piece));
            true
        });
        if fits {
            put.iter().for_each(|((_, into), _)| takes_in[*into] = true);
            spare -= own + bytes;
            back = Back { heaps: back.heaps + 1, bytes: back.bytes + heaps[heap].size, moved };
            continue;
        }
        for &(key, piece) in put.iter().rev() {
            if key.0 > piece {
                take(&mut ranges, (key.0 - piece, key.1));
            }
            add(&mut ranges, key.0, key.1, 1);
        }
        frees[heap].iter().for_each(|&bytes| add(&mut ranges, bytes, heap, 1));
    }
    back
}

/// The heaps of every pool, the textures `kept` marked.
fn look(allocator: &super::Allocator, kept: HashSet<usize>) -> Vec<Vec<Heap>> {
    struct To {
        pools: Vec<Vec<Heap>>,
        kept: HashSet<usize>,
    }
    unsafe extern "C" fn piece(to: *mut c_void, pool: i32, heap: usize, size: u64, at: u64, bytes: u64, texture: *mut c_void) {
        // SAFETY: `to` is the `To` of the call below, which waits for this.
        let to = unsafe { &mut *to.cast::<To>() };
        let pool = pool as usize;
        if to.pools.len() <= pool {
            to.pools.resize_with(pool + 1, Vec::new);
        }
        let heaps = &mut to.pools[pool];
        if heaps.len() <= heap {
            heaps.resize_with(heap + 1, Heap::default);
        }
        heaps[heap].size = size;
        if bytes != 0 {
            let kept = to.kept.contains(&(texture as usize));
            heaps[heap].pieces.push(Piece { at, bytes, kept });
        }
    }
    let mut to = To { pools: Vec::new(), kept };
    // SAFETY: the allocator is live for the run, and `piece` is called before this returns.
    let pools = unsafe { super::jaxe_d3d12ma_pieces(allocator.raw, piece, (&raw mut to).cast()) };
    to.pools.resize_with(pools as usize, Vec::new);
    to.pools
}

fn mb(bytes: u64) -> f64 {
    (bytes as f64 / (1 << 20) as f64 * 10.0).round() / 10.0
}

fn line(pools: &[Vec<Heap>], looked: std::time::Duration) -> String {
    // (`d3d12ma/shim.cpp` `Heaps`)
    const NAMES: [&str; 5] = ["to 1 MB", "targets", "on 4 KB", "to 4 MB", "over 4 MB"];
    let whole = ["textures", NAMES[1], NAMES[2]];
    let names: &[&str] = if pools.len() == NAMES.len() { &NAMES } else { &whole };
    let all = || pools.iter().flatten();
    let sum = |of: fn(&Heap) -> u64| mb(all().map(of).sum());
    let [moved, dropped] = [false, true].map(|drop| {
        pools.iter().map(|heaps| could_go(heaps, drop)).fold(Back::default(), |a, b| Back {
            heaps: a.heaps + b.heaps,
            bytes: a.bytes + b.bytes,
            moved: a.moved + b.moved,
        })
    });
    let each: Vec<String> = pools
        .iter()
        .zip(names)
        .filter(|(heaps, _)| !heaps.is_empty())
        .map(|(heaps, name)| {
            let mut told: Vec<_> =
                heaps.iter().map(|h| (h.taken(), h.kept(), h.free().into_iter().max().unwrap_or(0))).collect();
            told.sort_unstable();
            let told: Vec<String> = told.iter().map(|t| format!("{}/{}/{}", mb(t.0), mb(t.1), mb(t.2))).collect();
            format!("{name}, {} MB each: {}", heaps[0].size >> 20, told.join(" "))
        })
        .collect();
    format!(
        "texture heaps: {} of {} MB, {} taken, {} of it only kept; could go back whole: {} heaps of {} MB with {} moved, or {} of {} \
         with {} moved and what is only kept in them let go; looked at in {:.2} ms; each taken/only kept/largest free range: {}",
        all().count(),
        sum(|h| h.size),
        sum(Heap::taken),
        sum(Heap::kept),
        moved.heaps,
        mb(moved.bytes),
        mb(moved.moved),
        dropped.heaps,
        mb(dropped.bytes),
        mb(dropped.moved),
        looked.as_secs_f64() * 1e3,
        each.join("; ")
    )
}

/// Counts and says it, beside the caller, unless the last count still runs.
pub(crate) fn say(info: bool) {
    static RUNS: AtomicBool = AtomicBool::new(false);
    let Some(allocator) = super::ALLOCATOR.get().and_then(Option::as_ref) else {
        return;
    };
    if RUNS.swap(true, Ordering::Acquire) {
        return;
    }
    let counts = move || {
        let since = Instant::now();
        let pools = look(allocator, crate::mips::kept_textures().into_iter().collect());
        let line = line(&pools, since.elapsed());
        if info {
            tracing::info!("{line}");
        } else {
            tracing::debug!("{line}");
        }
        RUNS.store(false, Ordering::Release);
    };
    if std::thread::Builder::new().name("jaxe-heap-count".into()).spawn(counts).is_err() {
        RUNS.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    /// A heap of 32 MiB with pieces of these MiB from its start on, each with a hole of as many behind it.
    fn heap(pieces: &[(u64, u64)]) -> Heap {
        let mut at = 0;
        let pieces = pieces
            .iter()
            .map(|&(bytes, hole)| {
                let piece = Piece { at: at * MIB, bytes: bytes * MIB, kept: false };
                at += bytes + hole;
                piece
            })
            .collect();
        assert!(at <= 32);
        Heap { size: 32 * MIB, pieces }
    }

    fn back(heaps: usize, bytes: u64, moved: u64) -> Back {
        Back { heaps, bytes: bytes * MIB, moved: moved * MIB }
    }

    #[test]
    fn the_free_ranges_are_what_no_piece_covers() {
        let mib = |h: &Heap| h.free().iter().map(|b| b / MIB).collect::<Vec<_>>();
        assert_eq!(mib(&heap(&[])), [32]);
        assert_eq!(mib(&heap(&[(32, 0)])), [0; 0]);
        let mut some = heap(&[(4, 2), (1, 0), (3, 10)]);
        assert_eq!(mib(&some), [2, 22]);
        some.pieces.reverse();
        assert_eq!(mib(&some), [2, 22]);
        some.pieces.iter_mut().for_each(|p| p.at += 8 * MIB);
        assert_eq!(mib(&some), [8, 2, 14]);
    }

    #[test]
    fn a_heap_goes_back_when_each_of_its_pieces_fits_into_one_that_stays() {
        assert_eq!(could_go(&[], false), Back::default());
        // Alone, and empty: it goes. Alone with a piece: there is no other.
        assert_eq!(could_go(&[heap(&[])], false), back(1, 32, 0));
        assert_eq!(could_go(&[heap(&[(1, 0)])], false), Back::default());
        // 8 MiB into one with a hole of 10. With a hole of 9 a quarter of what is moved would not be left.
        assert_eq!(could_go(&[heap(&[(8, 0)]), heap(&[(22, 0)])], false), back(1, 32, 8));
        assert_eq!(could_go(&[heap(&[(8, 0)]), heap(&[(23, 0)])], false), Back::default());
        // As much free, but in holes of 4: the sum alone would say yes.
        let holes = heap(&[(4, 4), (4, 4), (4, 4), (8, 0)]);
        assert_eq!(could_go(&[heap(&[(8, 0)]), holes.clone()], false), Back::default());
        assert_eq!(could_go(&[heap(&[(4, 0), (4, 0)]), holes], false), back(1, 32, 8));
    }

    #[test]
    fn one_that_took_pieces_in_stays_and_what_did_not_fit_leaves_no_trace() {
        // The first goes into the second's hole, which then is no longer one to empty.
        let of = |n| heap(&[(n, 0)]);
        assert_eq!(could_go(&[of(4), of(20), of(21)], false), back(1, 32, 4));
        // Heaps of 16. 7 and 7 do not fit into holes of 8, 6 and 6, though the first of them does. Then 5, 5 and 5 need all
        // three holes.
        let of = |pieces| Heap { size: 16 * MIB, ..heap(pieces) };
        let holes = [of(&[(8, 0)]), of(&[(10, 0)]), of(&[(10, 0)])];
        let (sevens, fives) = (of(&[(7, 1), (7, 0)]), of(&[(5, 0), (5, 0), (5, 0)]));
        let with = |more: &[Heap]| could_go(&[more, &holes[..]].concat(), false);
        assert_eq!(with(&[sevens.clone()]), Back::default());
        assert_eq!(with(&[sevens, fives]), back(1, 16, 15));
        // The one with less to move goes, where either could.
        assert_eq!(could_go(&[of(&[(10, 0)]), of(&[(4, 0)])], false), back(1, 16, 4));
        // 4, 3 and 2 fit into holes of 6 and 3 in this order, and 2, 3 and 4 do not.
        let three = of(&[(2, 0), (3, 0), (4, 0)]);
        let holes = [of(&[(10, 3), (2, 1)]), of(&[(7, 6), (3, 0)]), of(&[(13, 1), (1, 1)])];
        assert_eq!(could_go(&[&[three], &holes[..]].concat(), false), back(1, 16, 9));
    }

    #[test]
    fn what_is_only_kept_is_moved_or_let_go() {
        let mut half = heap(&[(8, 0), (8, 0)]);
        half.pieces[1].kept = true;
        let heaps = [half, heap(&[(20, 0)])];
        assert_eq!(could_go(&heaps, false), Back::default());
        assert_eq!(could_go(&heaps, true), back(1, 32, 8));
        let told = line(&[heaps.to_vec(), Vec::new(), vec![heap(&[])]], std::time::Duration::from_micros(250));
        assert_eq!(
            told,
            "texture heaps: 3 of 96 MB, 36 taken, 8 of it only kept; could go back whole: 1 heaps of 32 MB with 0 moved, or \
             2 of 64 with 8 moved and what is only kept in them let go; looked at in 0.25 ms; each taken/only kept/largest free \
             range: textures, 32 MB each: 16/8/16 20/0/12; on 4 KB, 32 MB each: 0/0/32"
        );
    }

    /// Whatever lies where: no more goes back than the free bytes allow, and the bytes moved fit.
    #[test]
    fn no_more_goes_back_than_the_others_can_hold() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut some = 0;
        for _ in 0..400 {
            let heaps: Vec<Heap> = (0..next(12))
                .map(|_| {
                    let mut at = 0;
                    let mut heap = Heap { size: 32 * MIB, pieces: Vec::new() };
                    loop {
                        at += next(5) * MIB;
                        let bytes = (1 + next(6)) * MIB;
                        if at + bytes > heap.size {
                            break heap;
                        }
                        if next(3) != 0 {
                            heap.pieces.push(Piece { at, bytes, kept: next(4) == 0 });
                        }
                        at += bytes;
                    }
                })
                .collect();
            let (size, taken): (u64, u64) = (heaps.iter().map(|h| h.size).sum(), heaps.iter().map(Heap::taken).sum());
            let kept: u64 = heaps.iter().map(Heap::kept).sum();
            for drop in [false, true] {
                let b = could_go(&heaps, drop);
                let stays = taken - if drop { kept } else { 0 };
                assert!(size - b.bytes >= stays + b.moved / 4, "{b:?} of {heaps:?}");
                assert!(b.bytes == b.heaps as u64 * 32 * MIB && b.moved <= stays);
                some += b.heaps;
            }
        }
        assert!(some > 200, "{some}");
    }

    /// On a card: what the allocator says is what was placed, and a texture that is let go leaves its range free.
    #[test]
    #[ignore = "isolated D3D12 host"]
    fn the_heaps_are_told_as_the_textures_lie() {
        use windows::Win32::Graphics::Direct3D12::*;
        use windows::Win32::Graphics::Dxgi::Common::*;
        use windows::core::Interface;
        let host = crate::host::host().expect("a D3D12 device");
        let make = |side: u32| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: side.into(),
                Height: side,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            crate::texheap::texture(host, &desc, D3D12_RESOURCE_STATE_COMMON).unwrap()
        };
        let allocator = crate::texheap::allocator(host).unwrap();
        let told = |kept: &[ID3D12Resource]| {
            let kept = kept.iter().map(|t| t.as_raw() as usize).collect();
            let since = Instant::now();
            let pools = look(allocator, kept);
            let took = since.elapsed();
            let taken: u64 = pools.iter().flatten().map(Heap::taken).sum();
            assert_eq!(taken, crate::texheap::bytes().unwrap()[1]);
            let all = || pools.iter().flatten().flat_map(|h| &h.pieces);
            (all().count(), all().filter(|p| p.kept).count(), took, pools.clone())
        };
        // (small ones for the most part: some 1.5 GiB)
        let side = |i: u32| [16, 32, 64, 128, 256, 512][(i % 97 % 6 / (1 + i % 3)) as usize];
        let mut textures: Vec<_> = (0..20_000u32).map(|i| make(side(i))).collect();
        let (pieces, kept, ..) = told(&textures[..700]);
        assert_eq!((pieces, kept), (textures.len(), 700));
        let mut n = 0u32;
        textures.retain(|_| {
            n += 1;
            n % 3 == 0
        });
        let (left, kept, took, pools) = told(&textures[..500]);
        assert_eq!((left, kept), (textures.len(), 500));
        println!("{pieces} pieces, then {left}, looked at in {took:?}");
        let since = Instant::now();
        println!("{}", line(&pools, took));
        println!("the line in {:?}", since.elapsed());
    }
}
