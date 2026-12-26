//! Offline structural screen for the two mesh IDs in tests/amd_lod.rs.
//! Never persist shader bytes. No edits to the cache or to real shader IR.
use super::{SCREEN, STATUS};
use crate::emit;
use std::io::{self, Read};

fn record(mut file: impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut size = [0; 4];
    if file.read(&mut size[..1])? == 0 {
        return Ok(None);
    }
    file.read_exact(&mut size[1..])?;
    let n = u32::from_le_bytes(size) as usize;
    if !(1..=64 << 20).contains(&n) {
        return Err(io::Error::other("unexpected shader record length"));
    }
    let mut data = vec![0; n];
    file.read_exact(&mut data)?;
    Ok(Some(data))
}

#[test]
fn lengths() {
    let mut input = &[2, 0, 0, 0, 42, 37][..];
    assert_eq!(record(&mut input).unwrap().unwrap(), [42, 37]);
    assert!(record(input).unwrap().is_none());
    for bad in [&[1, 0][..], &[2, 0, 0, 0, 0], &[0; 4], &[255; 4]] {
        assert!(record(bad).is_err());
    }
}

#[test]
#[ignore = "requires a private shader cache and a dedicated process for the AMD profile"]
fn private_screen() {
    let file = std::fs::File::open(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut reader = io::BufReader::new(file);
    let mut magic = [0; 8];
    reader.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"VICPSHD1");
    let mut targets = [
        ("trees", "8f690b0f5dbbce02", None),
        ("water", "9bfc2a16c35cb95b", None),
    ];
    while let Some(bytes) = record(&mut reader).unwrap() {
        let hash = blake3::hash(&bytes);
        if let Some((_, _, slot)) = targets
            .iter_mut()
            .find(|(_, id, _)| **id == hash.to_hex()[..16])
        {
            if let Some(previous) = slot {
                assert!(previous == &bytes, "ambiguous prefix");
            } else {
                *slot = Some(bytes);
            }
        }
    }

    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_rdna3(0x7550, "AMD Radeon RX 9070 XT");
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    for (name, _, bytes) in targets {
        let Some(input) = bytes else {
            println!("mesh-screen {name} unknown (missing)");
            continue;
        };
        let before = emit::translate(&input);
        SCREEN.set(true);
        let observed = emit::translate(&input);
        SCREEN.set(false);
        let result = STATUS.take();
        if let (Ok(a), Ok(b)) = (before, observed) {
            assert!(a.dxil == b.dxil, "observer changed output");
            let label = match result {
                None => "unknown (no mesh)",
                Some(Ok(())) => "structural candidate only",
                Some(Err("multiple mesh finalizations")) => "unknown (multiple mesh finalizations)",
                Some(Err(reason)) => reason,
            };
            println!("mesh-screen {name} {label}");
        } else {
            println!("mesh-screen {name} unknown (translation failed)");
        }
    }
}
