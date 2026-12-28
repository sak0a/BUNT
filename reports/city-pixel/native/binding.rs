//! Observes the same root cache and PSO that prepare_for just bound.
use super::{Arg, HostPipeline, Root, RootType, State, This};
use crate::city69::Seen;
use windows::core::Interface;

impl State {
    pub(super) fn screen69(&self, p: &HostPipeline) -> Seen {
        let mut seen = p.city.clone();
        if self.host_pipeline != p.pso.as_raw() as usize || p.mesh_emu.is_some() {
            seen.key = "-".into();
            seen.host = "pipeline";
        } else if seen.host == "selected" {
            seen.host = self.packet69(p).unwrap_or_else(|s| s);
        }
        seen
    }

    fn packet69(&self, p: &HostPipeline) -> Result<&'static str, &'static str> {
        use jaxe_shader::emit::{SLOT_SHIFTS, SLOT_STRIDES};
        let ps = p.stages.get(1).ok_or("pipeline")?;
        let (param, 4) = ps.user_data.ok_or("roots")? else {
            return Err("roots");
        };
        if self.host_roots[0] != p.root.as_raw() as usize {
            return Err("roots");
        }
        let sent = &self.sent.had[0];
        let constants = sent
            .get(param as usize)
            .filter(|c| c.kind == Arg::Constants as u8 && c.words.len() == 4)
            .ok_or("roots")?;
        let packet = &constants.words;
        let t = ps.translated();
        if ps.quad {
            let mut masks = t.host.user_data.iter().filter(|u| u.index == 3);
            if !masks
                .next()
                .is_some_and(|u| u.root == RootType::Other(jaxe_shader::emit::USER_QUAD_MASK))
                || masks.next().is_some()
                || packet[3] != self.quad_bits
                || packet[3] > 15
            {
                return Err("roots");
            }
            if packet[3] == 0 {
                return Err("empty");
            }
        }
        for index in 0..2 {
            let mut matching = t.host.user_data.iter().filter(|u| u.index == index);
            let u = matching.next().ok_or("roots")?;
            if matching.next().is_some() || u.root != RootType::Constants {
                return Err("roots");
            }
            let Some(Root::Constants(guest)) = self.graphics.get(usize::from(u.slot)) else {
                return Err("roots");
            };
            if guest.get(u.dword as usize) != Some(&packet[index as usize]) {
                return Err("roots");
            }
        }
        if self.host_heaps != self.heaps || self.heaps[0] == 0 {
            return Err("heap");
        }
        let heap = crate::descriptor::heap(self.heaps[0] as This);
        if heap.samplers() {
            return Err("heap");
        }
        let host = heap.existing69().ok_or("heap")?;
        for (slot, gpu) in [
            (SLOT_STRIDES, host.strides_gpu()),
            (SLOT_SHIFTS, host.shifts_gpu()),
        ] {
            let mut found = ps.root_srvs.iter().filter(|&&(s, _)| s == slot);
            let &(_, n) = found.next().ok_or("roots")?;
            let arg = sent.get(n as usize).ok_or("roots")?;
            if found.next().is_some()
                || arg.kind != Arg::Srv as u8
                || arg.value == 0
                || gpu != Some(arg.value)
            {
                return Err("heap");
            }
        }
        let slot = (packet[1] & 1023) as usize;
        // A sweep drains changed slots before processing them. Hold the
        // sweep guard while sampling so a drained slot cannot look clean.
        let _sweep = super::HEAP_PICKS.try_lock().map_err(|_| "sweep")?;
        let (pair, width) = host.slot69(slot).ok_or("snapshot")?;
        Ok(crate::city69::classify(packet[0], pair, width))
    }
}
