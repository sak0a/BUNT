// Append to the real writer in a throwaway crate. Construct only the
// input notes, sidecars and clock samples that would require D3D12.
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let mut session = Session::new((&args[0]).into()).unwrap();
    let mut keys = Vec::new();
    for pair in args[1..].chunks_exact(2) {
        let data = std::fs::read(&pair[1]).unwrap();
        assert!(session.keep(&pair[0], &data));
        assert!(session.keep(&pair[0], &data));
        keys.push(&pair[0]);
    }
    let valid = classify(510, [4, 4], 2048);
    let fail = classify(511, [4, 4], 2048);
    assert_eq!((valid, fail), ("bounded", "range"));
    for step in 0..=14u64 {
        // The two clocks have different origins and are not interchangeable.
        let token = 101 + step;
        session.route(step+1, token, 1, step*100_000, step == 14);
        let mut notes = Vec::new();
        let mut stamps = vec![900u64];
        let mut rows = Vec::new();
        // Width and final bytes can disagree. A guest rejection sharing
        // a pixel program with a valid draw must stay rejected.
        let items = [
            ("mesh", keys[0].as_str(), true, valid, 25u64),
            ("copy", "-", false, "", 77),
            ("indexed", keys[1], false, valid, 9),
            ("draw", keys[0], true, "guest", 101),
            ("mesh", keys[0], true, fail, 60),
            ("mesh", keys[2], true, valid, 11),
            ("draw", "-", false, "no_ps", 1),
            ("indirect", keys[0], true, valid, 200),
            ("dispatch", "-", false, "", 150),
        ];
        for (i,(kind,key,quad,host,us)) in items.into_iter().enumerate() {
            let submission = (kind == "indirect").then_some(Submission {
                op: "mesh", max: 91, counted: true,
            });
            let marker = if submission.is_some() {
                format!("{kind} test kind=10 max=91 stride=12 exec_gpu=0x100 count=0x40")
            } else {
                format!("{kind} test")
            };
            notes.push((marker, None));
            stamps.push(*stamps.last().unwrap() + us*12);
            if !host.is_empty() {
                rows.push(Row { at:i, frame:token, kind, submission,
                    seen: Seen {key:key.to_owned(), quad, host} });
            }
        }
        session.batch(&notes, &rows, &stamps, 12_000_000);
    }
}
