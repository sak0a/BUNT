use super::*;

#[test]
fn only_the_named_sizes_are_measured_and_nothing_without_a_word() {
    for none in ["", "0", "off", "1", "2160", "96"] {
        assert_eq!(sizes(none), [], "{none}");
    }
    assert_eq!((sizes(" 960 "), sizes("2560x1440"), sizes("ALL")), (vec![1], vec![2], vec![0, 1, 2]));
    assert_eq!(["", "0", "9", "8", " 100 ", "all"].map(reaches), [vec![2], vec![2], vec![2], vec![0], vec![1], vec![0, 1, 2]]);
    assert_eq!(["half", "1", "All", "bounce", "apart", "", "0"].map(show_as), [
        Some(Show::Half),
        Some(Show::Half),
        Some(Show::All),
        Some(Show::Bounce),
        Some(Show::Apart),
        None,
        None
    ]);
    // Of a process without the variable.
    assert!(!on() && shown().is_none() && !due() && !showing());
}

#[test]
fn a_place_has_one_picture_at_a_time() {
    let places = AtomicU32::new(0);
    let all: Vec<_> = std::iter::from_fn(|| take_place(&places)).collect();
    assert_eq!(all, (0..PLACES).collect::<Vec<_>>());
    places.fetch_and(!(1 << 5), Relaxed);
    assert_eq!((take_place(&places), take_place(&places)), (Some(5), None));
}

#[test]
fn it_ends_by_itself_before_the_heap_runs_out() {
    assert!(has_room([131_072, 131_072]) && has_room([13_107, 131_072]));
    assert!(!ENDED.load(Relaxed));
    assert!(!has_room([13_106, 131_072]) && ENDED.load(Relaxed));
    assert_eq!(FREE[0].load(Relaxed), 13_106);
    assert!(!due(), "nothing is sent any more");
}

#[test]
fn a_list_that_never_ran_says_nothing() {
    for never in [[0, 0, 0, 0], [500, 0, 0, 0], [500, 900, 700, 1000], [500, 900, 1000, 0]] {
        assert_eq!(spans(never, 0.01), None, "{never:?}");
    }
    assert_eq!(spans([500, 900, 1000, 1000], 0.01), Some([4.0, 1.0, 0.0]));
}

#[test]
fn the_line_has_the_mean_the_slowest_and_the_shares() {
    let mut tally = Tally::new();
    let rays = 1280 * 720u32;
    let mut sums = [0u32; SUMS];
    // Met, far, cut, colour, other layout, no texture, the bounces met and cut; then against the depth and the layer.
    sums[..13].copy_from_slice(&[rays / 2, rays / 4, 0, rays / 2, 0, 0, rays / 4, 0, rays / 2, rays / 4, rays / 2, rays / 10, rays / 100]);
    sums[13..17].copy_from_slice(&[0, rays / 20, rays / 4, rays / 2]);
    sums[25] = rays / 50;
    // Three of four a little farther than the picture.
    (sums[STEPS.start + 32], sums[STEPS.start + 33]) = (rays / 8, rays / 8 * 3);
    for i in 0..101 {
        tally.add([if i < 98 { 2.0 } else if i < 100 { 9.0 } else { 500.0 }, 3.0, 6.3], i % 50 == 0, &sums);
    }
    assert!((tally.straight.mean() - (98.0 * 2.0 + 18.0 + 500.0) / 101.0).abs() < 1e-9);
    assert_eq!((tally.straight.within(0.5), tally.straight.within(0.99), tally.straight.within(1.0)), (2.01, 9.01, 80.0));
    let line = tally.told((0, 2));
    for part in [
        "1280 x 720: straight 7.07 ms, p99 9.01; bounce 3.00 ms, p99 3.01 (101 frames), twice the bounce takes 2.10 times as long. Met 50.0 %, 50.0 % of them far",
        "colour 100.0 %",
        "bounces met 50.0 %, cut 0.00 %. Against the scene's depth: within 2 % 50.0 %, within 10 % 100.0 %, middle ratio 1.07, 2.0 % of the rays missed",
        "the layer's distances within 2 % 10.0 % of the 20.0 % that have one",
        "Ways under 1, 8, 100, 500 m: 0.0, 10.0, 50.0, 100.0 %",
    ] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert!(!line.contains("  "), "{line}");
    assert!(tally.told((1, 0)).contains("bounce up to 8 m 3.00 ms"));
    let none = Tally::new().told((2, 2));
    assert!(!none.contains("NaN") && none.contains("middle ratio none") && none.contains("takes not tried"), "{none}");
    for (i, way) in [5.0f32, 5.1, 4.9].into_iter().enumerate() {
        sums[PIXELS + 3 + i] = way.to_bits();
    }
    assert!(pixels(&sums).starts_with("middle 0.00 / 0.00 / 0.00, left 5.00 / 5.10 / 4.90, right"));
}

