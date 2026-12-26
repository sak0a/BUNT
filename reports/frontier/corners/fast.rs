        // Probe only. Use the same triangle predicate as the emulation path,
        // but select the complete packed word once before extracting indices.
        if self.mesh_limits.is_none() && self.mesh_counts.is_none()
            && !self.relay_b && MESH_PROBE.get().is_none()
            && let (Some(mesh), Some(t)) = (self.s.mesh, self.s.threads)
            && mesh.max_vertices.min(t[0]).is_power_of_two()
        {
            let field = super::corner_index_mask();
            let limit = mesh.max_vertices.min(t[0]);
            let reject = super::mesh_emu::triangle_culled(&mut self.s, c, x, limit, field);
            let safe = self.s.m.select(c, reject, z, x);
            let mask = self.s.m.i32(field);
            let mut args = [flat, z, z, z];
            for (k, index) in args[1..].iter_mut().enumerate() {
                let shift = self.s.m.i32(k as u32 * 10);
                let word = self.s.m.bin(c, Bin::LShr, safe, shift);
                *index = self.s.m.bin(c, Bin::And, word, mask);
            }
            let void = self.s.t.void;
            self.s.op(c, "emitIndices", Attr::NoUnwind, void, 169, &args);
            self.end_guarded(at, &[]);
            return Ok(());
        }
