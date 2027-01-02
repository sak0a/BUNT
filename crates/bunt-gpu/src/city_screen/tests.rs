use super::*;

fn seen(program: u32, quad: bool, verdict: &'static str) -> Seen {
    Seen {
        ps: format!("{program:064x}"),
        quad,
        verdict,
        guest: format!("m{program}/p{program}"),
    }
}

// The text around the words is what `draw.rs` writes for each kind of command.
fn direct(size: &str, mark: &str) -> Note {
    (
        format!(
            "{size} [mesh m1, pixel p1] targets [\"0x1 3840x2160 f10\"] state [cull 2] | m1: u0=0x91 tables []{mark} {{mem card}}"
        ),
        None,
    )
}

fn indirect((kind, max, counted): (u32, u32, bool), options: &str, mark: &str) -> Note {
    let count = if counted {
        " count=0x40 count_gpu=0x300 count_id=32 count_owned=true"
    } else {
        ""
    };
    let call = call_word(kind, max, counted);
    let text = format!(
        "indirect [mesh m1, pixel p1] frame=7 list=9 kind={kind} max={max} stride=12 args=0x10 part=None \
         exec_gpu=0x100{options}{count}{call} [mesh m1, pixel p1] targets [] state [count=2] tables []{mark} {{mem card}}"
    );
    (text, None)
}

#[test]
fn a_mesh_barrier_or_guard_does_not_hide_the_count_buffer() {
    let mark = seen(1, false, "snapshot").mark(7);
    for options in [
        "",
        " mesh_barrier=1",
        " mesh_guard=1 src_offset=0x10 mesh_check=Budgeted",
        " mesh_barrier=1 mesh_guard=1 src_offset=0x10 mesh_check=Dimensions",
    ] {
        for counted in [false, true] {
            let (draws, stages, bad) = rows(
                1,
                &[indirect((10, 91, counted), options, &mark)],
                &[5, 30],
                1000,
            );
            assert_eq!(bad, None, "{options}");
            let (ps, counted) = (format!("{:064x}", 1), u8::from(counted));
            assert_eq!(
                draws,
                format!(
                    "BUNT69,1,1,7,indirect,{ps},0,snapshot,25,1000,mesh,91,{counted}\nBUNT69END,1,1,1\n"
                )
            );
            assert_eq!(stages, "1,1,m1/p1\n");
        }
    }
}

#[test]
fn every_command_of_a_mixed_stream_is_one_row_with_the_program_bound_then() {
    // xorshift: the same streams each run.
    let mut state = 0x7364_920b_u32;
    let mut pick = |n: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state % n
    };
    let (mut commands, mut submissions, mut counted_calls, mut zero_limits, mut dispatches) =
        (0, 0, 0, 0, 0);
    for batch in 1..=512 {
        let (mut notes, mut stamps, mut truth) =
            (Vec::new(), vec![u64::from(pick(1000))], Vec::new());
        let mut bound = (1, false);
        for _ in 0..pick(120) {
            if pick(3) == 0 {
                // A state change between two submissions, which has no marker.
                bound = (pick(9), pick(2) == 1);
            }
            let (program, quad) = bound;
            let mark = seen(program, quad, "snapshot").mark(u64::from(batch));
            let ticks = u64::from(pick(5000));
            let mut row = |kind: &str, empty: bool, call: Option<(&str, u32, bool)>| {
                let verdict = if empty { "empty" } else { "snapshot" };
                truth.push((
                    kind.to_owned(),
                    format!("{program:064x}"),
                    quad,
                    verdict,
                    ticks,
                    call.map(|(op, max, counted)| (op.to_owned(), max, counted)),
                ));
            };
            let size = [0, 1, 91, u32::MAX];
            notes.push(match pick(8) {
                0 => {
                    let (n, k) = (size[pick(4) as usize], pick(3));
                    row("draw", n == 0 || k == 0, None);
                    direct(&format!("draw {n}x{k}"), &mark)
                }
                1 => {
                    let (n, k) = (size[pick(4) as usize], pick(3));
                    row("indexed", n == 0 || k == 0, None);
                    direct(&format!("indexed {n}x{k}"), &mark)
                }
                2 => {
                    let n = size[pick(4) as usize];
                    row("mesh", n == 0, None);
                    direct(&format!("mesh {n}"), &mark)
                }
                3 => {
                    dispatches += 1;
                    // A compute dispatch between draws keeps the pixel program out of its marker.
                    indirect((2, 1 + pick(4), pick(2) == 1), "", "")
                }
                4 => ("pipeline sync 0x420: 1 global".to_owned(), None),
                _ => {
                    let (kind, op) = [(0, "draw"), (1, "indexed"), (10, "mesh")][pick(3) as usize];
                    let (max, counted) = (size[pick(4) as usize], pick(2) == 1);
                    submissions += 1;
                    counted_calls += u32::from(counted);
                    zero_limits += u32::from(max == 0);
                    row("indirect", max == 0, Some((op, max, counted)));
                    indirect((kind, max, counted), "", &mark)
                }
            });
            stamps.push(stamps.last().unwrap() + ticks);
        }
        let (draws, stages, bad) = rows(batch, &notes, &stamps, 1_000_000);
        assert_eq!(bad, None);
        let mut lines = draws.lines();
        for (i, (kind, ps, quad, verdict, ticks, call)) in truth.iter().enumerate() {
            let call = call.as_ref().map_or(String::new(), |(op, max, counted)| {
                format!(",{op},{max},{}", u8::from(*counted))
            });
            let (serial, quad) = (i + 1, u8::from(*quad));
            let row = format!(
                "BUNT69,{batch},{serial},{batch},{kind},{ps},{quad},{verdict},{ticks},1000000{call}"
            );
            assert_eq!(lines.next(), Some(row.as_str()));
        }
        assert_eq!(
            lines.next(),
            Some(format!("BUNT69END,{batch},{},1", truth.len()).as_str())
        );
        assert_eq!((lines.next(), stages.lines().count()), (None, truth.len()));
        commands += truth.len();
    }
    // The stream reached each case, and none of them grew with its limit or its count.
    assert!(commands > 20_000 && submissions > 5_000 && counted_calls > 2_000);
    assert!(zero_limits > 1_000 && dispatches > 2_000);
}

