import importlib.util
import shutil
import sys
from pathlib import Path
here = Path(__file__).parent.resolve()
shapes = ['branch','chain','badslot','badshift','badbase','badroot','group','badlayout']

def build(tree, out):
    spec = importlib.util.spec_from_file_location('guest',tree/'reports/wave64/run.py')
    r = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(r)
    r.EXPECTED = {f'w{w}-{s}-128.dxil' for w in (64,32) for s in shapes}
    path = out/'build'
    r.prepare(tree,path)
    emit = path/'crates/jaxe-shader/src/emit'
    shutil.copyfile(here/'guest.rs',emit/'wave_guest.rs')
    with (emit/'bitcode.rs').open('a') as f:
        f.write('\n'+(here/'predecode.rs').read_text())
    p=emit/'bitcode.rs'
    code=p.read_text().replace("pub(crate) struct Module {", "pub(crate) struct Module {\n    pub(super) prepared: Option<(V,u32)>,")
    p.write_text(code+'\n'+(here/'late.rs').read_text())
    with (emit/'bitcode/opt.rs').open('a') as f:
        f.write('\nimpl Module { pub(crate) fn cleanup_split_trial(&mut self) {self.drop_dead();} }\n')
    p=emit/'shader.rs'
    p.write_text(p.read_text().replace('            self.m.optimise(passes);', '            self.m.optimise(passes);\n            self.m.split_late(self.entry);'))
    p=emit/'lower.rs'
    code=p.read_text()
    for prev,new in (
        ('    user_reads: BTreeMap<u32, UserData>,','    test_split: Option<(V,V,V)>,\n    user_reads: BTreeMap<u32, UserData>,'),
        ('            user_reads: BTreeMap::new(),','            test_split: None,\n            user_reads: BTreeMap::new(),'),
        ('        Val::I32(self.user_at(index))\n    }\n\n    /// The user-data index',
            (here/'hook.rs').read_text()+'    }\n\n    /// The user-data index'),
        ('        let user_data = self.user_reads.values().copied().collect();',
         '''        if let Some((source,slot,origin)) = self.test_split {
            self.s.m.prepared=Some((source,u32::from(self.x.native.layout[3].user_data)));
            self.s.m.split_one_word(source,slot,origin,&std::env::var("JAXE_TEST_MODE").unwrap());
        }
        let user_data = self.user_reads.values().copied().collect();''')):
        if code.count(prev)!=1:
            raise ValueError(prev)
        code=code.replace(prev,new)
    p.write_text(code)
    for profile in ('fixed','exact'):
        for first in (0,6,8):
            for mode in (('control',) if not first else ('control','slot','origin','both','late-slot','late-origin','late-both')):
                r.emit(path,out/f'{profile}-{first}-{mode}',profile,16712191,
                    overrides={'JAXE_TEST_WAVE_BFE':'4','JAXE_TEST_SLOT':str(first),'JAXE_TEST_MODE':mode})

if __name__=='__main__':
    build(*(Path(p).resolve() for p in sys.argv[1:]))
