from matrix import *
r=harness(Path(sys.argv[1]).resolve())
out=Path(sys.argv[2]).resolve()
build=out/'build'
e=build/'crates/jaxe-shader/src/emit'
p=e/'lower.rs';s=p.read_text()
needle='                    return int(self, a);'
i=s.index(needle,s.index('&& self.s.m.group_srv_word(a)'))
p.write_text(s[:i]+'                    self.s.m.check_bad_inputs(a);\n'+s[i:])
with (e/'bitcode.rs').open('a') as f:f.write((HERE/'probes.rs').read_text())
r.emit(build,out/'mutants', 'fixed', 16712191, overrides={'JAXE_TEST_WAVE_BFE':'4'})
def ops(p):
    return body(p)
for n in sorted(r.EXPECTED):
    left=out/'bb/fixed/16712191'/n
    right=out/'mutants'/n
    r.require(ops(left)==ops(right),n)
print("All 72 post-restoration bodies match candidate.")
