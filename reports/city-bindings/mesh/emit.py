"""Exercise the real BUNT translator on original (unexpanded) guest layouts."""
import importlib.util
import shutil
import subprocess as sp
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
PROFILES = {'fixed': 16712191, 'exact': 16712191, 'amd': 16712191, 'narrow': 16712191,
            'unset': None, 'no-dead': 16712190, 'no-fold': 16712189, 'old': 8323583}
SHAPES = ('branch','chain','badslot','badshift','badbase','badroot','group','badlayout')


def splice(text, start, end, value):
    if text.count(start) != 1 or text.count(end) != 1:
        raise ValueError(f'guest drift at {start}')
    a = text.index(start)
    return text[:a] + value + text[text.index(end, a):]


def prepare(tree, build):
    spec = importlib.util.spec_from_file_location('guest', tree/'reports/wave64/run.py')
    r = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(r)
    r.EXPECTED = {f'w{w}-{s}-128.dxil' for w in (64, 32) for s in SHAPES}
    r.prepare(tree, build)
    text = (tree/'reports/city-work/predecode/guest.rs').read_text()
    # Only the negative control declares a fourth, overlapping parameter.
    text = splice(text, 'let first: u8', 'let p = crate::spill::build', '''if shape == "badlayout" {
                    native.layout.push(RootParam {
                        root: RootType::Constants, table_offset_dwords: 0,
                        sgprs: 2, base_register: 0, user_data: 6, slot: 3,
                    });
                }
                ''')
    text = splice(text, 'let reserved =', 'std::fs::write(out.join', '''let mut words = String::new();
                for u in &shader.user_data {
                    words.push_str(&format!("{} {} {:?} {}\\n", u.index, u.slot, u.root, u.dword));
                }
                std::fs::write(out.join(format!("{name}.words")), words).unwrap();
                std::fs::write(out.join("feature"), if crate::sources().contains(&"city-root-predecode-v1") {
                    "on"
                } else { "off" }).unwrap();
                ''')
    text = text.replace('    let out = std::path::PathBuf', '''    if std::env::var_os("JAXE_TEST_AMD").is_some() {
        super::set_host_amd(true);
        super::set_host_rdna(true);
        super::set_host_rdna2(false);
        super::set_host_native_16bit(true);
        super::set_host_max_wave(64);
        super::set_view_heap_limit(999_999);
        super::set_view_title_limit(std::env::var("JAXE_TEST_AMD").unwrap().parse().unwrap());
    }
    let out = std::path::PathBuf''')
    (build/'crates/jaxe-shader/src/emit/wave_guest.rs').write_text(text)
    return r


def run(tree, out, arm):
    build = out/'build'
    if arm == 'base':
        r = prepare(tree, build)
    else:
        # Keep a single dependency build. Apply to a clean, disposable copy
        # only. Cargo resolves feature state afresh for each compiler run.
        r = prepare(tree, out/f'tree-{arm}')
        shutil.copytree(out/f'tree-{arm}'/'crates', build/'crates', dirs_exist_ok=True)
        sp.run(['git', 'apply', '--whitespace=error', str(HERE/'shader.patch')], cwd=build, check=True)
        if arm == 'on':
            toml = build/'crates/jaxe-shader/Cargo.toml'
            toml.write_text(toml.read_text().replace('[features]', '[features]\ndefault = ["city-root-predecode"]'))
    for profile, mask in PROFILES.items():
        overrides = {'JAXE_TEST_WAVE_BFE':'4'}
        if profile in ('amd', 'narrow'):
            overrides['JAXE_TEST_AMD'] = '606782' if profile == 'amd' else '511'
        r.emit(build, out/f'{profile}-{arm}', 'exact' if profile == 'exact' else 'fixed',
               mask, overrides=overrides)
