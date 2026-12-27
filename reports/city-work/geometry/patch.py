from pathlib import Path
import os,run,difflib
root=Path("B/build")
if not root.exists():run.prepare(os.environ['D'],root)
file=os.environ['L']
base=(Path(os.environ['D'])/file).read_text()
s=base
def replace(a,b):
    global s
    assert s.count(a)==1,(a,s.count(a))
    s=s.replace(a,b)
replace('''        let e = self.s.entry;
        let void = self.s.t.void;
        let (v, p) = (''','''        // Offline experiment. An explicit primitive kill can avoid assembly of
        // padded slots. It does not replace the required safe triangle writes.
        // Leave the guest metadata and register packing alone. Charge one
        // aligned dword per primitive even on hosts that store a single bit.
        if self.native_mesh64()
            && !mesh_counts_exact()
            && threads == 128
            && mesh.max_vertices == 128
            && mesh.max_primitives == 128
            && self.s.prims.is_empty()
            && mesh_output_bytes(&self.s.outputs, &[], 128, 128) + 4 * 128
                <= MESH_OUTPUT_LIMIT
        {
            self.s.prims.push(SigElement {
                name: "SV_CullPrimitive".into(),
                index: 0,
                kind: 30,
                comp: 1,
                interp: 1,
                row: None,
                col: 0,
                cols: 1,
                usage: 1,
                half: false,
            });
        }
        let e = self.s.entry;
        let void = self.s.t.void;
        let (v, p) = (''')
replace('''                &[index, z, z, z],
            );
            self.end_guarded(at, &[]);
        }
        Ok(())
    }

    /// `JAXE_MESH_COUNTS=exact`''','''                &[index, z, z, z],
            );
            self.store_mesh_cull(index, None);
            self.end_guarded(at, &[]);
        }
        Ok(())
    }

    // Mirror each write with its matching cull state. Both outputs must use
    // the same guard, slot, and ordering. Never clear a flag on a skipped path.
    fn store_mesh_cull(&mut self, slot: V, rejected: Option<V>) {
        if !matches!(self.s.prims.as_slice(), [e] if e.kind == 30) {
            return;
        }
        let c = self.cur;
        let bit = match rejected {
            Some(v) => self.s.m.cast(c, Cast::ZExt, v, self.s.t.i32),
            None => self.s.m.i32(1),
        };
        let z = self.s.m.i32(0);
        let col = self.s.m.i8(0);
        self.s.op(
            c, "storePrimitiveOutput.i32", Attr::NoUnwind, self.s.t.void, 172,
            &[z, z, col, bit, slot],
        );
    }

    /// `JAXE_MESH_COUNTS=exact`''')
replace('''            self.s.op(c, "emitIndices", Attr::NoUnwind, self.s.t.void, 169, &args);
            self.end_guarded(at, &[]);''','''            self.s.op(c, "emitIndices", Attr::NoUnwind, self.s.t.void, 169, &args);
            self.store_mesh_cull(flat, Some(culled));
            self.end_guarded(at, &[]);''')
replace('''                .op(c, "emitIndices", Attr::NoUnwind, void, 169, &args);
        }''','''                .op(c, "emitIndices", Attr::NoUnwind, void, 169, &args);
            self.store_mesh_cull(flat, Some(culled));
        }''')
(root/file).write_text(s)
Path("cull.patch").write_text(''.join(difflib.unified_diff(base.splitlines(True),s.splitlines(True),'a/'+file,'b/'+file)))
