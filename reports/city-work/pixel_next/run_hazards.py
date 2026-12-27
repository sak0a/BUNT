from pathlib import Path
src=Path('trial/crates/jaxe-shader/src/emit/bitcode/opt.rs')
p=Path('unit/crates/jaxe-shader/src/emit/bitcode/opt.rs')
s=src.read_text()
i=s.index('    #[test]\n    fn raw_coalescing_respects_stores_atomics_barriers_and_status()')
p.write_text(s[:i]+Path('hazards.rs').read_text()+'\n'+s[i:])
