from pathlib import Path
import run,sys,subprocess as sp
shapes=('budget63','budget64','existing')
source=Path('fixture.rs').read_text()
a=source.index('    let sig = container::signature(')
b=source.index('                let p = crate::spill::build',a)
c=source.index('                assert!(names.contains(',b)
d=source.index('                let shader = super::translate_built(',c)
e=source.index('            }\n        }\n    }\n}',d)
source=source[:a]+'''    for shape in ["budget63","budget64","existing"] {
                let mut sigs=vec![position.clone()];
                if shape!="existing" {
                    for i in 1..16 {
                        let cols = if shape=="budget63" && i==15 {3}else{4};
                        sigs.push(SigElement {name:"TEXCOORD".into(), index:i-1,kind:0,comp:9,interp:2,row:Some(i),col:0,cols,usage:0,half:false});
                    }
                }
                let sig=container::signature(&sigs,false);
                let extra=container::signature(&[SigElement {name:"EXTRA".into(), index:0,kind:0,comp:5,interp:1,row:Some(1),col:0,cols:1,usage:0,half:false}], false);
                let bytes=if shape=="existing" {container::build(&[(b"OSG1",&sig),(b"PSG1",&extra)])} else {container::build(&[(b"OSG1",&sig)])};
                let c = crate::dxbc::Container::parse(&bytes).unwrap();
                let native=guest("select",true,128);
                let wide=true;
                let name=format!("w64-{shape}-128");
'''+source[b:c]+source[d:e]+'''    }
}
'''
run.EXPECTED={f'w64-{shape}-128.dxil' for shape in shapes}
if __name__=='__main__':
    d=Path(sys.argv[1])
    path=d/'build/crates/jaxe-shader/src/emit/wave_guest.rs'
    path.write_text(source)
    run.emit(d/'build',d/'budget','fixed',16712191,False,overrides={'JAXE_TEST_WAVE_BFE':'4'})
