//! `vectors-oracle record [--class C] [--all] [--verify] --root DIR --runner ELF` and `vectors-oracle selftest --root DIR
//! --runner ELF` (./x vectors record|gen runs `record` under ./x hw): the board's results of the classes' inputs, the
//! inputs without a result line of their hash (every input with `--all`), each run twice with `--verify`; the
//! self-test before each record, and alone as `selftest`. `vectors-oracle programs record [--group G] [--all] [--verify]
//! --root DIR --images DIR` and `vectors-oracle programs selftest --root DIR --images DIR` do the same for the board's
//! programs, assembled into the images (./x vectors programs record). Outside coverage, as fw-host-cli's adapter.

mod adapter;

use sim_vectors_format::{InputFile, ResultFile};
use std::path::{Path, PathBuf};

use sim_vectors_format::programs::{ResultFile as ProgramResults, hash, with_accesses};
use vectors_oracle::programs::{Group, How, Program, Programs, selftest_names, session};
use vectors_oracle::{Board, Error, Image, Request, Since, classes_of, selftest, selftest_fp};

/// The options.
struct Opts {
    cmd: String,
    class: Option<String>,
    all: bool,
    verify: bool,
    root: PathBuf,
    runner: PathBuf,
}

const USAGE: &str = "usage: vectors-oracle record [--class <slug|a,b|all|fp>] [--all] [--verify] --root DIR --runner ELF
       vectors-oracle selftest --root DIR --runner ELF
       vectors-oracle programs record [--group <name|a,b|all>] [--all] [--verify] --root DIR --images DIR
       vectors-oracle programs selftest --root DIR --images DIR";

fn opts() -> Result<Opts, String> {
    let mut args = std::env::args().skip(1);
    let cmd = args
        .next()
        .filter(|c| c == "record" || c == "selftest")
        .ok_or(USAGE)?;
    let mut o = Opts {
        cmd,
        class: None,
        all: false,
        verify: false,
        root: PathBuf::from("tests/vectors"),
        runner: PathBuf::new(),
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--all" => o.all = true,
            "--verify" => o.verify = true,
            "--class" => o.class = Some(args.next().ok_or(USAGE)?),
            "--root" => o.root = PathBuf::from(args.next().ok_or(USAGE)?),
            "--runner" => o.runner = PathBuf::from(args.next().ok_or(USAGE)?),
            _ => return Err(format!("unknown option {a}\n{USAGE}")),
        }
    }
    Ok(o)
}

