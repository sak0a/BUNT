"""Exercise the real patched methods in an extracted CPU fixture, without D3D12."""
from pathlib import Path
import hashlib
import shutil
import subprocess as sp
import sys
import tempfile

HERE = Path(__file__).resolve().parent


def require(ok, why):
    if not ok:
        raise ValueError(why)


def between(text, begin, end):
    a = text.index(begin)
    return text[a:text.index(end, a)]


def run(root, work):
    base = Path("crates/jaxe-gpu")
    files = ("Cargo.toml", "src/descriptor.rs", "src/descriptor/host.rs")
    for rel in files:
        dest = work/base/rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(root/base/rel, dest)
    # Pin callers as well as definitions. Any new publication path needs
    # a fresh writer/ownership review before reusing this demonstration.
    digest = hashlib.sha256()
    for path in sorted((root/base/'src').rglob("*.rs")):
        digest.update(path.relative_to(root/base).as_posix().encode())
        digest.update(b'\0')
        digest.update(path.read_bytes().replace(b'\r\n',b'\n'))
    require(digest.hexdigest() == "d7e3a9ac5f69fbc3003680734be42eb8b6a45b4b9b9546f0817a3a9b7fc6e4aa", "GPU tree changed, rerun writer audit")
    sp.run(["git","apply","--whitespace=error",HERE/"host.patch"],cwd=work,check=True)
    source = (work/base/files[2]).read_text()
    top = (work/base/files[1]).read_text()
    require(source.count('self.title_shift(')==2, "title wrappers")
    require(top.count('host::capture::Copying::begin()')==2, "copy wrappers")
    capture = (HERE/"capture.rs").read_text()
    (work/"capture.rs").write_text(capture + '''
pub(crate) fn exhaustion() {
    let c = AtomicU64::new(u64::MAX - 1);
    assert_eq!(ticket(&c), Some(u64::MAX - 1));
    assert_eq!(ticket(&c), None);
    assert_eq!(ticket(&c), None);
}
''')
    exact = (between(source,'pub(crate) struct Shifts {','/// Shifts stored to a table,')+
             between(source,'impl Shifts {',"/// The report's line (diagnostics builds)."))
    method = lambda sig: between(source,sig,'\n    }')+'\n    }\n'
    template = (HERE/'fixture.rs').read_text()
    parts = {
        'SHIFTS':exact,
        'METHODS':method('    pub(crate) fn capture_prefix(')+method('    fn title_shift('),
        'STRIDE':between(source,'        if let Some((_, _, data)) = &self.strides',
                         '        // The shadow of the membership'),
    }
    for k,v in parts.items():
        template = template.replace('// +'+k,v)
    (work/'main.rs').write_text(template)
    sp.run(['rustc','--edition=2024','-O','-Dwarnings','--cfg','feature="city-prefix-capture"',
            'main.rs','-o','proof'],cwd=work,check=True)
    sp.run([work/'proof'],cwd=work,check=True)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as work:
        run(Path(sys.argv[1]).resolve(), Path(work))
