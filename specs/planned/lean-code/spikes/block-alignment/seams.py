"""seams.py ROOT [kept] [nopairs]: stop-blocks/seams.py with the kept path at its committed indentation (ffdf51334).
The steps runner's study seams (study, guest) on the engine of ROOT, with the count of the distinct (key, count) pairs a stop compiles and their code bytes. With `kept`, the feature's tree, where the
count goes into the kept table's miss path. With `nopairs`, without the pairs' map, whose inserts the base makes at
each stop that compiles: the runners of the stops' cost."""
import pathlib, sys

root = pathlib.Path(sys.argv[1]); kept = 'kept' in sys.argv[2:]; pairs = 'nopairs' not in sys.argv[2:]
s = ""


def rep(a, b):
    global s
    assert s.count(a) == 1, (a, s.count(a))
    s = s.replace(a, b)


p = root / 'crates/sim-engine/src/lib.rs'
s = p.read_text()
rep("use __private::Stats;", "use __private::{Stats, Study};")
rep("""    /// A translator whose arena holds `bytes`, at least 1 MiB""", """    /// What the budget spike counts beside [`Stats`].
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Study {
        /// Guest instructions in the blocks compiled and cached.
        pub instructions: u64,
        /// Always 0.
        pub tries: u64,
        /// Blocks compiled for a stop.
        pub once: u64,
        /// Runs that started where no block starts and went on inside a block.
        pub resumes: u64,
        /// Runs that started where no block starts and found no block to go on in.
        pub lost: u64,
        /// The code bytes of each distinct (pc, word, count) a stop compiled, the first time.
        pub pairs: std::collections::HashMap<(u32, u32, usize), usize>,
    }

    /// What the study counted of `translator`.
    #[must_use]
    pub fn study<I: Translate>(translator: &Translator<I>) -> Study {
        translator.study.clone()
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
rep("""    stats: Stats,
    isa: PhantomData""", """    stats: Stats,
    study: Study,
    isa: PhantomData""")
rep("""                stats: Stats::default(),
""", """                stats: Stats::default(),
                study: Study::default(),
""")
place = "self.place(out, out.boundaries().len())" if kept else "self.place(out)"
rep(f"""        Self::write(core, out, key, None)?;
        let start = {place};""", f"""        Self::write(core, out, key, None)?;
        self.study.instructions += out.boundaries().len() as u64 + 1;
        let start = {place};""")
if not kept:
    rep("""            let end = self.arena.end();
            let start = self.place(out);
""", """            let end = self.arena.end();
            let start = self.place(out);
            self.study.once += 1;
""" + ("""            let key = core.isa.key(&core.state);
            let len = self.arena.end() - start;
            self.study.pairs.entry((key.pc, key.word, count.get())).or_insert(len);
""" if pairs else ""))
if kept:
    rep("""            let end = self.arena.end();
            let start = self.place(out, 0);
""", """            let end = self.arena.end();
            let start = self.place(out, 0);
            self.study.once += 1;
""" + ("""            let len = self.arena.end() - start;
            self.study.pairs.entry((span.key.pc, span.key.word, span.count.get())).or_insert(len);
""" if pairs else ""))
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