/// The classes of `--class`: every inputs file without it.
fn classes(o: &Opts) -> Result<Vec<String>, String> {
    let dir = o.root.join("inputs");
    let mut all: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| {
            e.ok()?
                .file_name()
                .to_str()?
                .strip_suffix(".txt")
                .map(str::to_owned)
        })
        .collect();
    all.sort();
    let text = |class: &str| read(&dir.join(format!("{class}.txt")));
    classes_of(o.class.as_deref(), all, text)
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn record(board: &mut Board<'_, adapter::Stlink>, o: &Opts) -> Result<(), String> {
    let t = Since::now();
    let mut stepped = 0;
    for class in classes(o)? {
        let inputs = InputFile::parse(&read(&o.root.join(format!("inputs/{class}.txt")))?)
            .map_err(|e| format!("{class}: {e}"))?;
        let path = o.root.join(format!("results/{class}.txt"));
        let old = match std::fs::read_to_string(&path) {
            Ok(text) => Some(
                ResultFile::parse(&text, &inputs)
                    .map_err(|e| format!("{}: {e}", path.display()))?,
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let req = Request {
            inputs: &inputs,
            old: old.as_ref(),
            all: o.all,
            verify: o.verify,
        };
        let (results, n) = board.record(&req).map_err(|e| format!("{class}: {e}"))?;
        std::fs::create_dir_all(o.root.join("results")).map_err(|e| e.to_string())?;
        std::fs::write(&path, results.to_text(&inputs).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        stepped += n;
        println!(
            "record {class}: {n} of {} inputs stepped -> {}",
            inputs.inputs.len(),
            path.display()
        );
    }
    let c = board.counts;
    println!(
        "record: {stepped} inputs in {:.1} s; {} batches, {} debugger steps, {} resets{}",
        t.seconds(),
        c.batches,
        c.steps,
        c.resets,
        if o.verify { ", every run twice" } else { "" }
    );
    Ok(())
}

/// The self-test on `board`, then that of the FP cases, which starts where the first passes: each case that differs,
/// then the count.
fn self_test(board: &mut Board<'_, adapter::Stlink>) -> Result<(), String> {
    verdict(&selftest(board).map_err(|e| e.to_string())?)?;
    println!("the FP cases:");
    verdict(&selftest_fp(board).map_err(|e| format!("the FP cases: {e}"))?)
}

/// The self-test's verdict: the cases `wrong` that differ, then their count.
fn verdict(wrong: &[String]) -> Result<(), String> {
    for w in wrong {
        println!("FAIL selftest: {w}");
    }
    let verdict = if wrong.is_empty() { "OK" } else { "FAIL" };
    println!("{verdict} selftest: {} failures", wrong.len());
    if wrong.is_empty() {
        Ok(())
    } else {
        Err("the self-test failed".into())
    }
}

fn run(o: &Opts) -> Result<(), String> {
    let image = Image::parse(
        &std::fs::read(&o.runner).map_err(|e| format!("{}: {e}", o.runner.display()))?,
    )
    .map_err(|e| e.to_string())?;
    let mut probe = adapter::Stlink::open().map_err(|e| e.to_string())?;
    let mut board = Board::open(&mut probe, image).map_err(|e: Error| e.to_string())?;
    // The self-test first, before every record.
    let result = self_test(&mut board).and_then(|()| {
        if o.cmd == "record" {
            record(&mut board, o)
        } else {
            Ok(())
        }
    });
    let release = board.release().map_err(|e| e.to_string());
    result.and(release)
}

/// The options of `programs record|selftest`.
struct ProgramOpts {
    record: bool,
    group: Option<String>,
    how: How,
    root: PathBuf,
    images: PathBuf,
}

/// The options after the word `programs`.
fn program_opts(mut args: impl Iterator<Item = String>) -> Result<ProgramOpts, String> {
    let cmd = args.next();
    let cmd = cmd.filter(|c| c == "record" || c == "selftest");
    let mut o = ProgramOpts {
        record: cmd.ok_or(USAGE)? == "record",
        group: None,
        how: How::default(),
        root: PathBuf::from("tests/vectors/programs"),
        images: PathBuf::new(),
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--all" => o.how.all = true,
            "--verify" => o.how.verify = true,
            "--group" => o.group = Some(args.next().ok_or(USAGE)?),
            "--root" => o.root = PathBuf::from(args.next().ok_or(USAGE)?),
            "--images" => o.images = PathBuf::from(args.next().ok_or(USAGE)?),
            _ => return Err(format!("unknown option {a}\n{USAGE}")),
        }
    }
    Ok(o)
}

/// The names of the entries of `dir`, without the suffix `suffix`, which each has, sorted.
fn names(dir: &Path, suffix: &str) -> Result<Vec<String>, String> {
    let err = |e: std::io::Error| format!("{}: {e}", dir.display());
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(err)? {
        let name = entry.map_err(err)?.file_name();
        let name = name.to_str().and_then(|n| n.strip_suffix(suffix));
        let name = name.ok_or_else(|| format!("{}: a file without {suffix}", dir.display()))?;
        names.push(name.to_owned());
    }
    names.sort();
    Ok(names)
}

fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The group `name` of the inputs: each program with its image, and the results so far.
fn group(o: &ProgramOpts, name: &str) -> Result<Group, String> {
    let dir = o.root.join("inputs").join(name);
    let shared = [
        bytes(&o.root.join("common.inc"))?,
        bytes(&o.root.join("link.ld"))?,
    ];
    let program = |case: String| {
        let source = bytes(&dir.join(format!("{case}.s")))?;
        let source = with_accesses(source, || bytes(&o.root.join("accesses.inc")))?;
        Ok(Program {
            hash: hash(&source, &shared[0], &shared[1]),
            image: bytes(&o.images.join(name).join(format!("{case}.bin")))?,
            name: case,
        })
    };
    let path = results_path(o, name);
    let old = if path.exists() {
        let file = ProgramResults::parse(&read(&path)?);
        Some(file.map_err(|e| format!("{}: {e}", path.display()))?)
    } else {
        None
    };
    Ok(Group {
        name: name.to_owned(),
        programs: names(&dir, ".s")?
            .into_iter()
            .map(program)
            .collect::<Result<_, String>>()?,
        old,
    })
}

fn results_path(o: &ProgramOpts, group: &str) -> PathBuf {
    o.root.join(format!("results/{group}.txt"))
}

/// Records `groups` on `board` and writes their results.
fn record_programs(
    board: &mut Programs<'_, adapter::Stlink>,
    o: &ProgramOpts,
    groups: &[Group],
) -> Result<(), String> {
    let t = Since::now();
    let (files, ran) = board.record(groups, o.how).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(o.root.join("results")).map_err(|e| e.to_string())?;
    for file in &files {
        let path = results_path(o, &file.group);
        std::fs::write(&path, file.to_text().map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let n = file.results.len();
        println!("record {}: {n} programs -> {}", file.group, path.display());
    }
    println!(
        "record: {ran} programs run in {:.1} s{}",
        t.seconds(),
        if o.how.verify { ", each twice" } else { "" }
    );
    Ok(())
}

/// `programs record|selftest`: the self-test, then the record. The files are read before the board is touched, and the
/// session releases it at every end.
fn run_programs(o: &ProgramOpts) -> Result<(), String> {
    let selftest: Vec<Vec<u8>> = selftest_names()
        .map(|n| bytes(&o.images.join(format!("selftest/{n}.bin"))))
        .collect::<Result<_, _>>()?;
    let groups: Vec<String> = match o.group.as_deref().filter(|g| *g != "all") {
        Some(g) => g.split(',').map(str::to_owned).collect(),
        None => names(&o.root.join("inputs"), "")?,
    };
    let groups: Vec<Group> = groups
        .iter()
        .map(|g| group(o, g))
        .collect::<Result<_, _>>()?;
    let mut probe = adapter::Stlink::open().map_err(|e| e.to_string())?;
    let done = session(&mut probe, |board| {
        verdict(&board.selftest(&selftest)?)?;
        if o.record {
            record_programs(board, o, &groups)?;
        }
        Ok::<_, Failure>(())
    });
    done.map_err(|e| e.0)
}

/// Why a session with the programs ended.
struct Failure(String);

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Self(e.to_string())
    }
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Self(e)
    }
}

fn main() {
    let done = if std::env::args().nth(1).as_deref() == Some("programs") {
        program_opts(std::env::args().skip(2)).and_then(|o| run_programs(&o))
    } else {
        opts().and_then(|o| run(&o))
    };
    if let Err(e) = done {
        eprintln!("vectors-oracle: {e}");
        std::process::exit(1);
    }
}
