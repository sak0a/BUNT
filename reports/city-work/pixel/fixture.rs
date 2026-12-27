// Synthetic GFX10 PS with viewport position, arithmetic chains and masked/unmasked outputs.
use crate::emit::{lower, container::SigElement};
use crate::native::{NativeProgram, HwStage, StageIo};
use crate::{io,ir,resource,structure};
fn shape(count: usize, wave64: bool, masked: bool) -> Vec<u8> {
    let mut code = vec![];
    for _ in 0..count {
        code.extend([0x1000_02f1u32, 0x0602_0101]); // v_mul_f32 v0, -0.5, v1 ; v_add_f32 v1, v1, v0
    }
    code.extend([0xF800_180F, 0x0302_0100, 0xbf81_0000]);
    let native = NativeProgram {
        stage: HwStage::Ps, wave64, vgprs: 4, layout:Vec::new(), used:Vec::new(),
        io:StageIo::Ps {inputs:Vec::new(), input_addr:0xf00, db_shader_control:0,
            cb_shader_mask:0xf, patches:Vec::new()},
        code:code.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p,&native.layout,native.stage,Some(&st)).unwrap();
    let stage_io = io::raise(&p,&native).unwrap();
    let colour = SigElement{name:"SV_Target".into(), index:0,kind:16,comp:9,interp:0,row:Some(0),col:0,cols:4,usage:15,half:false};
    let position = SigElement{name:"SV_Position".into(), index:0,kind:3,comp:9,interp:4,row:Some(0),col:0,cols:4,usage:15,half:false};
    let parts=lower::Parts{native:&native,p:&p,st:&st,io:&stage_io,res:&res,
        inputs:vec![position], outputs:vec![colour], prims:vec![],mesh_stride:0,unused_texcoords:&[]};
    let build = || lower::lower(&parts).expect("pixel lowering").dxil;
    if masked { lower::with_quad_mask(build) } else { build() }
}
#[test]
fn pixel_sweep() {
    let dir = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
    for w in [32,64] {for k in ["plain","masked"] {for n in [2,48,192] {
        let dxil=shape(n,w==64,k=="masked");
        std::fs::write(dir.join(format!("w{w}-{k}-{n}.dxil")),dxil).unwrap();
    }}}
}
