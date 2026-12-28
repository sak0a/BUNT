// Run through census.py. The last field is an internal consistency check
// for the two private passes. The wrapper never publishes it.
use jaxe_shader::{HwStage, RootType, emit};
use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs};

fn regular(file: &Path) -> Option<Vec<u8>> {
    let m = fs::symlink_metadata(file).ok()?;
    if !m.is_file() || m.len() == 0 || m.len() > (64 << 20) {
        return None;
    }
    fs::read(file).ok()
}

fn marked(data: &[emit::UserData]) -> Option<bool> {
    let mut markers = data.iter().filter(|w| {
        matches!(
            w.root,
            RootType::Other(emit::USER_MESH_SLOT | emit::USER_MESH_ORIGIN)
        )
    });
    let Some(a) = markers.next() else {
        return Some(false);
    };
    if jaxe_shader::sources().contains(&"city-root-predecode-row3-v2") {
        let (last, base) = data.split_last()?;
        let mut source = base.iter().filter(|w| {
            w.root == RootType::Constants && w.slot == a.slot && w.dword == a.dword
        });
        let word = source.next()?;
        return (markers.next().is_none()
            && last == a
            && a.index == 15
            && a.root == RootType::Other(emit::USER_MESH_ORIGIN)
            && matches!(word.index, 12 | 13)
            && word.dword <= word.index
            && source.next().is_none()
            && base.windows(2).all(|p| p[0].index < p[1].index)
            && base.iter().all(|w| {
                w.index < 15 && matches!(w.root, RootType::Constants | RootType::Table)
            }))
        .then_some(true);
    }
    let b = markers.next()?;
    let mark = |index, root| emit::UserData {
        index,
        root: RootType::Other(root),
        slot: 0,
        dword: 1,
    };
    (markers.next().is_none()
        && data.ends_with(&[*a, *b])
        && *a == mark(6, emit::USER_MESH_SLOT)
        && *b == mark(7, emit::USER_MESH_ORIGIN))
    .then_some(true)
}

// Exclusive buckets for the row-3 variant. The last bucket is only a
// necessary condition. It deliberately omits the module-level SSA proof.
fn layout_bucket(source: &[u8], words: &[emit::UserData]) -> Option<usize> {
    use jaxe_shader::{Container, FourCC, native_programs};
    let container = Container::parse(source).ok()?;
    let native = native_programs(container.part(FourCC::DXIL)?.data).ok()?
        .into_iter().find(|p| matches!(
            p.stage, HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
        ))?;
    if native.stage != HwStage::Ms {
        return None;
    }
    Some(if !words.iter().any(|w| {
        matches!(w.index, 12 | 13) && w.root == RootType::Constants
    }) {
        0
    } else if words.iter().any(|w| w.index >= 15) {
        1
    } else if native.layout.iter().any(|p| {
        u32::from(p.user_data).checked_add(p.sgprs).is_none_or(|end| end > 15)
    }) {
        2
    } else if words.iter().any(|w| !matches!(w.root, RootType::Constants | RootType::Table)) {
        3
    } else {
        4
    })
}

fn scan(dir: &Path) -> Option<()> {
    let row = env::args_os().nth(2).is_some_and(|s| s == "--row");
    if emit::MESH_PREDECODE
        && row != jaxe_shader::sources().contains(&"city-root-predecode-row3-v2")
    {
        return None;
    }
    let mut buckets = [0usize; 5];
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let name = path.file_name()?.to_str()?;
        if name.to_ascii_lowercase().ends_with(".mesh.cdxil") {
            if !name.ends_with(".mesh.cdxil") || !files.insert(path) {
                return None;
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    let mut fingerprint = blake3::Hasher::new();
    let mut admitted = 0;
    for path in &files {
        let source = regular(path)?;
        let original = regular(&path.with_extension("dxil"))?;
        let key = blake3::hash(&source);
        if path.file_name()?.to_str()?.strip_suffix(".mesh.cdxil")? != &key.to_hex()[..16] {
            return None;
        }
        fingerprint
            .update(key.as_bytes())
            .update(blake3::hash(&original).as_bytes());
        let host = emit::translate(&source).ok()?;
        let pair = marked(&host.user_data)?;
        let expected = if jaxe_shader::sources().contains(&"city-root-predecode-row3-v2") {
            16
        } else {
            8
        };
        if host.stage != HwStage::Ms
            || host.mesh_emu.is_some()
            || (pair && (!emit::MESH_PREDECODE || host.user_data_dwords() != expected))
            || pair != (host.dxil != original)
        {
            return None;
        }
        if row {
            let base = &host.user_data[..host.user_data.len() - usize::from(pair)];
            let category = layout_bucket(&source, base)?;
            if pair && category != 4 {
                return None;
            }
            buckets[category] += 1;
            fingerprint.update(&[category as u8]);
        }
        admitted += usize::from(pair);
    }
    println!(
        "{} {} {} {}",
        u8::from(emit::MESH_PREDECODE),
        files.len(),
        admitted,
        fingerprint.finalize()
    );
    if row {
        let [a, b, c, d, e] = buckets;
        println!("{a} {b} {c} {d} {e}");
    }
    Some(())
}
fn main() {
    // Reproduce one explicitly chosen profile only. The baseline byte
    // comparison is essential, including on machines using other settings.
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_rdna2(false);
    emit::set_host_rx6000(false);
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    if env::args_os()
        .nth(1)
        .is_none_or(|d| scan(Path::new(&d)).is_none())
    {
        std::process::exit(2)
    }
}