#[test]
fn a_list_without_every_time_or_marker_word_is_refused() {
    let mark = seen(1, true, "guest").mark(3);
    let good = [
        direct("mesh 5", &mark),
        indirect((10, 4, true), "", &mark),
        ("copy".to_owned(), None),
    ];
    let bad = |notes: &[Note], stamps: &[u64], hz| {
        let (draws, _, bad) = rows(1, notes, stamps, hz);
        assert!(draws.ends_with(if bad.is_some() { ",0\n" } else { ",1\n" }));
        bad.is_some()
    };
    let stamps = [3, 8, 42, 45];
    assert!(!bad(&good, &stamps, 1000));
    assert!(!bad(&[], &[10], 1000), "a list with no command");
    for (stamps, hz) in [
        (&stamps[..3], 1000),
        (&[][..], 1000),
        (&[3, 8, 7, 45], 1000),
        (&stamps, 1),
    ] {
        assert!(bad(&good, stamps, hz));
    }
    let call = call_word(10, 4, true);
    for (from, to) in [
        (mark.as_str(), ""),
        (mark.as_str(), " city69=3,abc"),
        (mark.as_str(), &format!("{mark}{mark}")),
        (call.as_str(), ""),
        (call.as_str(), " city69i=mesh"),
        (call.as_str(), " city69i=mesh,4294967296,1"),
    ] {
        let mut notes = good.clone();
        assert!(notes[1].0.contains(from));
        notes[1].0 = notes[1].0.replace(from, to);
        assert!(bad(&notes, &stamps, 1000), "{from} -> {to}");
    }
    let mut notes = good.clone();
    notes[1].0 = notes[1].0.replace(&call, "").replace(&mark, "");
    assert!(
        bad(&notes, &stamps, 1000),
        "an indirect draw that looks like a dispatch"
    );
    let mut notes = good.clone();
    notes[0].0.push_str(&call);
    assert!(
        bad(&notes, &stamps, 1000),
        "an indirect call's word on a direct draw"
    );
    // A dispatch has neither word, and says nothing about the lists' draws.
    assert!(!bad(&[indirect((2, 4, true), "", "")], &[1, 2], 1000));
}