#[test]
fn a_layers_sizes_are_taken_only_where_they_are_sizes() {
    let words = |row: [f32; 2]| row.map(f32::to_bits);
    assert_eq!(grid([words([1280.0, 720.0]), words([2560.0, 1440.0])]), Some([[1280, 720], [2560, 1440]]));
    for wrong in [[0.0, 720.0], [f32::NAN, 720.0], [1e9, 720.0], [1280.0, -1.0]] {
        assert_eq!(grid([words(wrong), words([2560.0, 1440.0])]), None, "{wrong:?}");
    }
}

/// The programs are compiled beforehand: this says when their source went on without them.
#[test]
fn the_programs_are_those_of_their_source() {
    let source = include_str!("rays.hlsl").replace('\r', "");
    assert_eq!(
        &blake3::hash(source.as_bytes()).to_hex()[..16],
        "d681019920ce2f62",
        "compile the programs again as the first lines of rays.hlsl say, and then put its hash here"
    );
}

/// What is read at each place is what the title's own program reads there.
#[test]
fn the_places_are_those_of_the_titles_program() {
    let own = include_str!("../../../../shaders/replace/tight/6d7fe7745ab9c6d8.compute.hlsl");
    // The first word of its root constants' row for each root parameter.
    let table = |slot: u8| ["_204", "_171"][usize::from(slot)];
    let read = |(slot, dword): (u8, u32), how: &str| {
        let bytes = dword * 4;
        let name = format!("{how}{}_{bytes}", table(slot));
        assert!(own.contains(&format!("(({} + {bytes}u) >> 5u)", table(slot))) && own.contains(&name), "{name}");
    };
    read(CAMERA, "h_srv_raw");
    read(RECORDS, "h_srv_raw");
    read(SCENE, "h_srv_raw");
    read(DISTANCES, "h_tex2d");
    read(DEPTH, "h_tex2d");
    // Which layer it is, and the two rows with its sizes: of its rays with one over them behind, and of the picture.
    read(SIZES_OF_LAYERS, "cb");
    assert_eq!(LAYER, 6);
    assert!(own.contains("_170 = asuint(_67_m0[1u]);") && own.contains("uint _191 = _170.z;"));
    assert!(own.contains("uint _368 = (_191 << 4u) | 8u;") && own.contains("uint _370 = (_191 + 3u) << 4u;"));
    // Metres from the card's depth.
    for part in ["(8u >> 2u) * 4 + 0)));", "(12u >> 2u) * 4 + 0))) + 1.0f;", "_25267 = _25241 - (min(_25254, _25239));", "_25271 = 1.0f / _25267;", "_25272 = _25223 * _25271;"] {
        assert!(own.contains(part), "{part}");
    }
    assert!(own.contains("h_srv_raw_204_800.Load<uint>(shifted_by(sh_204_800, (1992u >> 2u)"));
    for ((slot, dword), scene) in [(FAR, "scene0"), (NEAR, "scene1")] {
        let said = format!("(table at root parameter {slot}, +0x{:X}", dword * 4);
        let at = own.find(&said).unwrap_or_else(|| panic!("{said}"));
        assert!(own[at..].lines().nth(1).unwrap().starts_with(&format!("RaytracingAccelerationStructure {scene} :")), "{scene}");
    }
}

mod card;
