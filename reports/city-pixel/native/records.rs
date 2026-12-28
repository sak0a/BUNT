// The portable test does not call Windows BCrypt.
pub(crate) fn save(dxil: &[u8]) -> Option<String> {
    assert_eq!(dxil, [42]);
    Some("a".repeat(64))
}

pub(super) fn test() {
    made(45, 512);
    assert_eq!(take(44), 0);
    assert_eq!(take(45), 0);
    made(45, 512);
    assert_eq!(take(45), 2048);
    assert_eq!(take(45), 0);
    made(45, u32::MAX);
    assert_eq!(take(45), 0);
    let mut total = 0;
    for x in [
        0u32,
        1,
        2,
        4,
        8,
        12,
        16,
        128,
        2048,
        65536,
        65540,
        0x3fff_ffff,
        u32::MAX,
    ] {
        for y in [0u32, 1, 4, 8, 12, 16, 128, u32::MAX] {
            for width in [0u32, 1, 4, 16, 512, 2044, 2048, 2052, u32::MAX] {
                for index in (0u32..=512).chain([0x40000002, u32::MAX]) {
                    let ok = x != 0
                        && x <= 65536
                        && x % 4 == 0
                        && y <= 12
                        && y % 4 == 0
                        && width > 0
                        && width <= 2048
                        && width % 4 == 0
                        && u128::from(index) * u128::from(x) + u128::from(y) + 4
                            <= u128::from(width);
                    assert_eq!(classify(index, [x, y], width) == "bounded", ok);
                    total += 1;
                }
            }
        }
    }
    println!("PASS {total} range and overflow probes");
    let path = std::env::current_dir().unwrap().join("capture");
    let mut run = Session::new(path.clone()).unwrap();
    assert!(Session::new(path.clone()).is_none());
    assert!(run.keep("fixture", b"fixture"));
    assert!(run.keep("fixture", b"fixture"));
    let notes: Vec<_> = [
        "mesh 5",
        "indirect batch kind=2 max=1 exec_gpu=0x100",
        "copy",
        "draw 7x8",
        "indirect batch kind=10 max=4 exec_gpu=0x100 count=0x40",
    ]
    .iter()
    .map(|text| (text.to_string(), None))
    .collect();
    let row = |at, kind, host| Row {
        at,
        frame: 7,
        submission: (kind == "indirect").then(|| Submission::graphics(10, 4, true).unwrap()),
        kind,
        seen: Seen {
            key: "a".repeat(64),
            quad: false,
            host,
        },
    };
    let mut rows = vec![
        row(0, "mesh", "bounded"),
        row(3, "draw", "range"),
        row(4, "indirect", "bounded"),
    ];
    let stamps = [3, 8, 42, 45, 46, 100];
    let line = |rows: &[Row], stamps: &[u64], hz| {
        let mut b = Vec::new();
        assert!(record(&mut b, 1, &notes, rows, stamps, hz));
        String::from_utf8(b).unwrap()
    };
    let good = line(&rows, &stamps, 1000);
    assert_eq!(
        good,
        format!(
            "BUNT69,1,1,7,mesh,{0},0,bounded,5,1000\nBUNT69,1,2,7,draw,{0},0,range,1,1000\nBUNT69,1,3,7,indirect,{0},0,bounded,54,1000,mesh,4,1\nBUNT69END,1,3,1\n",
            "a".repeat(64)
        )
    );
    for broken in [
        line(&rows, &stamps[..5], 1000),
        line(&rows, &[3, 8, 42, 45, 44, 100], 1000),
        line(&rows, &[], 1000),
        line(&rows, &stamps, 1),
        line(&rows[1..], &stamps, 1000),
    ] {
        assert!(broken.ends_with("BUNT69END,1,3,0\n"));
    }
    rows.push(row(4, "indirect", "bounded"));
    assert!(line(&rows, &stamps, 1000).ends_with("BUNT69END,1,3,0\n"));
    rows.pop();
    for missing_or_wrong in [
        None, Submission::graphics(1, 4, true), Submission::graphics(10, 3, true),
        Submission::graphics(10, 4, false),
    ] {
        rows[2].submission = missing_or_wrong;
        assert!(line(&rows, &stamps, 1000).ends_with("BUNT69END,1,3,0\n"));
    }
    rows[2].submission = Submission::graphics(10, 4, true);
    rows[0].submission = Submission::graphics(0, 1, false);
    assert!(line(&rows, &stamps, 1000).ends_with("BUNT69END,1,3,0\n"));
    rows[0].submission = None;
    run.batch(&notes, &rows, &stamps, 1000);
    run.route(1, 7, 1, 0, false);
    run.batch(&notes, &rows, &stamps, 1000);
    run.batch(&[], &[], &[10], 1000);
    run.route(2, 8, 1, 10, true);
    run.batch(&notes, &rows, &stamps, 1000);
    drop(run);
    assert_eq!(
        std::fs::read_to_string(path.join("draws.csv")).unwrap(),
        format!("BUNT69FLY,1,7,1,0,0\n{good}BUNT69END,2,0,1\nBUNT69FLY,2,8,1,10,1\nBUNT69FIN,2\n")
    );
}

