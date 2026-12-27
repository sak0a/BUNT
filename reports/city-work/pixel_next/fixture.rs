use super::bitcode::{Attr, Term};
use super::container::SigElement;
use super::shader::{SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, Shader};

fn fixture(id: u32) -> Vec<u8> {
    let mut s = Shader::new(true);
    let b = s.entry;
    let slot = match id {
        1 => SLOT_MEMORY,
        2 => SLOT_STRIDES,
        3 => SLOT_TABLES,
        4 => 5,
        _ => SLOT_SHIFTS,
    };
    let h = s.root_srv_handle(slot);
    let h2 = if id == 5 {
        s.root_srv_handle(SLOT_STRIDES)
    } else {
        h
    };
    let offset = if id == 6 {
        8
    } else if id == 7 {
        0
    } else {
        4
    };
    let origin = if id == 8 { 0x0080_0000 - 8 } else { 64 };
    let (a, c) = if id == 9 {
        (68, 64)
    } else {
        (origin, origin + offset)
    };
    let width: u32 = if id == 2 { 3 } else { 2 };
    let mut read = |addr, header, w: u32| {
        let undef = s.m.undef(s.t.i32);
        let k = s.m.i32(addr);
        let mask = s.m.i8(((1u32 << w) - 1u32) as u8);
        let align = s.m.i32(4);
        let v = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[header, k, undef, mask, align],
        );
        [s.m.extract(b, v, 0), s.m.extract(b, v, w - 1)]
    };
    let [x, y] = read(a, h, 2);
    let [z, w] = read(c, h2, width);
    let target = SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp: 9,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 15,
        half: false,
    };
    s.outputs.push(target);
    let zero = s.m.i32(0);
    for (col, v) in [x, y, z, w].into_iter().enumerate() {
        let k = s.m.i8(col as u8);
        s.op(
            b,
            "storeOutput.f32",
            Attr::NoUnwind,
            s.t.void,
            5,
            &[zero, zero, k, v],
        );
    }
    s.m.terminate(b, Term::Ret);
    s.finish()
}
#[test]
fn pixel_sweep() {
    let out = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
    for id in 0..10 {
        std::fs::write(out.join(format!("{id}.dxil")), fixture(id)).unwrap();
    }
}
