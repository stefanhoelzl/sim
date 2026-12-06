//! `vectors-oracle record [--class C] [--all] [--verify] --root DIR --runner ELF` and `vectors-oracle selftest --root DIR
//! --runner ELF` (./x vectors record|gen runs `record` under ./x hw): the board's results of the classes' inputs, the
//! inputs without a result line of their hash (every input with `--all`), each run twice with `--verify`; the
//! self-test before each record, and alone as `selftest`. Outside coverage, as fw-host-cli's adapter.

mod adapter;

use sim_vectors_format::{InputFile, ResultFile};
use std::path::PathBuf;

use vectors_oracle::{Board, Error, Image, Request, Since, selftest};

/// The options.
struct Opts {
    cmd: String,
    class: Option<String>,
    all: bool,
    verify: bool,
    root: PathBuf,
    runner: PathBuf,
}

const USAGE: &str = "usage: vectors-oracle record [--class <slug|a,b|all>] [--all] [--verify] --root DIR --runner ELF
       vectors-oracle selftest --root DIR --runner ELF";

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

/// The classes: those of `--class`, or every inputs file.
fn classes(o: &Opts) -> Result<Vec<String>, String> {
    if let Some(c) = o.class.as_deref().filter(|c| *c != "all") {
        return Ok(c.split(',').map(str::to_owned).collect());
    }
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
    Ok(all)
}

fn read(path: &std::path::Path) -> Result<String, String> {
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

/// The self-test on `board`: each case that differs, then the count.
fn self_test(board: &mut Board<'_, adapter::Stlink>) -> Result<(), String> {
    let wrong = selftest(board).map_err(|e| e.to_string())?;
    for w in &wrong {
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

fn main() {
    match opts().and_then(|o| run(&o)) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("vectors-oracle: {e}");
            std::process::exit(1);
        }
    }
}
