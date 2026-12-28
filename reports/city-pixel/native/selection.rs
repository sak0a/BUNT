//! Capture only the bytes selected by code(1), after quad and replacement decisions.
use super::Stage;
use crate::city69::Seen;

pub(super) fn select(stages: &[Stage], probe: bool, synthetic: bool) -> Seen {
    use jaxe_shader::{Container, FourCC, HwStage};
    let mut out = Seen {
        key: "-".into(),
        quad: false,
        host: "no_ps",
    };
    let Some(ps) = stages.get(1) else {
        return out;
    };
    out.quad = ps.quad || synthetic;
    let t = ps.translated();
    let Some(key) = crate::city69::save(&t.host.dxil) else {
        out.host = "pipeline";
        return out;
    };
    out.key = key;
    out.host = if synthetic || ps.shader.stage != "pixel" || stages.len() != 2 {
        "pipeline"
    } else if probe {
        "probe"
    } else if stages.iter().any(|s| s.translated().replaced) {
        "replaced"
    } else if !(jaxe_shader::emit::host_is_amd_vendor() && jaxe_shader::emit::host_is_amd()) {
        "profile"
    } else if Container::parse(&ps.shader.container)
        .ok()
        .and_then(|c| jaxe_shader::native_programs(c.part(FourCC::DXIL)?.data).ok())
        .is_none_or(|v| v.len() != 1 || v[0].stage != HwStage::Ps || !v[0].wave64)
    {
        "guest"
    } else {
        "selected"
    };
    out
}
