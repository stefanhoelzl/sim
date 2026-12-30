"""measure.py TAG [NAME=VALUE...]: builds the runner with the environment, keeps it as bin/TAG, and counts every benchmark's window."""
import json, os, pathlib, shutil, subprocess, sys, time
sys.dont_write_bytecode = True
root = pathlib.Path(__file__).resolve().parents[2]; here = pathlib.Path(__file__).resolve().parent
sys.path[:0] = [str(root/"tools/bench"), str(root/"tools/gate"), str(root/"tools")]
import bench, build, common
from tool import mold
if __name__ == "__main__":
    tag, env = sys.argv[1], dict(a.split("=") for a in sys.argv[2:])
    os.environ["PATH"] = os.pathsep.join([*mold.env(), os.environ["PATH"]])
    base = {k: v for k, v in os.environ.items() if not k.startswith("SPIKE_")}
    e = {**base, **env}
    (root/"crates/sim/src/lib.rs").touch()
    t = time.time(); u = os.times()
    r = subprocess.run(["cargo", "build", "--release", "-p", "sim-model-bench", "--example", "profile", "--example", "spike"], cwd=root, env=e, capture_output=True, text=True, timeout=1500)
    if r.returncode: sys.exit(r.stderr[-6000:])
    v = os.times(); wall, cpu = time.time() - t, v.children_user - u.children_user
    shutil.copy(root/"target/native/release/examples/profile", here/"bin"/tag)
    shutil.copy(root/"target/native/release/examples/spike", here/"bin"/f"{tag}-micro")
    size = subprocess.run(["size", here/"bin"/tag], capture_output=True, text=True).stdout.split()[6:9]
    got = bench.measure_all(here/"bin"/tag, build.elf_dir(), here/"cg"/tag)
    (here/"json"/f"{tag}.json").write_text(json.dumps({"env": env, "build_wall": wall, "build_cpu": cpu, "size": size, "benchmarks": got}))
    print(tag, env, f"build {wall:.0f} s, {cpu:.0f} s of CPU; text data bss {size}")
