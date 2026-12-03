"""Runs the translator mutants of planted.toml, targeted.toml, and mechanical.toml on a set of ISA vector files.

usage: uv run --no-project run.py VECTORS OUT [--only ID,ID,...] [--jobs N] [--shards N] [--check]

VECTORS is a directory of vector files (tests/vectors/thumb, or another root's thumb); OUT gets one line a mutant,
written as it goes, so that a run with the same OUT goes on where the last stopped:
  ID|CLASS|FILE|TOTAL|file:n file:n ...|fault      n vectors of the file fail, with `+k` where k of them panicked the
                                                   translator or killed the process; TOTAL is 0 for "not caught"
  ID|CLASS|FILE|nobuild||fault
The line of id `-` is the unmutated translator's and must be 0. `--check` only checks that each mutant applies once.

The translator is COMMIT's, not the checkout's: a scratch copy below target/mutants-systematic/, where each mutant is
applied, built, and undone. The seam, in the scratch copy only, is one test appended to
crates/sim-isa-armv8m/tests/isa/main.rs (SEAM below): the runner's `directory()` is hardcoded, so the test reads its
vectors from SIM_VECTORS with the runner's own `parse`, `ran_on`, and `verdict`, and prints what fails; a failing vector's
memory is dropped, so that a stray byte fails no other vector. Lints that a mutant may trip are off in the copy.
"""
import argparse
import os
import pathlib
import subprocess
import sys
import tarfile
import io
import time
import tomllib

