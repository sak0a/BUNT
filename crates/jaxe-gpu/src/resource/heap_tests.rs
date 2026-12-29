//! Texture objects whose host copy is placed in memory that is there
//! (`crate::texslab`): what the making promises, without a card and with one.

use super::*;
use crate::texslab::Holds;
use std::cell::{Cell, RefCell};
use std::sync::Mutex;

/// A stand-in texture: what is read of its two halves.
#[derive(Debug, PartialEq, Eq)]
struct Halves {
    used: bool,
    texels: RefCell<[u32; 2]>,
}

const OTHERS: u32 = 99;

fn halves(holds: Holds) -> Halves {
    let used = holds == Holds::Anything;
    Halves {
        used,
        texels: RefCell::new([if used { OTHERS } else { 0 }; 2]),
    }
}

/// The making of a texture whose fill writes the first `reach` halves, of one
/// that starts as `holds`. What it shows, and how many were made.
fn filled(holds: Holds, reach: usize) -> ([u32; 2], u32) {
    let made = Cell::new(1);
    let texture = fill_or_again(
        halves(holds),
        |t| t.used,
        |t| {
            t.texels.borrow_mut()[..reach].fill(1);
            reach == 2
        },
        || {
            made.set(made.get() + 1);
            Some(halves(Holds::Zeros))
        },
    )
    .expect("a texture");
    (texture.texels.into_inner(), made.get())
}

#[test]
fn nothing_of_the_texture_before_shows_where_the_fill_does_not_reach() {
    assert_eq!(filled(Holds::Anything, 2), ([1, 1], 1));
    // Part of it, then none of it: as in a committed texture, zeros.
    assert_eq!(filled(Holds::Anything, 1), ([1, 0], 2));
    assert_eq!(filled(Holds::Anything, 0), ([0, 0], 2));
    // One on zeros is what it was, made once.
    assert_eq!(filled(Holds::Zeros, 1), ([1, 0], 1));
    assert_eq!(filled(Holds::Zeros, 0), ([0, 0], 1));
}

#[test]
fn a_texture_refused_on_zeros_is_refused() {
    let made = fill_or_again(halves(Holds::Anything), |t| t.used, |_| false, || None);
    assert_eq!(made, None);
}

/// The table of textures and what is made for them, for [`outside`].
struct Table {
    /// What each object is, and the texture it was given.
    objects: Mutex<std::collections::BTreeMap<u32, (u32, Option<(u32, bool)>)>>,
    makes: RefCell<Vec<(u32, bool)>>,
}

impl Table {
    fn new() -> Self {
        Self {
            objects: Mutex::new([(1, (7, None))].into()),
            makes: RefCell::default(),
        }
    }

    /// Object 1 is given a texture; `meanwhile` happens while it is made.
    fn give(&self, whole: bool, meanwhile: impl Fn(&Self)) -> bool {
        let lone = |of: &(u32, Option<_>)| of.1.is_none().then_some(of.0);
        outside(
            |zeros| {
                let objects = self.objects.lock().unwrap();
                objects.get(&1).and_then(lone).map(|kind| (kind, zeros))
            },
            |&(kind, zeros)| {
                assert!(
                    self.objects.try_lock().is_ok(),
                    "made with the table's lock held"
                );
                self.makes.borrow_mut().push((kind, zeros));
                meanwhile(self);
                (kind, zeros)
            },
            |&(kind, _), made| {
                let mut objects = self.objects.lock().unwrap();
                match objects.get_mut(&1) {
                    Some(of) if lone(of) == Some(kind) => {
                        if !made.1 && !whole {
                            return Put::Zeros;
                        }
                        of.1 = Some(made);
                        Put::There
                    }
                    _ => Put::Not,
                }
            },
        )
    }

    fn given(&self) -> Option<(u32, bool)> {
        self.objects.lock().unwrap().get(&1).and_then(|of| of.1)
    }
}

#[test]
fn a_stated_texture_is_made_with_the_table_free() {
    let table = Table::new();
    assert!(table.give(true, |_| ()));
    assert_eq!(table.given(), Some((7, false)));
    assert_eq!(*table.makes.borrow(), [(7, false)]);
    // It has one: nothing is made for it again.
    assert!(!table.give(true, |_| ()));
    assert_eq!(table.makes.borrow().len(), 1);
}

