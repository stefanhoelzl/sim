//! The stored L1 vectors as cases for the simulator's own tests.
//!
//! See `tests/vectors/README.md`, "Consuming a vector": every vector of `thumb/*.json` and the QEMU outcome of every disagreement record (QEMU 11 is the
//! reference; the records document Unicorn bugs). One parser and one comparison for every consumer: the IR
//! evaluator, the JIT and the interpreter.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZero;
use std::path::{Path, PathBuf};

use super::state::{Context, CpuSnapshot, FinalState, FpState, MemBlock, Outcome};
use super::vector::{Disagreement, VectorFile, insn_bytes};

/// One instruction from a given state and the outcome the references agree on.
#[derive(Clone, Debug)]
pub struct Case {
    /// The vector's name, or the id of the disagreement record.
    pub name: String,
    /// The instruction in memory order.
    pub insn: Vec<u8>,
    /// The state before the instruction.
    pub initial: CpuSnapshot,
    /// The expected outcome.
    pub expected: Outcome,
}

/// What a consumer observed after running a case's instruction.
pub enum Actual<'a> {
    /// The instruction completed: r0-r15 (r15 = next PC), xPSR, S0-S31 and FPSCR, and the memory byte at an
    /// address.
    Completed {
        /// r0-r15.
        regs: [u32; 16],
        /// xPSR (IPSR 0).
        xpsr: u32,
        /// S0-S31 and FPSCR; compared when the expected final state has FP registers (format 2).
        fp: &'a FpState,
        /// The memory byte at an address.
        byte: &'a dyn Fn(u32) -> u8,
    },
    /// The instruction raised an exception, named as [`Exception::kind`] (`"other"` for any other way it ended).
    Exception(&'a str),
}

impl fmt::Debug for Actual<'_> {
    /// The memory reader is a closure without `Debug` and is left out.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Completed { regs, xpsr, fp, .. } => f
                .debug_struct("Completed")
                .field("regs", regs)
                .field("xpsr", xpsr)
                .field("fp", fp)
                .finish_non_exhaustive(),
            Self::Exception(kind) => f.debug_tuple("Exception").field(kind).finish(),
        }
    }
}

/// Every stored case.
#[derive(Debug)]
pub struct Cases {
    /// The agreeing vectors of `thumb/*.json`.
    pub vectors: Vec<Case>,
    /// The QEMU outcomes of the disagreement records.
    pub disagreements: Vec<Case>,
}

/// `tests/vectors` of this repository.
#[must_use]
pub fn vectors_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors")
}

/// `path: error`, the message for an I/O failure on `path`.
#[must_use]
pub fn io_err(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// The `*.json` vector files in `dir`, sorted.
///
/// # Errors
/// An unreadable directory, naming it.
pub fn vector_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| io_err(dir, &e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    Ok(files)
}

/// Loads the cases under `root` (the layout of `tests/vectors/README.md`).
///
/// # Errors
/// An unreadable or malformed file, naming it.
pub fn load(root: &Path) -> Result<Cases, String> {
    let files = vector_files(&root.join("thumb"))?;
    let mut vectors = Vec::new();
    for loaded in parallel_map(&files, |path| load_vector_file(path)) {
        vectors.extend(loaded?);
    }
    let mut disagreements = Vec::new();
    for path in vector_files(&root.join("disagreements"))? {
        let text = std::fs::read_to_string(&path).map_err(|e| io_err(&path, &e))?;
        let d: Disagreement =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let expected = d
            .outcomes
            .get("qemu")
            .cloned()
            .ok_or_else(|| format!("{}: no QEMU outcome", d.id))?;
        disagreements.push(Case {
            insn: insn_bytes(&d.insn).map_err(|e| format!("{}: {e}", d.id))?,
            name: d.id,
            initial: d.initial,
            expected,
        });
    }
    Ok(Cases {
        vectors,
        disagreements,
    })
}

/// The cases of one vector file.
fn load_vector_file(path: &Path) -> Result<Vec<Case>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| io_err(path, &e))?;
    let file = VectorFile::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    file.tests
        .into_iter()
        .map(|v| {
            Ok(Case {
                insn: insn_bytes(&v.insn).map_err(|e| format!("{}: {e}", v.name))?,
                name: v.name,
                initial: v.initial,
                expected: v.outcome,
            })
        })
        .collect()
}

