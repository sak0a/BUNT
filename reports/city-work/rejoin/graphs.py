import subprocess as sp
from pathlib import Path
for kind in ['packed','diamond','edge']:
    patch=Path(kind+'.patch').read_text().split('+++ b/crates/jaxe-shader/src/emit/bitcode.rs')[1]
    helper='\n'.join(x[1:] for x in patch.splitlines() if x.startswith('+'))
    call='self.rejoin_indices(0,1,C(123)'+(');' if kind=='edge' else ',Inst(3));')
    code=Path('graphs.rs').read_text().replace('// HELPER',helper).replace('/* CALL */',call)
    Path('standalone.rs').write_text(code)
    sp.run(['rustc','--edition=2024','-O','standalone.rs'],check=True)
    print(kind,sp.check_output(['./standalone'],text=True).strip())
