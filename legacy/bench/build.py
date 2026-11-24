#!/usr/bin/env python3
"""Build the benchmark firmware (runs inside the dev container; use `./x bench --build`).

  bench/build.py [--print-dir]

Builds every (target, scenario) cell of legacy/tools/bench/matrix.py with the image's arm-none-eabi-gcc into
/cache/bench/<key>/<target>/<scenario>.elf plus manifest.json. CoreMark is fetched at the commit pinned in
sources/manifest.toml (id "coremark-git") into /cache/src-aside/coremark-<commit> and compiled unmodified with our port
(bench/firmware/coremark-port). The key is the sha256 of the firmware tree, this script, the matrix, the
CoreMark commit and the env image tag, so an existing key is never rebuilt.

S5: the Embench-IoT 1.0 kernels (sources/manifest.toml id "embench-iot-git", tag embench-1.0) are fetched the same way
into /cache/src-aside/embench-iot-<commit>, a directory of its own. Only the compiler and linker run on it, never its Python
scripts; each kernel's sources are compiled unmodified (and without our warning flags: upstream's warnings) and linked
with our port (bench/firmware/embench-port).

  --print-dir   print the output directory for this checkout (no build)
"""
import argparse, hashlib, json, os, pathlib, shutil, subprocess, sys, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parents[2]  # the repository: legacy/bench/, sources/
FW = ROOT / "legacy/bench/firmware"
sys.dont_write_bytecode = True  # no __pycache__ in the repo
sys.path.insert(0, str(ROOT / "legacy/tools/bench"))
import matrix  # noqa: E402

CACHE = pathlib.Path(os.environ.get("CORPUS_CACHE", "/cache"))
CFLAGS = ["-mcpu=cortex-m33", "-mthumb", "-mfloat-abi=soft", "-O2", "-g", "-std=gnu11", "-Wall", "-Wextra",
          "-Werror", "-ffreestanding", "-fno-common"]
LDFLAGS = ["-nostartfiles", "--specs=nano.specs", "-Wl,--gc-sections", "-Wl,--no-warn-rwx-segments"]
COREMARK_FILES = ["core_list_join.c", "core_main.c", "core_matrix.c", "core_state.c", "core_util.c"]
COMMAND_TIMEOUT = 3600  # seconds, of each command: a hung fetch or compile fails the build


def pin(source_id):
    src = tomllib.loads((ROOT / "sources/manifest.toml").read_text())["source"]
    e = next(s for s in src if s["id"] == source_id)
    return e["url"], e["revision"].split()[0]


def coremark_pin():
    return pin("coremark-git")


def embench_pin():
    return pin("embench-iot-git")


def hash_tree(d):
    h = hashlib.sha256()
    for p in sorted(x for x in d.rglob("*") if x.is_file()):
        h.update(str(p.relative_to(d)).encode() + b"\0" + p.read_bytes() + b"\0")
    return h.hexdigest()


def cache_key(env_image, commit, embench_commit):
    blob = json.dumps({"firmware": hash_tree(FW), "build": hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest(),
                       "matrix": hashlib.sha256((ROOT / "legacy/tools/bench/matrix.py").read_bytes()).hexdigest(),
                       "coremark": commit, "embench": embench_commit, "env_image": env_image, "cflags": CFLAGS, "ldflags": LDFLAGS},
                      sort_keys=True)
    return hashlib.sha256(blob.encode()).hexdigest()


def run(cmd, cwd=None):
    r = subprocess.run([str(c) for c in cmd], cwd=cwd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                       timeout=COMMAND_TIMEOUT)
    if r.returncode:
        raise RuntimeError(f"command failed: {' '.join(map(str, cmd))}\n{r.stdout}{r.stderr}")
    return r.stdout


def fetch_git(name, url, commit):
    """The source at `commit`, fetched aside and moved in in one step: builds can run at once, without a lock, and none
    deletes what another reads. Only this step and corpus/build.py's create entries in src-aside, whole, so an entry that is
    there is finished. An older tree fills /cache/src/<name>-<commit> in place: that path is not used."""
    dest = CACHE / "src-aside" / f"{name}-{commit}"
    if dest.exists():
        return dest
    tmp = dest.with_name(f".tmp-{dest.name}-{uuid.uuid4().hex[:8]}")
    tmp.mkdir(parents=True)
    try:
        run(["git", "init", "-q"], cwd=tmp)
        run(["git", "remote", "add", "origin", url], cwd=tmp)
        run(["git", "fetch", "-q", "--depth", "1", "origin", commit], cwd=tmp)
        run(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], cwd=tmp)
        try:
            tmp.rename(dest)
        except OSError:
            if not (dest / ".git").exists():
                raise
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return dest