#[test]
fn a_stated_texture_that_is_not_filled_whole_is_made_on_zeros_once() {
    let table = Table::new();
    assert!(table.give(false, |_| ()));
    assert_eq!(table.given(), Some((7, true)));
    assert_eq!(*table.makes.borrow(), [(7, false), (7, true)]);
}

#[test]
fn a_texture_made_for_an_object_that_is_gone_is_given_to_none() {
    let table = Table::new();
    assert!(!table.give(true, |t| {
        t.objects.lock().unwrap().clear();
    }));
    assert_eq!(table.given(), None);
    // Another object at the same address, of another kind.
    let table = Table::new();
    assert!(!table.give(true, |t| {
        t.objects.lock().unwrap().insert(1, (8, None));
    }));
    assert_eq!(table.given(), None);
    // Another thread made one meanwhile: that one stays.
    let table = Table::new();
    assert!(!table.give(true, |t| {
        t.objects.lock().unwrap().insert(1, (7, Some((7, true))));
    }));
    assert_eq!(table.given(), Some((7, true)));
}

fn desc(width: u64, height: u32, mips: u16, format: u32, flags: u32) -> ResourceDesc {
    ResourceDesc {
        dimension: 3,
        alignment: 0,
        width,
        height,
        depth_or_array_size: 1,
        mip_levels: mips,
        format,
        sample_count: 1,
        sample_quality: 0,
        layout: 0,
        flags,
    }
}

/// A texture object of the title's of `desc`, castable to `casts`.
fn object(desc: &ResourceDesc, casts: &[u32]) -> This {
    const DEFAULT: HeapProperties = HeapProperties {
        kind: 1,
        cpu_pages: 0,
        pool: 0,
        creation_nodes: 1,
        visible_nodes: 1,
    };
    let mut out = std::ptr::null();
    let made = create_committed3(
        std::ptr::null(),
        &DEFAULT,
        0,
        desc,
        0,
        std::ptr::null(),
        std::ptr::null(),
        casts.len() as u32,
        casts.as_ptr(),
        &RESOURCE_IIDS[0],
        &mut out,
    );
    assert_eq!(made, S_OK);
    out
}

/// The title writes `byte` to all of `this`, by a Map and an Unmap.
fn write(this: This, byte: u8) {
    let mut at = std::ptr::null_mut();
    assert_eq!(map(this, 0, std::ptr::null(), &mut at), S_OK);
    let size = footprint(&resource(this).desc).expect("a size").size;
    // SAFETY: the object's own memory, of that size.
    unsafe { at.write_bytes(byte, size as usize) };
    unmap(this, 0, std::ptr::null());
}

/// What a host copy may start as follows from what the title said, not from
/// what it may have written.
#[test]
fn a_copy_starts_as_anything_only_once_all_of_its_memory_was_stated_written() {
    let this = object(&desc(64, 64, 1, 28, 0), &[]);
    assert_eq!(starts_as(this), Holds::Zeros, "no statement yet");
    write(this, 5);
    assert_eq!(starts_as(this), Holds::Anything);
    let memory = texture_memory(this).expect("memory").0 as u64;
    crate::texevents::state_from(memory, 1);
    assert_eq!(starts_as(this), Holds::Zeros, "the smaller levels alone");
    crate::texevents::state_from(memory, 0);
    assert_eq!(starts_as(this), Holds::Anything);
    note_host_written(this);
    assert_eq!(starts_as(this), Holds::Zeros, "the card's to fill");
    resource_release(this);

    // One the card writes is not filled from memory.
    let target = object(&desc(64, 64, 1, 28, 1), &[]);
    write(target, 5);
    assert_eq!(starts_as(target), Holds::Zeros);
    resource_release(target);
}

#[test]
fn two_objects_made_alike_have_one_recipe_and_others_do_not() {
    let of = |desc: &ResourceDesc, casts: &[u32]| {
        let this = object(desc, casts);
        let recipe = Recipe::of(resource(this));
        resource_release(this);
        recipe
    };
    let table = desc(256, 1, 1, 2, 0);
    let recipe = of(&table, &[]);
    assert_eq!(recipe, of(&table, &[]));
    assert_ne!(recipe, of(&table, &[67]));
    for other in [
        desc(256, 2, 1, 2, 0),
        desc(256, 1, 1, 28, 0),
        desc(256, 1, 1, 2, 4),
    ] {
        assert_ne!(recipe, of(&other, &[]));
    }
}

