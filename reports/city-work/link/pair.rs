// Test-only experiment. Plan from validated host outputs and an explicit consumer.
// An unknown, pending, indirect or replacement consumer must not count as absent.
use crate::dxbc::{Container, FourCC, u32_at};
use crate::emit::container::SigElement;
use crate::native::{NativeProgram, StageIo, Usage};

pub enum Consumer<'a> {
    VerifiedDepthOnly,
    ValidatedPixel(&'a [u8]),
    Unknown,
}

// Only an allocated float4 position followed by dense whole float4 generic
// TEXCOORD rows. No primitive attributes, packed halves or implicit row lookup.
fn layout(sig: &[SigElement]) -> bool {
    !sig.is_empty()
        && sig.len() <= 32
        && sig.iter().enumerate().all(|(i, e)| {
            e.row == Some(i as u32)
                && e.col == 0
                && e.cols == 4
                && e.comp == 9
                && !e.half
                && if i == 0 {
                    e.kind == 3 && e.index == 0 && e.name.eq_ignore_ascii_case("SV_Position")
                } else {
                    e.kind == 0
                        && e.index == (i - 1) as u32
                        && e.name.eq_ignore_ascii_case("TEXCOORD")
                }
        })
}

fn input_count(pixel: &[u8]) -> Option<usize> {
    let c = Container::parse(pixel).ok()?;
    let part = |cc| c.parts.iter().find(|p| p.fourcc == cc).map(|p| p.data);
    if c.raw.len() != pixel.len()
        || c.parts
            .iter()
            .any(|a| c.parts.iter().filter(|b| a.fourcc == b.fourcc).count() != 1)
    {
        return None;
    }
    let psv = part(FourCC::PSV0)?;
    if u32_at(psv, 0).ok()? < 36
        || *psv.get(28)? != 0
        || u32_at(part(FourCC::DXIL)?, 0).ok()? >> 16 != 0
    {
        return None;
    }
    let raw = part(FourCC::ISG1)?;
    let len = u32_at(raw, 0).ok()? as usize;
    if !(1..=32).contains(&len)
        || u32_at(raw, 4).ok()? != 8
        || raw.len() < 8 + len * 32
        || (0..len).any(|i| raw[8 + 32 * i + 24] != 15)
    {
        return None;
    }
    let sig = super::signature(raw).ok()?;
    layout(&sig).then_some(sig.len())
}

pub fn keep(native: &NativeProgram, outputs: &[SigElement], consumer: Consumer<'_>) -> usize {
    let all = outputs.len();
    let StageIo::Ms(m) = &native.io else {
        return all;
    };
    if !native.wave64
        || m.threads != 128
        || m.max_vertices != 128
        || m.max_primitives != 128
        || m.topology != 2
        || !layout(outputs)
        || m.outputs.len() + 1 != all
        || m.outputs.iter().enumerate().any(|(i, o)| {
            o.fp16
                || o.pack2
                || o.param as usize != i
                || o.row as usize != i + 1
                || o.usage != Usage::Generic
        })
    {
        return all;
    }
    match consumer {
        Consumer::Unknown => all,
        Consumer::VerifiedDepthOnly => 1,
        Consumer::ValidatedPixel(blob) => input_count(blob).unwrap_or(all).min(all),
    }
}
