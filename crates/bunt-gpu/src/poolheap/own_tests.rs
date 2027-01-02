//! Which members of the pool get memory of their own, down to where they lie in the heap.

use super::*;
use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

const MIB: u64 = 1 << 20;

fn texture(format: i32, (width, height): (u32, u32), levels: u16) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: levels,
        Format: DXGI_FORMAT(format),
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    }
}

/// Members of `size` bytes each that the title all gives the same pages, laid out as [`lay_out`]
/// does with `BUNT_ALIAS_OWN` as `asked`: for each whether another lies over it, and the heap's bytes.
fn laid_out(asked: Option<&str>, members: &[D3D12_RESOURCE_DESC], size: u64) -> (Vec<bool>, u64) {
    let own = own_marks(asked);
    let mut by_page = HashMap::new();
    for (i, desc) in members.iter().enumerate() {
        assert!(note_pages(&mut by_page, i, desc, &own, (0..4).map(|page| [1, page])));
    }
    let shares = pairs(&by_page, members.len());
    let items: Vec<PlacedItem> = (0..members.len())
        .map(|address| PlacedItem { size, alignment: PAGE as u64, kind: 0, address })
        .collect();
    let packing = first_fit(&items, &shares, 512 * MIB);
    let bytes = packed_bytes(&packing, &items);
    let (offsets, heap_of, ..) = packing;
    let over = |i: usize, j: usize| {
        i != j && heap_of[i] == heap_of[j] && offsets[i] < offsets[j] + size && offsets[j] < offsets[i] + size
    };
    ((0..members.len()).map(|i| (0..members.len()).any(|j| over(i, j))).collect(), bytes)
}

/// The kinds that PengVIn found to be read unwritten, at a render and an output size.
fn read_unwritten((w, h): (u32, u32), (out_w, out_h): (u32, u32)) -> [D3D12_RESOURCE_DESC; 5] {
    [
        texture(26, (w / 2, h / 2), 1),
        texture(26, (out_w / 4, out_h / 4), 1),
        texture(49, (w, h), 1),
        texture(10, (w / 2, h / 2), 4),
        // (The same with its sides on 16.)
        texture(10, ((w / 2).next_multiple_of(16), (h / 2).next_multiple_of(16)), 4),
    ]
}

#[test]
fn a_kind_the_title_reads_unwritten_overlaps_no_other() {
    for (render, output) in [
        ((1920, 1080), (1920, 1080)),
        ((2560, 1440), (2560, 1440)),
        ((2560, 1440), (3840, 2160)),
        ((2258, 1270), (3840, 2160)),
    ] {
        // What the title writes whole before it reads: it goes on sharing.
        let others = [
            texture(10, render, 1),
            texture(28, render, 1),
            texture(49, (1024, 1024), 6),
            texture(10, (128, 128), 7),
            buffer_desc(MIB),
        ];
        let members: Vec<_> = read_unwritten(render, output).into_iter().chain(others).collect();
        for asked in [None, Some("known")] {
            let (shared, bytes) = laid_out(asked, &members, MIB);
            assert_eq!(shared, [[false; 5], [true; 5]].concat(), "{asked:?} {render:?} {output:?}");
            assert_eq!(bytes, 6 * MIB, "five of their own and one place for the rest");
        }
        // As it was: the water's edges and the light for skin lie under others.
        let (shared, bytes) = laid_out(Some("26"), &members, MIB);
        assert_eq!(shared, [[false, false, true, true, true], [true; 5]].concat());
        assert_eq!(bytes, 3 * MIB);
    }
}

#[test]
fn the_marks_are_formats_with_or_without_their_levels() {
    let marks = |asked| -> Vec<(i32, Option<u16>)> {
        own_marks(asked).iter().map(|mark| (mark.format, mark.levels)).collect()
    };
    // The known kinds are kept apart unless asked otherwise.
    assert_eq!(marks(None), [(26, None), (49, Some(1)), (10, Some(4))]);
    assert_eq!(marks(Some("")), []);
    assert_eq!(marks(Some("26, 10 x")), [(26, None), (10, None)]);
    assert_eq!(marks(Some("26,49x1 10X4")), [(26, None), (49, Some(1)), (10, Some(4))]);
    assert_eq!(marks(Some(" Known ")), marks(Some(KNOWN)));
    // Neither half may be missing or no number.
    assert_eq!(marks(Some("x4,10x,axb,10x4x1,-")), []);
    let half = texture(10, (960, 540), 4);
    assert!(own_marks(Some("10"))[0].is(&half) && own_marks(Some("10x4"))[0].is(&half));
    assert!(!own_marks(Some("10x1"))[0].is(&half));
    // The buffers, to look for the cause among them.
    assert!(own_marks(Some("0"))[0].is(&buffer_desc(1)));
}

#[test]
fn a_member_with_no_pages_is_told_whether_or_not_it_is_kept_apart() {
    let mut by_page = HashMap::new();
    for format in [26, 28] {
        assert!(!note_pages(&mut by_page, 0, &texture(format, (64, 64), 1), &own_marks(None), std::iter::empty()));
    }
    assert!(by_page.is_empty());
}

#[test]
fn the_log_names_the_kinds_and_what_is_kept_apart() {
    let members = [
        (texture(26, (1920, 1080), 1), 8 * MIB),
        (texture(26, (1920, 1080), 1), 8 * MIB),
        (texture(10, (960, 540), 4), 6 * MIB),
        (texture(10, (1920, 1080), 1), 16 * MIB),
        (buffer_desc(MIB), 3 * MIB),
    ];
    let line = |asked| by_kind(members.iter().map(|(desc, bytes)| (desc, *bytes)), &own_marks(asked));
    let kinds = "MB: 26x1 2 16, 10x1 1 16, 10x4 1 6, 0x1 1 3";
    let known = line(Some("known"));
    assert!(known.starts_with("3 members of 22 MB overlap no other"), "{known}");
    let sorted = |text: &str| {
        let mut kinds: Vec<String> = text.split_once("MB: ").unwrap().1.split(", ").map(str::to_owned).collect();
        kinds.sort();
        kinds
    };
    assert_eq!(sorted(&known), sorted(kinds));
    assert_eq!(line(None), known);
    assert!(line(Some("26")).starts_with("2 members of 16 MB "));
}
