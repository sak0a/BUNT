// Appended to the #67 extracted codec, packet binder and command list recorder.
#[cfg(feature = "city-root-predecode")]
fn main() {
    let mut admitted = 0;
    for arg in std::env::args_os().skip(1) {
        let path = std::path::Path::new(&arg);
        let mut h = control(4);
        h.dxil = std::fs::read(path.with_extension("dxil")).unwrap();
        assert_eq!(&h.dxil[..4], b"DXBC");
        h.user_data = std::fs::read_to_string(path).unwrap().lines().map(|line| {
            let v: Vec<_> = line.split_whitespace().collect();
            let root = match v[2] {
                "Constants" => RootType::Constants,
                "Table" => RootType::Table,
                "Other(267)" => RootType::Other(USER_MESH_ORIGIN),
                _ => panic!("unexpected fixture kind {line}"),
            };
            UserData {
                index: v[0].parse().unwrap(),
                slot: v[1].parse().unwrap(),
                root,
                dword: v[3].parse().unwrap(),
            }
        }).collect();
        let blob = encode(&h);
        let cached = decode(&blob).unwrap();
        assert_eq!(cached, h);
        let Some(index) = mesh_source(&cached) else {
            assert!(!h.user_data.iter().any(mesh_marker));
            assert_eq!(replacement(&h), h);
            continue;
        };
        admitted += 1;
        assert_eq!(&blob[..4], b"VMP2");
        std::fs::write("candidate", &blob).unwrap();
        for magic in [b"VSH1", b"VMP1"] {
            let mut bad = blob.clone();
            bad[..4].copy_from_slice(magic);
            assert!(decode(&bad).is_none());
        }
        let old = replacement(&h);
        assert_eq!(old.user_data, h.user_data[..h.user_data.len()-1]);
        assert_eq!((h.user_data_dwords(), old.user_data_dwords()), (16,16));
        for mode in 0..8 {
            let mut bad = h.clone();
            let field = bad.user_data.last_mut().unwrap();
            match mode {
                0 => field.slot = 9,
                1 => field.index = 14,
                2 => field.dword = 8,
                3 => field.root = RootType::Other(USER_MESH_SLOT),
                4 => bad.stage = HwStage::Ps,
                5 => bad.user_data.insert(0, bad.user_data[0]),
                6 => bad.user_data.reverse(),
                _ => { bad.user_data.pop(); }
            }
            assert!(mesh_source(&bad).is_none());
            let mut bytes = encode(&bad);
            bytes[..4].copy_from_slice(b"VMP2");
            assert!(decode(&bytes).is_none());
        }
        let mut state = State::default();
        let list = HostList::default();
        let dword = (index - 12) as u32;
        state.set_constants(true, 3, &[u32::MAX], dword);
        state.bind(&list, &h);
        assert_eq!(list.list.0.borrow()[0][15], 0);
        state.set_constants(false, 3, &[u32::MAX], dword);
        state.legacy(&list, &h);
        assert_eq!(list.list.0.borrow()[1][15], 0);
        let mut word = u32::MAX;
        for i in 0..16384 {
            state.set_constants(false, 3, &[word], dword);
            state.bind(&list, &cached);
            state.bind(&list, &h);
            let packets = list.list.0.borrow();
            assert_eq!(packets.len(), i+3);
            let p = packets.last().unwrap();
            assert_eq!(p[4],33);
            assert_eq!(p[index], word);
            assert_eq!(p[15], (word / 1024 % 131072) * 16);
            word = word.wrapping_mul(1664525).wrapping_add(1013904223);
        }
        state.sent.forget(false, 3);
        state.bind(&list, &h);
        assert_eq!(list.list.0.borrow().len(), 16387);
        state.bind(&list, &old);
        assert_eq!(list.list.0.borrow().last().unwrap()[15], 0);
    }
    assert_eq!(admitted, 4);
    println!("Passed 65536 changed and repeated binds, legacy packets, cache and replacement controls");
}

#[cfg(not(feature = "city-root-predecode"))]
fn main() {
    let mut blob = std::fs::read("candidate").unwrap();
    assert!(decode(&blob).is_none());
    blob[..4].copy_from_slice(b"VSH1");
    assert!(decode(&blob).is_none());
    let ordinary = control(4);
    assert_eq!(decode(&encode(&ordinary)).unwrap(), ordinary);
}
