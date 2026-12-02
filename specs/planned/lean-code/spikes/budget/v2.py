"""v2.py ROOT: variant 2, the bound: no budget code, no check at a block's entry and no give-back; nothing is charged."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


rep("""        self.max = max;
        let (start, partial) = (self.asm.new_dynamic_label(), self.asm.new_dynamic_label());
        x64!(self.asm ; =>start);
        self.change_budget(Change::Sub, max);
        x64!(self.asm ; js =>partial);
        self.entry = self.offset();
        self.cold.push(Cold::Partial(partial, pc, start));
    }""", """        // Study: variant 2, no budget code (the bound): no check, so no partial exit.
        let _ = pc;
        self.max = max;
        self.entry = self.offset();
    }""")
rep("""        if back > 0 {
            self.change_budget(Change::Add, BlockCycles::new(back));
        }""", """        // Study: variant 2, no give-back.
        let _ = back;""")
p.write_text(s)