def gen_s4(path, n):
    """S4 image: n distinct leaf functions (straight-line integer code with function-specific constants) called
    once each through a table. Deterministic."""
    lines = ["#include <stdint.h>", ""]
    for i in range(n):
        a, b, c = matrix.s4_params(i)
        body = [f"x = x * 0x{a | 1:08x}u + 0x{b:08x}u;", f"x ^= x >> {c};", f"x += 0x{(a ^ b) & 0xFFFFFFFF:08x}u;",
                f"x = (x << {c % 7 + 1}) | (x >> {32 - (c % 7 + 1)});"] * 6
        lines.append(f"__attribute__((noinline)) static uint32_t f{i}(uint32_t x) {{ " + " ".join(body) + " return x; }")
    lines += ["", "static uint32_t (*const table[])(uint32_t) = {"]
    lines += [f"    f{i}," for i in range(n)]
    lines += ["};", "", "uint32_t s4_run(uint32_t seed) {", "    uint32_t x = seed;",
              "    for (unsigned i = 0; i < sizeof table / sizeof table[0]; i++) x = table[i](x);", "    return x;",
              "}", ""]
    path.write_text("\n".join(lines))


def compile_upstream(srcs, defs, incs, objdir):
    """Objects of third-party sources. They are compiled unmodified and not under our -Wall -Wextra -Werror (their
    warnings are upstream's, Embench's own build does not use them); our port files are compiled with them."""
    objdir.mkdir(parents=True, exist_ok=True)
    objs = []
    for src in srcs:
        obj = objdir / (src.stem + ".o")
        run(["arm-none-eabi-gcc", *[f for f in CFLAGS if f not in ("-Wall", "-Wextra", "-Werror")], "-w", *defs,
             *[f"-I{i}" for i in incs], "-c", src, "-o", obj])
        objs.append(obj)
    return objs


def build_cell(target, scenario, out, work, coremark, embench):
    sources, defines, _ = matrix.SCENARIOS[scenario]
    tdir = FW / "targets" / target
    incs = [FW / "common", tdir, FW / "targets/stm32"]
    srcs = [FW / "common/startup.c", FW / "common/bench.c", tdir / "plat.c"]
    upstream, libs = [], []
    for s in sources:
        if s == "coremark":
            incs = [FW / "coremark-port", coremark] + incs
            srcs += [coremark / f for f in COREMARK_FILES] + [FW / "coremark-port/core_portme.c"]
        elif s.startswith("embench:"):
            kdir = embench / "src" / s.split(":", 1)[1]
            incs = [kdir, embench / "support"] + incs
            upstream += sorted(kdir.glob("*.c")) + [embench / "support/beebsc.c"]
            srcs.append(FW / "embench-port/port.c")
            libs = ["-lm"]
        elif s.startswith("@"):
            gen = work / s[1:]
            gen_s4(gen, defines["S4_FUNCS"])
            srcs.append(gen)
        else:
            srcs.append(FW / s)
    defs = [f"-D{k}={v}" for k, v in defines.items()]
    if scenario == "S1-coremark":
        defs.append(f'-DCOMPILER_FLAGS="{" ".join(CFLAGS)}"')
    elf = out / target / f"{scenario}.elf"
    elf.parent.mkdir(parents=True, exist_ok=True)
    objs = compile_upstream(upstream, defs, incs, work / "obj" / target / scenario)
    run(["arm-none-eabi-gcc", *CFLAGS, *defs, *[f"-I{i}" for i in incs], *srcs, *objs, *LDFLAGS,
         f"-L{FW / 'common'}", "-T", tdir / "memory.ld", f"-Wl,-Map={elf.with_suffix('.map')}", "-o", elf, *libs])
    size = run(["arm-none-eabi-size", "-A", elf])
    text = sum(int(line.split()[1]) for line in size.splitlines() if line.startswith((".text", ".data")))
    return {"target": target, "scenario": scenario, "elf": f"{target}/{scenario}.elf", "defines": defines,
            "sha256": hashlib.sha256(elf.read_bytes()).hexdigest(), "image_bytes": text}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--print-dir", action="store_true")
    a = ap.parse_args()
    env_image = os.environ.get("SIM_ENV_IMAGE")
    if not env_image:
        sys.exit("SIM_ENV_IMAGE is not set; run via ./x bench --build")
    url, commit = coremark_pin()
    embench_url, embench_commit = embench_pin()
    key = cache_key(env_image, commit, embench_commit)
    dest = CACHE / "bench" / key
    if a.print_dir:
        print(dest)
        return
    if (dest / "manifest.json").exists():
        print(f"[bench] firmware cached at {dest}", file=sys.stderr)
        print(dest)
        return
    coremark = fetch_git("coremark", url, commit)
    embench = fetch_git("embench-iot", embench_url, embench_commit)
    stage = CACHE / "bench" / f".tmp-{key}-{uuid.uuid4().hex[:8]}"
    work = stage / "gen"
    work.mkdir(parents=True)
    try:
        cells = [build_cell(t, sc, stage, work, coremark, embench) for t, sc in matrix.firmware_cells()]
        gcc = run(["arm-none-eabi-gcc", "-dumpversion"]).strip()
        manifest = {"cache_key": key, "env_image": env_image, "coremark": {"repo": url, "commit": commit},
                    "embench": {"repo": embench_url, "commit": embench_commit},
                    "gcc": gcc, "cflags": CFLAGS, "ldflags": LDFLAGS, "cells": cells}
        (stage / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
        try:
            stage.rename(dest)
        except OSError:
            if not (dest / "manifest.json").exists():
                raise
    finally:
        shutil.rmtree(stage, ignore_errors=True)  # a failed build, or another build of this key moved in first
    print(f"[bench] built {len(cells)} firmware images -> {dest}", file=sys.stderr)
    print(dest)


if __name__ == "__main__":
    main()