// Start with the observer's real selected PS and the actual HostList::city_row
// method, substituting only its storage, the D3D12 notes and the clock.
pub(super) fn indirect(seen: Seen) {
    let list = crate::List::default();
    let mut stamp = vec![0];
    let mut emit = |kind, max, counted, seen: &Seen| {
        let mut marker = format!(
            "indirect [ps] frame=7 list=9 kind={kind} max={max} stride=32 part=None exec_gpu=0x100"
        );
        if kind == 10 && max != 0 {
            marker.push_str(" mesh_guard=1 src_offset=0x10");
        }
        if counted {
            marker.push_str(" count=0x40 count_gpu=0x300 count_id=32 count_owned=true");
        }
        marker.push_str(" [ps] targets [] state [count=2]");
        list.notes.lock().unwrap().push((marker, None));
        if let Some(submission) = Submission::graphics(kind, max, counted) {
            list.city_row("indirect", Some(seen), false, Some(submission));
        }
        stamp.push(stamp.last().unwrap() + 1);
    };
    emit(0, 1, false, &seen);
    emit(2, 1, false, &seen); // Compute does not inherit graphics state.
    emit(1, u32::MAX, true, &seen);
    emit(10, 0, true, &seen);
    emit(10, 2, false, &Seen { host: "snapshot", ..seen.clone() });
    let rows = list.city.lock().unwrap();
    let mut notes = list.notes.lock().unwrap();
    let serialize = |notes: &[_]| {
        let mut b = Vec::new();
        assert!(record(&mut b, 2, notes, &rows, &stamp, 1_000_000));
        String::from_utf8(b).unwrap()
    };
    assert_eq!(
        serialize(&notes),
        format!(
            "BUNT69,2,1,7,indirect,{0},1,bounded,1,1000000,draw,1,0\n\
             BUNT69,2,2,7,indirect,{0},1,bounded,1,1000000,indexed,4294967295,1\n\
             BUNT69,2,3,7,indirect,{0},1,empty,1,1000000,mesh,0,1\n\
             BUNT69,2,4,7,indirect,{0},1,snapshot,1,1000000,mesh,2,0\n\
             BUNT69END,2,4,1\n",
            seen.key,
        )
    );
    // Count presence must agree in both directions, including guarded meshes.
    let original = notes[2].0.clone();
    notes[2].0 = original.replace(" count=0x40", "");
    assert!(serialize(&notes).ends_with(",0\n"));
    notes[2].0 = original;
    notes[4].0 = notes[4].0.replace("src_offset=0x10", "src_offset=0x10 count=0x40");
    assert!(serialize(&notes).ends_with(",0\n"));
    notes[4].0 = notes[4].0.replace(" count=0x40", "");
    assert!(serialize(&notes).ends_with(",1\n"));
    for malformed in ["kind=2", "kind=3 max=1", "kind=10 max=4", "kind=0 max=4294967296"] {
        notes[0].0 = format!("indirect [ps] {malformed}");
        assert!(serialize(&notes).ends_with(",0\n"));
    }
}