#[test]
fn a_capture_covers_one_route_and_never_joins_another() {
    let dir = std::env::temp_dir().join(format!("bunt-city-screen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(Session::new("relative".into()).is_err());
    let mut s = Session::new(dir.clone()).unwrap();
    assert!(Session::new(dir.clone()).is_err());
    assert!(s.keep("ab", b"first") && s.keep("ab", b"first"));
    let notes = [direct("draw 3x1", &seen(1, false, "no_ps").mark(8))];
    s.batch(&notes, &[1, 2], 1000); // before the route
    s.route(1, 7, 1, 0, false);
    assert_eq!(s.batch(&notes, &[1, 2], 1000), None);
    assert_eq!(s.batch(&notes, &[1], 1000), rows(1, &notes, &[1], 1000).2);
    s.route(2, 8, 1, 10, true);
    s.batch(&notes, &[1, 2], 1000);
    s.route(3, 9, 1, 0, false);
    assert!(!s.keep("cd", b"after"));
    drop(s);
    let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
    let row = |b| format!("BUNT69,{b},1,8,draw,{:064x},0,no_ps,", 1);
    assert_eq!(
        read("draws.csv"),
        format!(
            "BUNT69FLY,1,7,1,0,0\n{}1,1000\nBUNT69END,1,1,1\n{}0,1000\nBUNT69END,2,1,0\nBUNT69FLY,2,8,1,10,1\nBUNT69FIN,2\n",
            row(1),
            row(2)
        )
    );
    assert_eq!(read("stages.csv"), "1,1,m1/p1\n2,1,m1/p1\n");
    assert_eq!(read("ab.dxil"), "first");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn programs_are_named_by_the_digest_the_reader_checks() {
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(sha256(b"abc").as_deref(), Some(abc));
}

/// A new way to record a title draw has to note a marker with its program, or be listed here as
/// ours. The native front end and the packed calls of noted lists add none: they end at `draw.rs`.
#[test]
fn every_draw_call_site_is_marked_or_known_to_be_ours() {
    let calls = |text: &str| {
        let names = [
            ".DrawInstanced(",
            ".DrawIndexedInstanced(",
            ".DispatchMesh(",
            ".ExecuteIndirect(",
        ];
        text.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .map(|l| names.iter().filter(|n| l.contains(*n)).count())
            .sum::<usize>()
    };
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut found, mut dirs) = (Vec::new(), vec![src.clone()]);
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if path.is_dir() {
                dirs.push(path);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                let n = calls(&std::fs::read_to_string(&path).unwrap());
                if n != 0 {
                    found.push((name, n));
                }
            }
        }
    }
    found.sort();
    let found: Vec<_> = found.iter().map(|(name, n)| (name.as_str(), *n)).collect();
    assert_eq!(
        found,
        [
            ("draw.rs", 9),
            ("draw/ret_b.rs", 1),     // the reticle a refused mesh draw left out
            ("host.rs", 1),           // our clear
            ("indirect.rs", 2),       // split dispatches, a test
            ("mesh_emu.rs", 1),       // Polaris and RX 5000
            ("mesh_emu/pairs.rs", 2), // the same, in pairs
            ("overlay/glass.rs", 1),  // the panel
            ("planes.rs", 1),         // our copy of a plane
        ]
    );
    // In draw.rs: two in the emulated mesh path, and the title's (a mesh dispatch has two forms and
    // one with its count in memory, and a split compute dispatch one), each in a function that
    // notes its marker through `op_text`.
    let text = include_str!("../draw.rs");
    let body = |name: &str| {
        let from = text.find(&format!("fn {name}(")).unwrap();
        let to = text[from..].find("\n    }\n").unwrap();
        &text[from..from + to]
    };
    assert_eq!(calls(body("emulated_mesh")), 2);
    let mut title = 0;
    for name in ["dispatch_mesh", "run_mesh_indirect", "draw", "draw_indexed", "execute_indirect"] {
        title += calls(body(name));
        let marks = if name.contains("mesh") {
            body("record_mesh")
        } else {
            body(name)
        };
        assert_eq!(marks.matches("self.op_text(").count(), 1, "{name}");
    }
    assert_eq!(title, 7);
    // The marker is written after the draw's pipeline is bound, and a dispatch gets no word.
    let text = body("op_text");
    assert!(text.contains("if !compute {\n            text.push_str(&self.city_mark(p));"));
    let label = body("execute_indirect");
    assert_eq!(
        label
            .matches("crate::city_screen::call(kind, max, counter.is_some())")
            .count(),
        1
    );
}