/// Stores `f` of every item of `from` in the matching slot of `to`.
fn fill<T, R>(from: &[T], to: &mut [Option<R>], f: &impl Fn(&T) -> R) {
    for (item, slot) in from.iter().zip(to) {
        *slot = Some(f(item));
    }
}

/// `f` of every item, in the order of `items`, computed on all cores.
///
/// The stored vectors are thousands of cases
/// and the tests that replay them run in instrumented builds (one thread per contiguous chunk of items; a
/// panic of `f` panics the caller).
pub fn parallel_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(1, NonZero::get);
    let chunk = items.len().div_ceil(threads).max(1);
    let mut results: Vec<Option<R>> = items.iter().map(|_| None).collect();
    std::thread::scope(|s| {
        for (from, to) in items.chunks(chunk).zip(results.chunks_mut(chunk)) {
            let f = &f;
            s.spawn(move || fill(from, to, f));
        }
    });
    results.into_iter().flatten().collect()
}

impl Case {
    /// The context registers to establish before the instruction runs (CPACR, FPDSCR, CONTROL.FPCA and the
    /// stack limits, [`CpuSnapshot::context`]); the S registers and FPSCR to establish are `initial.fp`.
    #[must_use]
    pub fn context(&self) -> Context {
        self.initial.context()
    }

    /// The bytes to place in guest memory before the instruction runs, in this order: the blocks of the
    /// initial state, then the instruction at `regs[15]` (a block overlapping it already contains its bytes).
    #[must_use]
    pub fn memory(&self) -> Vec<(u32, Vec<u8>)> {
        let blocks = self.initial.mem.iter().map(|b| (b.addr, b.data.clone()));
        blocks
            .chain([(self.initial.regs[15], self.insn.clone())])
            .collect()
    }

    /// Compares what the consumer observed with the expected outcome: registers, xPSR (all flags incl. V, Q,
    /// GE and the IT state), S0-S31 and FPSCR (of a format 2 vector) and every byte of the initial blocks, or the exception kind (the state after an
    /// exception entry is not compared).
    ///
    /// # Errors
    /// The first differing field.
    pub fn check(&self, actual: &Actual<'_>) -> Result<(), String> {
        match (&self.expected, actual) {
            (
                Outcome::Final(fin),
                Actual::Completed {
                    regs,
                    xpsr,
                    fp,
                    byte,
                },
            ) => self.check_completed(fin, (regs, *xpsr, fp), byte),
            (Outcome::Exception(want), Actual::Exception(got)) if want.kind() == *got => Ok(()),
            (Outcome::Exception(want), Actual::Exception(got)) => {
                Err(format!("exception: expected {}, got {got}", want.kind()))
            }
            (Outcome::Exception(want), Actual::Completed { .. }) => Err(format!(
                "outcome: expected exception {}, completed",
                want.kind()
            )),
            (Outcome::Final(_), Actual::Exception(got)) => {
                Err(format!("outcome: expected completion, got exception {got}"))
            }
        }
    }

    fn check_completed(
        &self,
        fin: &FinalState,
        (regs, xpsr, fp): (&[u32; 16], u32, &FpState),
        byte: &dyn Fn(u32) -> u8,
    ) -> Result<(), String> {
        let mut differing = fin.regs.iter().zip(regs).enumerate();
        if let Some((i, (want, got))) = differing.find(|(_, (want, got))| want != got) {
            return Err(format!("r{i}: expected {want:#x}, got {got:#x}"));
        }
        if fin.xpsr != xpsr {
            return Err(format!(
                "xpsr: expected {:#010x}, got {xpsr:#010x}",
                fin.xpsr
            ));
        }
        if let Some(want) = &fin.fp {
            Self::check_fp(want, fp)?;
        }
        self.check_memory(&fin.writes, byte)
    }

