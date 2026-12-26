//! Optional in-memory compiler screen. No shader material is written to disk.
use super::{HwStage, RootType, emit, requested};
use std::io::{self, Read};

const TARGETS: [(&str, &str); 3] = [
    ("trees", "271a87c54ac648a5"),
    ("water", "6590393ed93ff071"),
    ("alternate_water", "8a5351822b1a4929"),
];

fn records(mut source: impl Read) -> io::Result<[Option<Vec<u8>>; 3]> {
    let mut magic = [0; 8];
    source.read_exact(&mut magic)?;
    if &magic != b"VICPSHD1" {
        return Err(io::Error::other("invalid cache header"));
    }
    let mut found = [None, None, None];
    loop {
        let mut size = [0; 4];
        if source.read(&mut size[..1])? == 0 {
            return Ok(found);
        }
        source.read_exact(&mut size[1..])?;
        let n = u32::from_le_bytes(size) as usize;
        if !(1..=64 << 20).contains(&n) {
            return Err(io::Error::other("invalid record length"));
        }
        let mut data = vec![0; n];
        source.read_exact(&mut data)?;
        let hex = blake3::hash(&data).to_hex();
        if let Some(i) = TARGETS.iter().position(|&(_, key)| hex[..16] == *key) {
            if found[i].as_ref().is_some_and(|prior| prior != &data) {
                return Err(io::Error::other("ambiguous prefix"));
            }
            found[i] = Some(data);
        }
    }
}

fn inspect(bytes: &[u8]) -> &'static str {
    let compile = || emit::translate_quad_masked(bytes);
    let Ok(a) = compile() else {
        return "unknown translation";
    };
    if a.stage != HwStage::Ps
        || !a
            .user_data
            .iter()
            .any(|u| u.root == RootType::Other(emit::USER_QUAD_MASK))
    {
        return "unknown mask binding";
    }
    let (result, visits) = requested(true, compile);
    let Ok(mut b) = result else {
        return "unknown candidate";
    };
    if visits != 1 || compile().as_ref().ok() != Some(&a) {
        return "unknown attribution";
    }
    if b == a {
        return "unchanged";
    }
    b.dxil.clone_from(&a.dxil);
    if b != a || !a.root_uavs.is_empty() {
        return "unsupported bindings";
    }
    "compiler candidate, body and state unverified"
}

#[test]
fn rejects_partial_records() {
    let mut input = b"VICPSHD1".to_vec();
    input.extend([2, 0, 0, 0, 1, 2]);
    assert!(
        records(input.as_slice())
            .unwrap()
            .iter()
            .all(Option::is_none)
    );
    for n in [0, 7, 9, 10, 11, 12, 13] {
        assert!(records(&input[..n]).is_err());
    }
    for n in [0u32, (64 << 20) + 1, u32::MAX] {
        input[8..12].copy_from_slice(&n.to_le_bytes());
        assert!(records(input.as_slice()).is_err());
    }
}

#[test]
#[ignore = "optional private, local-only in-memory compiler screen"]
fn private_screen() {
    let path = std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap();
    let file = std::fs::File::open(path).unwrap();
    let found = records(io::BufReader::new(file)).unwrap();
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_rdna3(0x7550, "AMD Radeon RX 9070 XT");
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    for ((name, _), data) in TARGETS.into_iter().zip(found) {
        println!(
            "quad-depth {name} {}",
            data.as_deref().map_or("missing", inspect)
        );
    }
}
