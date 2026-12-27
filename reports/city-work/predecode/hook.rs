        let word = self.user_at(index);
        // Two additional explicit test-only root words. They are read from
        // b0 alongside the normal source and are never guessed from padding.
        if self.native_mesh64()
            && self.x.p.wave64
            && !mesh_counts_exact()
            && param == 0
            && rp.root == RootType::Constants
            && rp.slot == 0
            && rp.user_data == 0
            && rp.sgprs == 2
            && dword == 1
            && self.x.native.layout.len() == 4
            && !crate::spill::is_spilled(self.x.native)
            && self.s.threads == Some([128, 1, 1])
            && self.x.native.layout[1].root == RootType::ResourceHeap
            && let extra = self.x.native.layout[3]
            && extra.root == RootType::Constants
            && extra.slot == 3
            && extra.sgprs == 2
            && matches!(extra.user_data, 6 | 8)
            && self.x.native.layout[..3]
                .iter()
                .all(|p| p.slot < 3 && u32::from(p.user_data) + p.sgprs <= u32::from(extra.user_data))
        {
            let (Val::I32(slot), Val::I32(origin)) = (self.user(3, 0), self.user(3, 1)) else {
                unreachable!()
            };
            self.test_split = Some((word, slot, origin));
        }
        Val::I32(word)