COMMIT = "ea770a2bd3d0470ce33eb83cd4e0930bdb65e7f3"  # the fast-tests tip whose translator the lists are written for
HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[4]
BASE = ROOT / "target" / "mutants-systematic"
TREE = BASE / "tree"
SRC = TREE / "crates/sim-isa-armv8m/src"
PATHS = ["crates", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml"]
STALL = 60  # seconds a shard may take without an end: an endless loop of the vector it is at
SEAM = r'''

/// The mutant runner's seam: every vector of the files SIM_FILES of the directory SIM_VECTORS from the SIM_SKIP-th.
#[test]
fn mutant_vectors() {
    use std::io::Write as _;
    let dir = PathBuf::from(std::env::var("SIM_VECTORS").unwrap());
    let skip: usize = std::env::var("SIM_SKIP").unwrap().parse().unwrap();
    let mut out = std::fs::OpenOptions::new().append(true).open(std::env::var("SIM_OUT").unwrap()).unwrap();
    let mut translator = translator_of_a_test();
    let (mut space, mut n) = (zeros(), 0);
    for file in std::env::var("SIM_FILES").unwrap().split(' ') {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let class = fields(text.lines().next().unwrap_or_default()).nth(1).unwrap_or_default().to_owned();
        for v in &parse(file, &text).unwrap() {
            n += 1;
            if n <= skip {
                continue;
            }
            writeln!(out, "@{n} {file}").unwrap();
            let expected = (class != "undefined").then(|| class.as_str());
            let before = std::mem::replace(&mut space, AddressSpaceBuilder::new().build());
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let run = ran_on(&mut translator, core_on(v, before));
                let mut end = verdict(v, &v.outcome, &run);
                if !json(file) && decoded(&v.insn).map(|(class, _)| class) != expected {
                    end = Err("decodes to another instruction".to_owned());
                }
                (end, run.memory)
            }));
            match ran {
                Ok((Ok(()), memory)) => space = cleared(memory, v),
                Ok((Err(_), _)) => {
                    writeln!(out, "!{file}").unwrap();
                    space = zeros();
                }
                Err(_) => {
                    writeln!(out, "#{file}").unwrap();
                    (space, translator) = (zeros(), translator_of_a_test());
                }
            }
        }
    }
    writeln!(out, "end").unwrap();
}
'''


def prepare():
    """The scratch copy of COMMIT: the crates, with the seam and with lints that deny turned down."""
    if TREE.exists():
        # A run that was killed may have left its mutant: the sources are written anew, with COMMIT's times where equal.
        subprocess.run(["rm", "-rf", str(TREE)], check=True)
    TREE.mkdir(parents=True)
    data = subprocess.run(["git", "-C", str(ROOT), "archive", COMMIT, *PATHS], check=True, capture_output=True).stdout
    tarfile.open(fileobj=io.BytesIO(data)).extractall(TREE, filter="data")
    manifest = TREE / "Cargo.toml"
    manifest.write_text(manifest.read_text().replace('"deny"', '"allow"'))
    for lib in TREE.glob("crates/*/src/lib.rs"):
        lib.write_text(lib.read_text().replace("#![deny(", "#![warn("))
    main = TREE / "crates/sim-isa-armv8m/tests/isa/main.rs"
    main.write_text(main.read_text() + SEAM)


def build(jobs):
    """The path of the built test binary, or None where the mutant doesn't build (the compiler's text is in log.txt)."""
    command = [str(ROOT / "x"), "env", "cargo", "test", "-j", str(jobs), "--manifest-path", str(TREE / "Cargo.toml"),
               "--target-dir", "/target/mutants-systematic/build", "-p", "sim-isa-armv8m", "--test", "isa", "--no-run",
               "--offline"]
    r = subprocess.run(["nice", "-n", "15", *command], cwd=ROOT, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, text=True, timeout=1200)
    (BASE / "log.txt").write_text(r.stdout)
    lines = [l for l in r.stdout.splitlines() if "Executable" in l]
    if r.returncode or not lines:
        return None
    return ROOT / "target" / lines[-1].split("(/target/")[1].rstrip(")")


def shard(exe, vectors, files, k):
    """Starts shard `k` of a run: (its state, its process)."""
    state = dict(files=files, out=BASE / f"out-{k}.txt", skip=0, seen=0, counts={}, kills=0, exe=exe, vectors=vectors)
    return state, start(state)


def start(s):
    s["out"].write_text("")
    s["time"] = time.monotonic()
    env = os.environ | {"SIM_VECTORS": str(s["vectors"]), "SIM_FILES": " ".join(s["files"]),
                        "SIM_SKIP": str(s["skip"]), "SIM_OUT": str(s["out"])}
    return subprocess.Popen(["nice", "-n", "15", str(s["exe"]), "--exact", "mutant_vectors", "--test-threads", "1"],
                            env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def collect(s):
    """Counts a finished process's lines; whether it got to its end, else the vector it was at has failed."""
    last, ended = None, False
    for line in s["out"].read_text().splitlines():
        if line[0] == "@":
            last = line[1:].split(" ")
            s["pending"] = last
        elif line == "end":
            ended = True
        else:
            c = s["counts"].setdefault(line[1:], [0, 0])
            c[0] += 1
            c[1] += line[0] == "#"
    if not ended:
        assert last, "a shard ended before its first vector"
        c = s["counts"].setdefault(last[1], [0, 0])
        c[0] += 1
        c[1] += 1
        s["skip"], s["kills"] = int(last[0]), s["kills"] + 1
    return ended


def run(exe, vectors, shards):
    """{file: (failing, panicked)} of every vector file, and whether a shard was given up after 1000 killed runs."""
    names = sorted((p for p in vectors.iterdir() if p.suffix == ".txt" or p.name.startswith("fp_nocp")),
                   key=lambda p: -p.stat().st_size)
    going = [shard(exe, vectors, [p.name for p in names[k::shards]], k) for k in range(shards)]
    states, given_up = [s for s, _ in going], False
    while going:
        s, p = going.pop(0)
        try:
            p.wait(timeout=0.2)
        except subprocess.TimeoutExpired:
            if time.monotonic() - s["time"] < STALL:
                going.append((s, p))
                continue
            p.kill()
            p.wait()
        if not collect(s):
            if s["kills"] < 1000:
                going.append((s, start(s)))
            else:
                given_up = True
    counts = {}
    for s in states:
        counts.update(s["counts"])
    return counts, given_up


def apply(m):
    path = SRC / m["file"]
    text = path.read_text()
    assert text.count(m["old"]) == 1, f"{m['id']}: its text is {text.count(m['old'])} times in {m['file']}"
    path.write_text(text.replace(m["old"], m["new"]))
    return path, text


def measure(m, args):
    exe = build(args.jobs)
    if not exe:
        return "nobuild|"
    counts, given_up = run(exe, args.vectors.resolve(), args.shards)
    files = " ".join(f"{f}:{n}" + (f"+{k}" if k else "") for f, (n, k) in sorted(counts.items()))
    return f"{sum(n for n, _ in counts.values())}{'(given up)' if given_up else ''}|{files}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("vectors", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--only")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--shards", type=int, default=4)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    mutants = [m for name in ("planted", "targeted", "mechanical")
               for m in tomllib.loads((HERE / f"{name}.toml").read_text())["m"]]
    assert len({m["id"] for m in mutants}) == len(mutants), "an id twice"
    if args.only:
        mutants = [m for m in mutants if m["id"] in args.only.split(",")]
    prepare()
    for m in mutants:
        path, text = apply(m)
        path.write_text(text)
    if args.check:
        return print(f"{len(mutants)} mutants apply")
    done = {l.split("|")[0] for l in args.out.read_text().splitlines()} if args.out.exists() else set()
    unmutated = dict(id="-", file="", fault="the unmutated translator")
    unmutated["class"] = ""
    for m in [unmutated, *mutants]:
        if m["id"] in done:
            continue
        saved = apply(m) if m["file"] else None
        try:
            line = f"{m['id']}|{m['class']}|{m['file']}|{measure(m, args)}|{m['fault']}"
        finally:
            if saved:
                saved[0].write_text(saved[1])
        with args.out.open("a") as out:
            out.write(line + "\n")
        print(line[:150], flush=True)
        if m["id"] == "-" and "|0||" not in line:
            sys.exit("the unmutated translator fails")


main()
