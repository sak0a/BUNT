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
        "indirect batch kind=2 max=1",
        "copy",
        "draw 7x8",
        "indirect batch kind=10 max=4",
    ]
    .iter()
    .map(|text| (text.to_string(), None))
    .collect();
    let row = |at, kind, host| Row {
        at,
        frame: 7,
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
        row(4, "indirect", "indirect"),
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
            "BUNT69,1,1,7,mesh,{0},0,bounded,5,1000\nBUNT69,1,2,7,draw,{0},0,range,1,1000\nBUNT69,1,3,7,indirect,{0},0,indirect,54,1000\nBUNT69END,1,3,1\n",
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
    rows.push(row(4, "indirect", "indirect"));
    assert!(line(&rows, &stamps, 1000).ends_with("BUNT69END,1,3,0\n"));
    rows.pop();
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
