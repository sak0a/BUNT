use super::*;

#[test]
fn only_the_named_sizes_are_measured_and_nothing_without_a_word() {
    for none in ["", "0", "off", "1", "2160", "96"] {
        assert_eq!(sizes(none), [], "{none}");
    }
    assert_eq!((sizes(" 960 "), sizes("2560x1440"), sizes("ALL")), (vec![1], vec![2], vec![0, 1, 2]));
    assert_eq!(["half", "1", "All", "bounce", "", "0"].map(show_as), [
        Some(Show::Half),
        Some(Show::Half),
        Some(Show::All),
        Some(Show::Bounce),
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
fn a_list_that_never_ran_says_nothing() {
    assert_eq!(spans([0, 0, 0], 0.01), None);
    assert_eq!(spans([500, 0, 0], 0.01), None);
    assert_eq!(spans([500, 900, 700], 0.01), None);
    assert_eq!(spans([500, 900, 1000], 0.01), Some([4.0, 1.0]));
}

#[test]
fn the_line_has_the_mean_the_slowest_and_the_shares() {
    let mut tally = Tally::new();
    for i in 0..100 {
        tally.straight.add(if i < 98 { 2.0 } else { 9.0 });
        tally.bounce.add(3.0);
    }
    tally.straight.add(500.0);
    assert!((tally.straight.mean() - (98.0 * 2.0 + 18.0 + 500.0) / 101.0).abs() < 1e-9);
    assert_eq!((tally.straight.within(0.5), tally.straight.within(0.99), tally.straight.within(1.0)), (2.01, 9.01, 80.0));
    let rays = 1280 * 720 * 101;
    tally.sums = [rays / 2, rays / 4, 0, rays / 2, 0, 0, rays / 2, rays / 2, rays / 4, 0];
    let line = tally.told(0);
    for part in ["1280 x 720: straight 7.07 ms, p99 9.01; bounce 3.00 ms, p99 3.01 (101 frames)", "Met 50.0 %, 50.0 % of them far", "colour 100.0 %", "as far as the picture 100.0 %", "bounces met 50.0 %"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert!(!line.contains("  "), "{line}");
    assert!(!Tally::new().told(2).contains("NaN"));
}

/// The programs are compiled beforehand: this says when their source went on without them.
#[test]
fn the_programs_are_those_of_their_source() {
    let source = include_str!("rays.hlsl").replace('\r', "");
    assert_eq!(
        &blake3::hash(source.as_bytes()).to_hex()[..16],
        "58a60f7dc740e7b9",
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
    assert!(own.contains("h_srv_raw_204_800.Load<uint>(shifted_by(sh_204_800, (1992u >> 2u)"));
    for ((slot, dword), scene) in [(FAR, "scene0"), (NEAR, "scene1")] {
        let said = format!("(table at root parameter {slot}, +0x{:X}", dword * 4);
        let at = own.find(&said).unwrap_or_else(|| panic!("{said}"));
        assert!(own[at..].lines().nth(1).unwrap().starts_with(&format!("RaytracingAccelerationStructure {scene} :")), "{scene}");
    }
}

mod card;