    /// S0-S31, then FPSCR.
    fn check_fp(want: &FpState, got: &FpState) -> Result<(), String> {
        let mut differing = want.s.iter().zip(&got.s).enumerate();
        if let Some((i, (want, got))) = differing.find(|(_, (want, got))| want != got) {
            return Err(format!("s{i}: expected {want:#010x}, got {got:#010x}"));
        }
        if want.fpscr != got.fpscr {
            return Err(format!(
                "fpscr: expected {:#010x}, got {:#010x}",
                want.fpscr, got.fpscr
            ));
        }
        Ok(())
    }

    /// Every byte of the initial blocks against the initial bytes with the instruction and the recorded
    /// writes applied.
    fn check_memory(&self, writes: &[MemBlock], byte: &dyn Fn(u32) -> u8) -> Result<(), String> {
        let mut expected: BTreeMap<u32, u8> = BTreeMap::new();
        let written = writes.iter().map(|w| (w.addr, w.data.clone()));
        for (addr, data) in self.memory().into_iter().chain(written) {
            expected.extend((addr..).zip(data));
        }
        let addrs = self
            .initial
            .mem
            .iter()
            .flat_map(|b| (b.addr..).zip(&b.data));
        let mut seen = addrs.map(|(a, _)| (a, expected.get(&a).copied().unwrap_or(0), byte(a)));
        match seen.find(|(_, want, got)| want != got) {
            Some((a, want, got)) => Err(format!("mem[{a:#x}]: expected {want:#x}, got {got:#x}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Exception, XPSR_T};

    #[test]
    fn parallel_map_keeps_the_order_of_the_items() {
        let items: Vec<u32> = (0..1000).collect();
        assert_eq!(
            parallel_map(&items, |i| i * 2),
            (0..1000).map(|i| i * 2).collect::<Vec<_>>()
        );
        assert_eq!(parallel_map(&[] as &[u32], |i| *i), Vec::<u32>::new());
    }

    fn case(expected: Outcome) -> Case {
        let mut regs = [0; 16];
        regs[15] = 0x102;
        Case {
            name: "c".into(),
            insn: vec![0x08, 0x44],
            initial: CpuSnapshot {
                regs,
                xpsr: XPSR_T,
                mem: vec![MemBlock {
                    addr: 0x100,
                    data: vec![1, 2, 3, 4, 5, 6, 7, 8],
                }],
                exclusive: None,
                fp: None,
                fixed: None,
            },
            expected,
        }
    }

    fn done(regs: [u32; 16], xpsr: u32, writes: Vec<MemBlock>) -> Outcome {
        Outcome::Final(Box::new(FinalState {
            regs,
            xpsr,
            writes,
            fp: None,
        }))
    }

    /// Memory after the instruction: the block with the instruction at 0x102 and a write at 0x105.
    fn memory(a: u32) -> u8 {
        [1, 2, 0x08, 0x44, 5, 0xAA, 7, 8]
            .get(a.wrapping_sub(0x100) as usize)
            .copied()
            .unwrap_or(0)
    }

    const NO_FP: FpState = FpState {
        s: [0; 32],
        fpscr: 0,
    };

    fn completed(regs: [u32; 16], xpsr: u32) -> Actual<'static> {
        Actual::Completed {
            regs,
            xpsr,
            fp: &NO_FP,
            byte: &memory,
        }
    }

    #[test]
    fn memory_lists_the_blocks_then_the_instruction() {
        let c = case(Outcome::Exception(Exception::Svc));
        assert_eq!(
            c.memory(),
            vec![
                (0x100, vec![1, 2, 3, 4, 5, 6, 7, 8]),
                (0x102, vec![0x08, 0x44])
            ]
        );
    }

    #[test]
    fn a_completed_case_names_the_first_differing_field() {
        let mut regs = [0; 16];
        regs[15] = 0x104;
        let write = MemBlock {
            addr: 0x105,
            data: vec![0xAA],
        };
        let c = case(done(regs, XPSR_T | 1 << 28, vec![write]));
        let ok = completed(regs, XPSR_T | 1 << 28);
        assert_eq!(c.check(&ok), Ok(()));
        let mut wrong = regs;
        wrong[3] = 9;
        assert_eq!(
            c.check(&completed(wrong, XPSR_T | 1 << 28)),
            Err("r3: expected 0x0, got 0x9".into())
        );
        assert_eq!(
            c.check(&completed(regs, XPSR_T)),
            Err("xpsr: expected 0x11000000, got 0x01000000".into())
        );
        let unwritten = case(done(regs, XPSR_T | 1 << 28, vec![]));
        assert_eq!(
            unwritten.check(&ok),
            Err("mem[0x105]: expected 0x6, got 0xaa".into())
        );
        let other = Actual::Completed {
            regs,
            xpsr: XPSR_T | 1 << 28,
            fp: &NO_FP,
            byte: &|a| memory(a) ^ u8::from(a == 0x103),
        };
        assert_eq!(
            c.check(&other),
            Err("mem[0x103]: expected 0x44, got 0x45".into())
        );
    }

    #[test]
    fn debug_shows_the_state_but_not_the_memory_reader() {
        let text = format!("{:?}", completed([0; 16], 7));
        assert!(text.starts_with("Completed { regs: [0, "), "{text}");
        assert!(
            text.contains("xpsr: 7") && text.ends_with(", .. }") && !text.contains("byte"),
            "{text}"
        );
        assert_eq!(
            format!("{:?}", Actual::Exception("svc")),
            r#"Exception("svc")"#
        );
    }

    #[test]
    fn an_exception_case_compares_the_kind() {
        let c = case(Outcome::Exception(Exception::Unaligned));
        assert_eq!(c.check(&Actual::Exception("unaligned")), Ok(()));
        assert_eq!(
            c.check(&Actual::Exception("svc")),
            Err("exception: expected unaligned, got svc".into())
        );
        assert_eq!(
            c.check(&completed([0; 16], 0)),
            Err("outcome: expected exception unaligned, completed".into())
        );
        let d = case(done([0; 16], 0, vec![]));
        assert_eq!(
            d.check(&Actual::Exception("svc")),
            Err("outcome: expected completion, got exception svc".into())
        );
    }

    #[test]
    fn the_stored_cases_load() {
        let cases = load(&vectors_root()).unwrap();
        assert!(cases.vectors.len() >= 4800);
        assert!(cases.disagreements.len() >= 25);
        // The format 2 vectors of the FP classes (A-fp-boot).
        let with_fp = |cases: &[Case]| cases.iter().filter(|c| c.initial.fp.is_some()).count();
        assert!(with_fp(&cases.vectors) >= 2300);
        assert!(with_fp(&cases.disagreements) >= 12);
        assert!(cases.vectors.iter().all(|c| c.insn.len() % 2 == 0));
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sim-l1-replay-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("thumb")).unwrap();
        std::fs::create_dir_all(d.join("disagreements")).unwrap();
        d
    }

    #[test]
    fn broken_files_are_named() {
        let root = tmp("broken");
        let thumb = root.join("thumb/a.json");
        let record = root.join("disagreements/d.json");
        std::fs::write(&thumb, "{").unwrap();
        assert!(load(&root).unwrap_err().contains("a.json"));
        let file = r#"{"format":1,"class":"c","isa":"i","seed":1,"oracles":[],"tests":[
{"name":"c/0 E 4","encoding":"E","insn":"44","initial":{"regs":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"xpsr":16777216},"outcome":{"exception":"svc"}}]}"#;
        std::fs::write(&thumb, file).unwrap();
        assert!(load(&root).unwrap_err().contains("c/0 E 4"));
        std::fs::write(&thumb, file.replace("\"44\"", "\"4408\"")).unwrap();
        std::fs::write(&record, "{").unwrap();
        assert!(load(&root).unwrap_err().contains("d.json"));
        let d = r#"{"id":"d1","class":"c","encoding":"E","insn":"4408","initial":{"regs":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"xpsr":16777216},"outcomes":{"unicorn":{"exception":"svc"}}}"#;
        std::fs::write(&record, d).unwrap();
        assert!(load(&root).unwrap_err().contains("d1: no QEMU outcome"));
        std::fs::write(&record, d.replace("unicorn", "qemu").replace("4408", "44")).unwrap();
        assert!(load(&root).unwrap_err().contains("d1"));
        std::fs::write(&record, d.replace("unicorn", "qemu")).unwrap();
        let cases = load(&root).unwrap();
        assert_eq!(
            (cases.vectors.len(), cases.disagreements[0].name.as_str()),
            (1, "d1")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn format_2_cases_load_with_their_fp_state_and_context() {
        let root = tmp("fp");
        let thumb = root.join("thumb/a.json");
        let record = root.join("disagreements/d.json");
        let regs = "[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]";
        let s = "0,".repeat(31) + "0";
        let initial = format!(
            r#"{{"regs":{regs},"xpsr":16777216,"fp":{{"s":[{s}],"fpscr":7}},"fixed":{{"fpdscr":4194304,"msplim":4096}}}}"#
        );
        let file = format!(
            r#"{{"format":2,"class":"c","isa":"i","seed":1,"oracles":[],"tests":[
{{"name":"c/0 E 4408","encoding":"E","insn":"4408","initial":{initial},"outcome":{{"exception":"no_cp"}}}}]}}"#
        );
        std::fs::write(&thumb, file).unwrap();
        let d = format!(
            r#"{{"id":"d1","class":"c","encoding":"E","insn":"4408","initial":{initial},"outcomes":{{"qemu":{{"exception":"svc"}}}}}}"#
        );
        std::fs::write(&record, d).unwrap();
        let cases = load(&root).unwrap();
        for c in [&cases.vectors[0], &cases.disagreements[0]] {
            assert_eq!(c.initial.fp.as_ref().map(|f| f.fpscr), Some(7));
            // An absent `cpacr` and `control_fpca` take the defaults of a snapshot with FP state.
            assert_eq!(
                c.context(),
                Context {
                    cpacr: crate::state::CPACR_FULL,
                    fpdscr: 0x0040_0000,
                    control_fpca: true,
                    msplim: 4096,
                    psplim: 0,
                }
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_format_1_case_runs_in_the_reset_context() {
        assert_eq!(
            case(Outcome::Exception(Exception::Svc)).context(),
            Context::RESET
        );
    }

    #[test]
    fn a_completed_case_with_fp_state_names_the_first_differing_register() {
        let mut regs = [0; 16];
        regs[15] = 0x104;
        let mut want = FpState {
            s: [0; 32],
            fpscr: 0x0300_0000,
        };
        want.s[5] = 0x3F80_0000;
        let fin = Outcome::Final(Box::new(FinalState {
            regs,
            xpsr: XPSR_T,
            writes: vec![],
            fp: Some(want.clone()),
        }));
        let c = case(fin);
        let run = |fp: &FpState| {
            c.check(&Actual::Completed {
                regs,
                xpsr: XPSR_T,
                fp,
                byte: &|a| if a == 0x105 { 6 } else { memory(a) },
            })
        };
        assert_eq!(run(&want), Ok(()));
        let mut wrong = want.clone();
        wrong.s[5] = 0x7FC0_0000;
        wrong.s[9] = 1;
        assert_eq!(
            run(&wrong),
            Err("s5: expected 0x3f800000, got 0x7fc00000".into())
        );
        wrong.fpscr = 0;
        wrong.s = want.s;
        assert_eq!(
            run(&wrong),
            Err("fpscr: expected 0x03000000, got 0x00000000".into())
        );
        // A format 1 vector compares no FP register.
        let plain = case(done(regs, XPSR_T, vec![]));
        let seen = Actual::Completed {
            regs,
            xpsr: XPSR_T,
            fp: &wrong,
            byte: &|a| if a == 0x105 { 6 } else { memory(a) },
        };
        assert_eq!(plain.check(&seen), Ok(()));
    }

    #[test]
    fn unreadable_files_and_missing_directories_are_named() {
        let root = tmp("unreadable");
        std::fs::create_dir_all(root.join("thumb/dir.json")).unwrap();
        assert!(load(&root).unwrap_err().contains("dir.json"));
        std::fs::remove_dir_all(root.join("thumb/dir.json")).unwrap();
        std::fs::create_dir_all(root.join("disagreements/dir.json")).unwrap();
        assert!(load(&root).unwrap_err().contains("dir.json"));
        std::fs::remove_dir_all(root.join("disagreements")).unwrap();
        assert!(load(&root).unwrap_err().contains("disagreements"));
        std::fs::remove_dir_all(root.join("thumb")).unwrap();
        assert!(load(&root).unwrap_err().contains("thumb"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
