//! Offline structural screen for the two mesh IDs in tests/amd_lod.rs.
//! The screen never persists shader bytes. Only the separate, ignored private
//! bundle test writes translations to a local staging directory.
use super::REQUEST;
use super::{SCREEN, STATUS};
use crate::emit;
use crate::native::HwStage;
use std::io::{self, Read};
use std::path::Path;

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

const PAIRS: [(&str, &str, &str); 2] = [
    ("trees", "8f690b0f5dbbce02", "271a87c54ac648a5"),
    ("water", "9bfc2a16c35cb95b", "6590393ed93ff071"),
];

fn records<const N: usize>(ids: [&str; N]) -> [Option<Vec<u8>>; N] {
    let file = std::fs::File::open(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut reader = io::BufReader::new(file);
    let mut magic = [0; 8];
    reader.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"VICPSHD1");
    let mut targets = ids.map(|_| None);
    while let Some(bytes) = record(&mut reader).unwrap() {
        let hash = blake3::hash(&bytes);
        if let Some(i) = ids.iter().position(|id| **id == hash.to_hex()[..16]) {
            let slot = &mut targets[i];
            if let Some(previous) = slot {
                assert!(previous == &bytes, "ambiguous prefix");
            } else {
                *slot = Some(bytes);
            }
        }
    }

    targets
}

fn profile() {
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_rdna3(0x7550, "AMD Radeon RX 9070 XT");
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
}

fn observe(input: &[u8]) -> Option<(emit::HostShader, Option<super::Outcome>)> {
    let before = emit::translate(input).ok()?;
    assert!(STATUS.get().is_none() && REQUEST.get().is_none());
    SCREEN.set(true);
    let observed = emit::translate(input);
    SCREEN.set(false);
    let result = STATUS.take();
    assert!(before == observed.ok()?, "observer changed output");
    Some((before, result))
}

#[test]
#[ignore = "requires a private shader cache and a dedicated process for the AMD profile"]
fn private_screen() {
    let targets = records(PAIRS.map(|(_, mesh, _)| mesh));
    profile();
    for ((name, _, _), bytes) in PAIRS.into_iter().zip(targets) {
        let Some(input) = bytes else {
            println!("mesh-screen {name} unknown (missing)");
            continue;
        };
        if let Some((original, result)) = observe(&input) {
            if original.stage != HwStage::Ms || original.mesh_emu.is_some() {
                println!("mesh-screen {name} unknown (no mesh)");
                continue;
            }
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

fn variant(input: &[u8], original: &emit::HostShader, reverse: bool) -> Option<Vec<u8>> {
    assert!(STATUS.get().is_none() && !SCREEN.get());
    assert!(REQUEST.replace(Some(reverse)).is_none());
    let changed = emit::translate(input);
    let consumed = REQUEST.take().is_none();
    let status = STATUS.take();
    let mut host = changed.ok()?;
    let dxil = std::mem::replace(&mut host.dxil, original.dxil.clone());
    // A request is consumed once. A retry with ordinary code can't qualify.
    (consumed && status == Some(Ok(())) && host == *original && dxil != original.dxil)
        .then_some(dxil)
}

fn bundle_pair(
    dir: &Path,
    name: &str,
    mesh: Option<&[u8]>,
    pixel: Option<&[u8]>,
) -> (&'static str, &'static str) {
    let save = |tag, bytes: &[u8]| {
        std::fs::write(dir.join(format!("{name}-{tag}.dxil")), bytes).unwrap();
    };
    let ps = pixel.and_then(|input| {
        let host = emit::translate(input).ok()?;
        if host.stage != HwStage::Ps {
            return None;
        }
        save("ps", &host.dxil);
        if let Ok(quad) = emit::translate_quad_masked(input)
            && quad.stage == HwStage::Ps
            && quad.dxil != host.dxil
        {
            save("ps_quad", &quad.dxil);
        }
        Some(())
    });
    let Some(input) = mesh else {
        return ("missing", "mesh record");
    };
    let Some((original, result)) = observe(input) else {
        return ("unavailable", "mesh translation");
    };
    if original.stage != HwStage::Ms || original.mesh_emu.is_some() {
        return ("unavailable", "mesh stage");
    }
    save("ms", &original.dxil);
    if pixel.is_none() {
        return ("missing", "pixel record");
    }
    if ps.is_none() {
        return ("unavailable", "pixel translation");
    }
    match result {
        Some(Ok(())) => (),
        Some(Err("multiple mesh finalizations")) | None => {
            return ("unavailable", "ambiguous mesh finalization");
        }
        Some(Err(reason)) => return ("rejected", reason),
    }
    let (Some(lt), Some(gt)) = (
        variant(input, &original, false),
        variant(input, &original, true),
    ) else {
        return ("unavailable", "mesh variant");
    };
    if lt == gt || emit::translate(input).ok().as_ref() != Some(&original) {
        return ("unavailable", "indistinct variants or unstable baseline");
    }
    save("ms_lt", &lt);
    save("ms_gt", &gt);
    ("ready", "")
}

#[test]
#[ignore = "private, local-only replay bundle via reports/native_keys/bundle.py"]
fn private_bundle() {
    for flag in [
        "JAXE_TEST_PRIVATE_LOCAL_ONLY",
        "JAXE_TEST_EARLY_KEY",
        "JAXE_TEST_COMPACT_KEY",
    ] {
        assert_eq!(std::env::var(flag).as_deref(), Ok("1"));
    }
    let dir = std::env::var_os("JAXE_TEST_BUNDLE_DIR").unwrap();
    let dir = Path::new(&dir);
    assert!(dir.is_absolute() && dir.read_dir().unwrap().next().is_none());
    let [a, b] = PAIRS;
    let [ma, pa, mb, pb] = records([a.1, a.2, b.1, b.2]);
    profile();
    for ((name, mesh, pixel), ms, ps) in [(a, ma, pa), (b, mb, pb)] {
        let (status, reason) = bundle_pair(dir, name, ms.as_deref(), ps.as_deref());
        std::fs::write(
            dir.join(format!("{name}.status")),
            format!("{mesh}\t{pixel}\t{status}\t{reason}"),
        )
        .unwrap();
    }
}
