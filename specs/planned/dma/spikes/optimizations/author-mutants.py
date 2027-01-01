"""rerun.py IDS|BASE OUT [JOBS]: cargo-gamma as `./x mutants` calls it (tools/gate/mutants.py, `tool_args`) on the mutants whose IDs the file IDS lists, or on all that changed since the ref BASE, with one
test thread per process (RUST_TEST_THREADS=1) and JOBS processes at once (-j), so that no test of the instrumented build passes the
watchdog's 300 ms by the load; its artifacts and the list of what isn't killed, or is killed with no test named, in OUT."""
import collections, json, os, pathlib, subprocess, sys
sys.dont_write_bytecode = True
root = next(p for p in pathlib.Path(__file__).resolve().parents if (p / "x").is_file()); sys.path[:0] = [str(root / "tools"), str(root / "tools/gate")]
import mutants, tool.gamma, tool.mold
ids, out = pathlib.Path(sys.argv[1]).read_text().split() if os.path.exists(sys.argv[1]) else None, pathlib.Path(sys.argv[2]).resolve(); out.mkdir(parents=True, exist_ok=True)
if ids is None:
    diff = subprocess.run(["git", "diff", "--no-color", "--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/", "--relative", sys.argv[1]], cwd=root, capture_output=True, text=True, check=True).stdout
    src = ["crates/" + p + "/src" for p in mutants.tomllib.loads((root / "gamma.toml").read_text())["packages"]]; (out / "diff").write_text(mutants.cut(diff, src))
argv = mutants.tool_args(tool.gamma.path(), out, "root", ids); argv[argv.index("--artifact-dir") + 1] = str(out)
argv += ["-j", sys.argv[3] if len(sys.argv) > 3 else "6"]
env = {**os.environ, "RUST_TEST_THREADS": "1", "PATH": os.pathsep.join([*tool.gamma.env(), *tool.mold.env(), os.environ.get("PATH", "")])}
code = subprocess.run(argv, cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=open(out / "console.log", "w"), stderr=subprocess.STDOUT, timeout=10800).returncode
print("exit", code); rows, c = [], collections.Counter()
for f, v in json.loads((out / "gamma-report.json").read_text())["files"].items():
    for m in v["mutants"]:
        if ids is not None and m["id"] not in ids: continue
        kind = m["status"] + ("" if m["status"] != "Killed" or m.get("killedBy") else " unnamed"); c[kind] += 1
        if kind not in ("Killed", "Ignored", "CompileError"): rows.append((f, m["location"]["start"]["line"], m["location"]["start"]["column"], f"{kind} {(m.get('statusReason') or m.get('description') or '')[:200]} [{m['mutatorName']}]", m["id"]))
(out / "left.txt").write_text("".join(f"{f}:{l}:{k}: {t} {i}\n" for f, l, k, t, i in sorted(rows))); print(dict(c))
