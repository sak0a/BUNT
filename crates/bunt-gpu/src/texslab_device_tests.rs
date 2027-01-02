//! The same heaps on a card. Each runs alone, with `BUNT_TEXTURE_SLAB=1`.

use super::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;

fn picture(edge: u32, format: i32) -> D3D12_RESOURCE_DESC1 {
    D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: edge.into(),
        Height: edge,
        DepthOrArraySize: 1,
        MipLevels: edge.ilog2() as u16 + 1,
        Format: DXGI_FORMAT(format),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}

fn plain(d: &D3D12_RESOURCE_DESC1) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: d.Dimension,
        Alignment: d.Alignment,
        Width: d.Width,
        Height: d.Height,
        DepthOrArraySize: d.DepthOrArraySize,
        MipLevels: d.MipLevels,
        Format: d.Format,
        SampleDesc: d.SampleDesc,
        Layout: d.Layout,
        Flags: d.Flags,
    }
}

fn placed(
    h: &crate::host::Host,
    desc1: &D3D12_RESOURCE_DESC1,
    casts: &[DXGI_FORMAT],
    holds: Holds,
) -> Option<Placed> {
    texture(
        h,
        h.device10(),
        &Shape {
            desc: &plain(desc1),
            desc1,
            layout: D3D12_BARRIER_LAYOUT_COMMON,
            state: D3D12_RESOURCE_STATE_COMMON,
            casts,
        },
        holds,
    )
}

/// Until the heaps' thread has made one.
fn first(h: &crate::host::Host, desc1: &D3D12_RESOURCE_DESC1) -> Placed {
    let since = Instant::now();
    loop {
        if let Some(placed) = placed(h, desc1, &[], Holds::Zeros) {
            return placed;
        }
        assert!(since.elapsed() < Duration::from_secs(10), "{}", summary());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn on() {
    assert!(asked().small && asked().ready, "needs BUNT_TEXTURE_SLAB=1");
}

/// A piece is another texture's once its last is gone, not before, and says
/// that it was used; one that has to be zeros is elsewhere.
#[test]
#[ignore = "isolated D3D12 host with BUNT_TEXTURE_SLAB=1"]
fn a_piece_on_the_card_goes_from_texture_to_texture() {
    on();
    let h = crate::host::host().expect("D3D12");
    let table = D3D12_RESOURCE_DESC1 {
        Width: 256,
        Height: 1,
        MipLevels: 1,
        ..picture(256, 2)
    };
    let one = first(h, &table);
    assert!(!one.used);
    let two = placed(h, &table, &[], Holds::Anything).expect("room");
    assert!(!two.used, "the piece of the first is not free");
    drop(one);
    let three = placed(h, &table, &[], Holds::Anything).expect("room");
    assert!(three.used, "the piece of the first is");
    let four = placed(h, &table, &[], Holds::Zeros).expect("room");
    assert!(!four.used);
    let live = || lock(&STOCK.slabs).live();
    assert_eq!(live(), 3 * PIECE);
    drop((two, three, four));
    assert_eq!(live(), 0);
    assert_eq!(h.log_messages(), None);
}

/// Placed with a list of castable formats, a view in one of them is made and
/// the debug layer has nothing to say.
#[test]
#[ignore = "isolated D3D12 host with BUNT_TEXTURE_SLAB=1 BUNT_D3D12_DEBUG=1 and castable formats"]
fn a_placed_texture_is_castable_as_a_committed_one() {
    on();
    let h = crate::host::host().expect("D3D12");
    drop(first(h, &picture(64, 42)));
    let made = placed(h, &picture(64, 42), &[DXGI_FORMAT(67)], Holds::Zeros).expect("room");
    // SAFETY: a heap of one slot, and a view of a live texture in it.
    unsafe {
        let heap: ID3D12DescriptorHeap = h
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                ..Default::default()
            })
            .expect("a descriptor heap");
        h.device.CreateShaderResourceView(
            &made.texture,
            Some(&D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT(67),
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            }),
            heap.GetCPUDescriptorHandleForHeapStart(),
        );
        h.device.GetDeviceRemovedReason().expect("a device");
    }
    assert_eq!(h.log_messages(), None);
}

