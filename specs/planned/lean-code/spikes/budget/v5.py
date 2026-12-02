"""v5.py ROOT: variant 5, one read-modify-write of the budget per block: the entry compares (`cmp QWORD [r15 + budget],
max ; jl partial`), each exit takes its own cost off; an entry past the check or at a boundary sets the budget as before
the block, plus the block's cycles before where it enters."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""enum Change {
    Add = 0,
    Sub = 5,
}""", """enum Change {
    Sub = 5,
    Cmp = 7,
}""")
rep("""        self.change_budget(Change::Sub, max);
        x64!(self.asm ; js =>partial);""", """        // Study: variant 5, the entry compares and takes nothing off.
        self.change_budget(Change::Cmp, max);
        x64!(self.asm ; jl =>partial);""")
rep("""    /// Gives back what `cycles` of the block cost less than its max. Clobbers the host flags.
    fn give_back(&mut self, cycles: u32) {
        let spent = BlockCycles::new(cycles).get();""", """    /// Takes the `cycles` of the block an exit costs off the budget (study: variant 5). Clobbers the host flags.
    fn give_back(&mut self, cycles: u32) {
        let spent = BlockCycles::new(cycles).get();""")
rep("""        if back > 0 {
            self.change_budget(Change::Add, BlockCycles::new(back));
        }""", """        let _ = back;
        if spent > 0 {
            self.change_budget(Change::Sub, BlockCycles::new(spent));
        }""")
rep("""            (Err(_), Change::Add) => x64!(self.asm ; add QWORD [BYTE r15 + budget], cycles),
            (Err(_), Change::Sub) => x64!(self.asm ; sub QWORD [BYTE r15 + budget], cycles),""",
    """            (Err(_), Change::Cmp) => x64!(self.asm ; cmp QWORD [BYTE r15 + budget], cycles),
            (Err(_), Change::Sub) => x64!(self.asm ; sub QWORD [BYTE r15 + budget], cycles),""")
# The partial exit took nothing: it gives nothing back (give_back(0) takes nothing off).
p.write_text(s)

p = root / 'crates/sim-engine/src/boundaries.rs'
s = p.read_text()
rep("""    /// The cycles to take off the budget there.
    pub(crate) charge: u32,""", """    /// The block's cycles before where the run enters, which the budget gets on top (study: variant 5).
    pub(crate) charge: u32,""")
rep("            charge: block.max - before,", "            charge: before,")
p.write_text(s)

p = root / 'crates/sim-engine/src/lib.rs'
s = p.read_text()
rep("                charged: out.max().get(),", "                charged: 0,")
rep("""        let start = i64::try_from(left(core) - 1).unwrap_or(i64::MAX);
        let context = &mut *self.context;
        context.budget = start - i64::from(at.charged);""", """        // Study: variant 5. The exits take the block's cycles from its start off: an entry at a boundary sets the budget
        // as before the block, its cycles before the boundary on top; a start past i64::MAX less them is lowered so that
        // the sum fits.
        let before = i64::from(at.charged);
        let start = i64::try_from(left(core) - 1)
            .unwrap_or(i64::MAX)
            .min(i64::MAX - before);
        let context = &mut *self.context;
        context.budget = start + before;""")
rep("""            .charge(CycleCount::new(start.abs_diff(self.context.budget)));""",
    """            .charge(CycleCount::new(
                u64::try_from(start.saturating_sub(self.context.budget)).unwrap_or(0),
            ));""")
rep("""    /// The cycles of the code already taken off its budget.
    charged: u32,""", """    /// The block's cycles before the code (study: variant 5).
    charged: u32,""")
p.write_text(s)
