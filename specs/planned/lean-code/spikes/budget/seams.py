"""seams.py ROOT: adds the steps runner's study seams (study, guest) to the engine of the tree ROOT."""
import pathlib, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim-engine/src/lib.rs'
s = p.read_text()
rep("use __private::Stats;", "use __private::{Stats, Study};")
rep("""    /// A translator whose arena holds `bytes`, at least 1 MiB""", """    /// What the budget spike counts beside [`Stats`] (study code, the steps runner of the longer-blocks spike).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Study {
        /// Guest instructions in the blocks compiled and kept.
        pub instructions: u64,
        /// Always 0 here: the longer-blocks spike's rule.
        pub tries: u64,
        /// Blocks compiled for a stop and not kept.
        pub once: u64,
        /// Runs that started where no block starts and went on inside a block.
        pub resumes: u64,
        /// Runs that started where no block starts and found no block to go on in.
        pub lost: u64,
    }

    /// What the study counted of `translator`.
    #[must_use]
    pub const fn study<I: Translate>(translator: &Translator<I>) -> Study {
        translator.study
    }

    /// The guest addresses of the instructions each cached block holds, in the arena's order.
    #[must_use]
    pub fn guest<I: Translate>(translator: &Translator<I>) -> Vec<Vec<u32>> {
        let base = translator.arena.base();
        let mut starts: Vec<(usize, u32)> = translator
            .cache
            .iter()
            .map(|(key, at)| (at, key.pc))
            .collect();
        starts.sort_unstable();
        starts
            .iter()
            .map(|&(at, pc)| {
                let boundaries = translator.boundaries.pcs(at - base);
                core::iter::once(pc).chain(boundaries).collect()
            })
            .collect()
    }

    /// A translator whose arena holds `bytes`, at least 1 MiB""")
rep("""    boundaries: Boundaries,
    stats: Stats,
""", """    boundaries: Boundaries,
    stats: Stats,
    study: Study,
""")
rep("""                stats: Stats::default(),
""", """                stats: Stats::default(),
                study: Study::default(),
""")
rep("""        Self::write(core, out, key, None)?;
        let start = self.place(out);""", """        Self::write(core, out, key, None)?;
        self.study.instructions += out.boundaries().len() as u64 + 1;
        let start = self.place(out);""")
rep("""        Self::write(core, out, core.isa.key(&core.state), Some(count)).map(|()| {
""", """        Self::write(core, out, core.isa.key(&core.state), Some(count)).map(|()| {
            self.study.once += 1;
""")
rep("""        let (start, from, state, flags) = self.holding(core)?;
""", """        let Some((start, from, state, flags)) = self.holding(core) else {
            self.study.lost += 1;
            return None;
        };
        self.study.resumes += 1;
""")
p.write_text(s)
p = root / 'crates/sim-engine/src/boundaries.rs'
s = p.read_text()
rep("""    /// The boundary at the pc `pc` inside""", """    /// The pcs of the boundaries of the block at the offset `start` of the arena.
    pub(crate) fn pcs(&self, start: usize) -> impl Iterator<Item = u32> {
        self.at(start).1.iter().map(|b| b.pc)
    }

    /// The boundary at the pc `pc` inside""")
p.write_text(s)