/// Not a pass or fail: how long this thread stands for a texture, committed as
/// without the switch and placed, while another thread makes and frees heaps
/// as the layer's other pools do. Run in a release build:
/// `--ignored --exact --nocapture`.
#[test]
#[ignore = "timing, isolated D3D12 host with BUNT_TEXTURE_SLAB=1"]
fn making_a_texture_committed_and_placed_timed() {
    on();
    let h = crate::host::host().expect("D3D12");
    let device = h.device10().expect("ID3D12Device10");
    let committed = |desc: &D3D12_RESOURCE_DESC1| {
        // As `crate::resource` makes one: not resident, then paged in.
        let flags = crate::paging::texture_heap_flag(&h.device);
        let properties = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        let mut texture: Option<ID3D12Resource> = None;
        // SAFETY: a plain creation on a live device.
        unsafe {
            device
                .CreateCommittedResource3(
                    &properties,
                    flags,
                    desc,
                    D3D12_BARRIER_LAYOUT_COMMON,
                    None,
                    None::<&ID3D12ProtectedResourceSession>,
                    None,
                    &mut texture,
                )
                .expect("a committed texture");
        }
        let texture = texture.expect("a texture");
        if flags != D3D12_HEAP_FLAG_NONE {
            assert!(crate::paging::enqueue(&h.device, &texture));
        }
        texture
    };
    // The larger ones stand ready only once the world is drawn: asked for by
    // hand here.
    let ready = |count: usize| {
        while lock(&STOCK.standing).len() < count {
            let heap = make_heap(&h.device, WHOLE).expect("a heap");
            STOCK.wholes.fetch_add(1, Relaxed);
            lock(&STOCK.standing).push(heap);
        }
    };
    let table = D3D12_RESOURCE_DESC1 {
        Width: 256,
        Height: 1,
        MipLevels: 1,
        ..picture(256, 2)
    };
    drop(first(h, &table));
    let done = AtomicBool::new(false);
    std::thread::scope(|threads| {
        threads.spawn(|| {
            let mut kept = std::collections::VecDeque::new();
            while !done.load(Relaxed) {
                kept.extend(make_heap(&h.device, 32 << 20));
                if kept.len() > 4 {
                    kept.pop_front();
                }
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        eprintln!(
            "{}, one other thread making and freeing 32 MiB heaps",
            h.adapter_name()
        );
        for (name, desc, count) in [
            ("256x1 f2", table, 4_000),
            ("256x256 BC7 with mips", picture(256, 98), 2_000),
            ("2048x2048 BC7 with mips", picture(2048, 98), 100),
        ] {
            for place in [false, true] {
                let mut kept = std::collections::VecDeque::new();
                let mut took = Vec::with_capacity(count);
                let mut missed = 0;
                for _ in 0..count {
                    if place && desc.Width == 2048 {
                        ready(1);
                    }
                    let since = Instant::now();
                    let made = if place {
                        placed(h, &desc, &[], Holds::Anything).map(|p| p.texture)
                    } else {
                        None
                    };
                    missed += u32::from(place && made.is_none());
                    let made = made.unwrap_or_else(|| committed(&desc));
                    took.push(since.elapsed());
                    kept.push_back(made);
                    if kept.len() > 8 {
                        kept.pop_front();
                    }
                    std::thread::sleep(Duration::from_micros(200));
                }
                took.sort_unstable();
                let us = |d: Duration| d.as_secs_f64() * 1e6;
                let at = |share: f64| us(took[((took.len() - 1) as f64 * share) as usize]);
                let over = |ms| took.iter().filter(|d| d.as_millis() >= ms).count();
                eprintln!(
                    "{name}, {}: {count} made, median {:.0} us, p99 {:.0}, p99.9 {:.0}, longest {:.0}; {} of 1 ms or \
                     more, {} of 4, {} of 16; {missed} found no room and were committed",
                    if place { "placed" } else { "committed" },
                    at(0.5),
                    at(0.99),
                    at(0.999),
                    at(1.0),
                    over(1),
                    over(4),
                    over(16),
                );
            }
        }
        done.store(true, Relaxed);
    });
    eprintln!("{}", summary());
}