/// Every texel of `texture`, level by level, without what pads its rows.
fn texels(
    h: &crate::host::Host,
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
) -> Vec<u8> {
    // SAFETY: plain questions to live objects.
    let desc = unsafe { texture.GetDesc() };
    let count = u32::from(desc.MipLevels) * u32::from(desc.DepthOrArraySize);
    let mut footprints = vec![Default::default(); count as usize];
    let (mut rows, mut widths) = (vec![0; count as usize], vec![0; count as usize]);
    let mut total = 0;
    // SAFETY: outputs for `count` subresources.
    unsafe {
        h.device.GetCopyableFootprints(
            &desc,
            0,
            count,
            0,
            Some(footprints.as_mut_ptr()),
            Some(rows.as_mut_ptr()),
            Some(widths.as_mut_ptr()),
            Some(&mut total),
        );
    }
    let parts: Vec<_> = footprints
        .iter()
        .enumerate()
        .map(|(i, &f)| (i as u32, f))
        .collect();
    let bytes = h.read_now(texture, &parts, total).expect("read back");
    let mut texels = Vec::new();
    for ((footprint, rows), width) in footprints.iter().zip(rows).zip(widths) {
        for row in 0..rows as usize {
            let at = footprint.Offset as usize + row * footprint.Footprint.RowPitch as usize;
            texels.extend_from_slice(&bytes[at..at + width as usize]);
        }
    }
    texels
}

/// The title's own path with a card: 400 texture objects come and go, some
/// written before their first use, some after and some never. Each shows what
/// the title wrote or zeros, on places that held others before.
#[test]
#[ignore = "isolated D3D12 host with JAXE_TEXTURE_SLAB=1, best with JAXE_D3D12_DEBUG=1 too"]
fn objects_in_heaps_that_are_there_show_what_the_title_wrote() {
    assert!(crate::texslab::on(), "needs JAXE_TEXTURE_SLAB=1");
    let h = crate::host::host().expect("D3D12");
    let shapes = [
        (desc(256, 1, 1, 2, 0), &[][..]),
        (desc(256, 256, 9, 98, 0), &[][..]),
        (desc(128, 128, 1, 28, 0), &[][..]),
        // R32_UINT also viewed as RGB9E5, where the host casts.
        (desc(200, 100, 1, 42, 0), &[67][..]),
        (desc(512, 512, 10, 71, 0), &[][..]),
    ];
    let submit = || {
        let list = h.new_list().expect("a list");
        list.close();
        h.execute(&[&list]);
    };
    let mut alive: Vec<(This, u8)> = Vec::new();
    for n in 0..400usize {
        let (shape, casts) = &shapes[n * 7 % shapes.len()];
        let this = object(shape, casts);
        let byte = 1 + (n % 250) as u8;
        let written = n % 4 != 3;
        if n % 4 < 2 {
            write(this, byte);
        }
        let host = host_copy(this).expect("a host copy");
        if n % 4 == 2 {
            // Used first: zeros until the statement.
            write(this, byte);
        }
        submit();
        let shows = if written { byte } else { 0 };
        let got = texels(h, &host.texture);
        let wrong = got.iter().position(|&b| b != shows);
        assert_eq!(wrong, None, "object {n} {shape:?}: {:?}", got.first());
        drop(host);
        alive.push((this, shows));
        if alive.len() > 24 {
            // The oldest still shows its own.
            let (oldest, shows) = alive.remove(n % 3);
            let host = host_copy_made(oldest).expect("made");
            assert!(texels(h, &host.texture).iter().all(|&b| b == shows));
            drop(host);
            resource_release(oldest);
        }
        if n < 40 {
            // The heaps are made by another thread.
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    assert_eq!(h.log_messages(), None);
    eprintln!("{}: {}", h.adapter_name(), crate::texslab::summary());
    let (placed, used) = crate::texslab::placed_small();
    assert!(placed >= 200, "{placed} of 400 placed");
    assert!(used >= 50, "{used} where another texture was");
    for (this, _) in alive {
        resource_release(this);
    }
}
