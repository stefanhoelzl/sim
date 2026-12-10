#!/usr/bin/env python3
"""Build the pinned firmware corpus (runs inside the dev container; use `./x corpus`).

  corpus/build.py [SUITE...] [--jobs N] [--keys] [--keep-build]

For each suite in corpus/suites.toml: fetch the source at the pinned commit into /cache/src-aside/<suite>-<fetch key>,
build the targets, and store the ELFs plus manifest.json in /cache/corpus/<cache-key>/. The cache key is the
sha256 of (suite, repo, commit, build config, env image tag); the build config includes a recipe version and
the hash of the suite's overlay directory. An existing key is never rebuilt. Upstream trees are never
modified: suites that write into their source tree are built from a copy under /cache/build. Every cache entry is built
aside and moved in in one step (`aside`), so builds of one key can run at once, without a lock. A suite of
`kind = "source"` (`Source`) is a project only read: it is fetched the same way, with the `submodules` it lists, and
nothing is built; its manifest names its source directory.

A build that fails is not cached: the suite has no ELF, a tool it ran failed, or a test failed to build that the suite does
not list in corpus/suites.toml as `expected_failures = [{ name = "...", reason = "..." }]` (`rejected`). The gate applies the
same rule to the manifests in the cache. Its list is not part of the cache key.

  --keys        print suite -> cache dir for the current checkout and exit (no fetch, no build)
  --keep-build  keep the intermediate build directory /cache/build/<suite>-<key>-<unique>, and of a failed build its stage
"""
import argparse, fnmatch, hashlib, json, os, pathlib, re, shutil, struct, subprocess, sys, tomllib, uuid

ROOT = pathlib.Path(__file__).resolve().parent.parent
CORPUS = ROOT / "corpus"
OVERLAYS = CORPUS / "overlays"
CACHE = pathlib.Path(os.environ.get("CORPUS_CACHE", "/cache"))
# Sources and pip packages live in paths only `aside` creates, so an entry that is there is finished. An older tree shares
# this cache and fills /cache/src/<suite>-<commit> and /cache/pyextra/<hash> in place: those paths are not used.
SRC, BUILD, OUT = CACHE / "src-aside", CACHE / "build", CACHE / "corpus"
COMMAND_TIMEOUT = 2 * 3600  # seconds, of each command: a hung fetch or build fails the suite


# ---------------------------------------------------------------------------------------------- helpers

def log(msg):
    print(f"[corpus] {msg}", file=sys.stderr, flush=True)


def run(cmd, cwd=None, env=None, logfile=None, check=True):
    """Run cmd; output goes to logfile (appended) if given, else inherits. Returns the exit code."""
    e = dict(os.environ, **(env or {}))
    if logfile:
        logfile.parent.mkdir(parents=True, exist_ok=True)
        with open(logfile, "a") as f:
            f.write(f"\n$ {' '.join(map(str, cmd))}\n")
            f.flush()
            rc = subprocess.run(list(map(str, cmd)), cwd=cwd, env=e, stdin=subprocess.DEVNULL, stdout=f, stderr=subprocess.STDOUT,
                                timeout=COMMAND_TIMEOUT).returncode
    else:
        rc = subprocess.run(list(map(str, cmd)), cwd=cwd, env=e, stdin=subprocess.DEVNULL, timeout=COMMAND_TIMEOUT).returncode
    if check and rc != 0:
        raise RuntimeError(f"command failed ({rc}): {' '.join(map(str, cmd))}" + (f" (log: {logfile})" if logfile else ""))
    return rc


def out(cmd, cwd=None, env=None):
    return subprocess.run(list(map(str, cmd)), cwd=cwd, env=dict(os.environ, **(env or {})), stdin=subprocess.DEVNULL,
                          capture_output=True, text=True, check=True, timeout=COMMAND_TIMEOUT).stdout.strip()


def sha256_file(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def hash_tree(d):
    """Content hash of every file below d (relative paths + bytes); '' if d does not exist."""
    d = pathlib.Path(d)
    if not d.exists():
        return ""
    h = hashlib.sha256()
    for p in sorted(x for x in d.rglob("*") if x.is_file()):
        h.update(str(p.relative_to(d)).encode() + b"\0" + p.read_bytes() + b"\0")
    return h.hexdigest()


def first_error(logfile, patterns=(r"\berror\b", r"\bError\b", r"FAILED", r"undefined reference")):
    """First line of a build log that looks like the cause of a failure (for the one-line reason)."""
    try:
        lines = pathlib.Path(logfile).read_text(errors="replace").splitlines()
    except OSError:
        return "no build log"
    rx = re.compile("|".join(patterns))
    for line in lines:
        if rx.search(line) and "warnings being treated as errors" not in line:
            return line.strip()[:300]
    return (lines[-1].strip()[:300] if lines else "empty build log")


def elf_info(path):
    """Entry point and PT_LOAD segments of a 32-bit little-endian ELF (enough to know where it loads)."""
    b = pathlib.Path(path).read_bytes()
    if b[:4] != b"\x7fELF" or b[4] != 1:
        return {}
    entry, phoff = struct.unpack_from("<II", b, 24)
    phentsize, phnum = struct.unpack_from("<HH", b, 42)
    segs = []
    for i in range(phnum):
        p_type, _off, vaddr, paddr, filesz, memsz, flags, _align = struct.unpack_from("<8I", b, phoff + i * phentsize)
        if p_type == 1 and memsz:
            segs.append({"vaddr": f"0x{vaddr:08x}", "paddr": f"0x{paddr:08x}", "filesz": filesz, "memsz": memsz,
                         "flags": "".join(c for c, bit in (("r", 4), ("w", 2), ("x", 1)) if flags & bit)})
    return {"entry": f"0x{entry:08x}", "load_segments": segs}


def region(addr):
    a = int(addr, 16)
    if 0x08000000 <= a < 0x08200000:
        return "flash"
    if 0x20000000 <= a < 0x200C0000:
        return "sram"
    return f"other ({addr}; not in STM32U585 flash/SRAM)"


def aside(dest, fill):
    """The cache entry DEST: an existing one counts as built; else `fill(tmp)` fills a directory of its own beside it,
    which then moves in, in one step, so two builds of one entry never see each other's work. When the other build moved
    in first, this one's copy goes. A failed fill leaves nothing behind. No lock."""
    if dest.exists():
        return dest
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(f".tmp-{dest.name}-{uuid.uuid4().hex[:8]}")
    tmp.mkdir()
    try:
        fill(tmp)
        try:
            tmp.rename(dest)
        except OSError:
            if not dest.exists():
                raise
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return dest


def git_fetch(dest, repo, commit, logfile):
    """Shallow checkout of exactly `commit` in the new directory dest."""
    dest.mkdir(parents=True, exist_ok=True)
    run(["git", "init", "-q"], cwd=dest, logfile=logfile)
    run(["git", "remote", "add", "origin", repo], cwd=dest, logfile=logfile)
    run(["git", "fetch", "-q", "--depth", "1", "origin", commit], cwd=dest, logfile=logfile)
    run(["git", "checkout", "-q", "--detach", "FETCH_HEAD"], cwd=dest, logfile=logfile)


def fetch_source(src, repo, commit, logf, submodules=()):
    """The source directory SRC (`source_dir`): `git_fetch` of REPO at COMMIT, then the SUBMODULES (paths) at the commits
    it pins, each shallow; filled aside (`aside`)."""
    def do(d):
        git_fetch(d, repo, commit, logf)
        if submodules:
            run(["git", "submodule", "update", "--init", "--depth", "1", *submodules], cwd=d, logfile=logf)
    return aside(src, do)


def source_dir(stem, spec):
    """The source directory of the fetch SPEC: one per spec, so a gate that fetches another spec of a commit never touches
    the source another gate reads."""
    return SRC / f"{stem}-{hashlib.sha256(json.dumps(spec, sort_keys=True).encode()).hexdigest()[:16]}"


def rejected(s, tests, failures):
    """Why the build result TESTS, FAILURES of suite S does not count as built, one line each: it has no ELF, or a failure
    that S does not list in `expected_failures` under its name with a reason. Nothing: it counts."""
    expected = {e["name"] for e in s.get("expected_failures", []) if e.get("reason")}
    lines = [] if tests else [f"{s['name']}: no ELF built"]
    return lines + [f"{s['name']}: {f['name']}: {f['reason']}" for f in failures if f["name"] not in expected]


def copy_tree(src, dst):
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst, symlinks=True, ignore=shutil.ignore_patterns(".git"))


# ---------------------------------------------------------------------------------------------- zephyr

# Extra builds of one scope entry with one more snippet (corpus/overlays/zephyr/snippets/<snippet>): (scope entry, snippet,
# name suffix). The scenario is named <scenario><suffix>; an acceptance-boot S9 firmware-test case, not a twister scenario of its own.
ZEPHYR_VARIANTS = [("samples/hello_world", "hw-stack-protection", ".hw_stack_protection")]

ZEPHYR_SCOPE = [
    "samples/hello_world",
    "tests/arch/arm",
    # arch-common tests relevant to the core model (tests/kernel/interrupt moved here in v4.x)
    "tests/arch/common/interrupt", "tests/arch/common/semihost", "tests/arch/common/gen_isr_table",
    # representative kernel subset
    "tests/kernel/common", "tests/kernel/sched", "tests/kernel/timer", "tests/kernel/semaphore",
    "tests/kernel/mutex", "tests/kernel/threads", "tests/kernel/context",
    "tests/kernel/fpu_sharing", "tests/kernel/msgq", "tests/kernel/events", "tests/kernel/workq",
]
ZEPHYR_MODULES = ["hal_stm32", "cmsis_6"]


class Zephyr:
    recipe = 2

    def __init__(self, s):
        self.s = s
        self.src = source_dir("zephyr", {"repo": s["repo"], "commit": s["commit"], "modules": ZEPHYR_MODULES})
        self.zbase = self.src / "zephyr"
        self.overlay = OVERLAYS / "zephyr"

    def config(self):
        return {"recipe": self.recipe, "board": self.s["board"], "scope": ZEPHYR_SCOPE,
                "west_modules": ZEPHYR_MODULES, "toolchain": "zephyr (Zephyr SDK)", "snippet": "semihost-console",
                "variants": ZEPHYR_VARIANTS,
                "twister": ["--build-only", "default warnings-as-errors"], "overlay_sha256": hash_tree(self.overlay)}

    def fetch(self, logf):
        def do(src):
            git_fetch(src / "zephyr", self.s["repo"], self.s["commit"], logf)
            run(["west", "init", "-l", "zephyr"], cwd=src, logfile=logf)
            filt = ",".join(["-.*"] + [f"+{m}" for m in ZEPHYR_MODULES])
            run(["west", "config", "manifest.project-filter", "--", filt], cwd=src, logfile=logf)
            run(["west", "update", "--narrow", "-o=--depth=1"], cwd=src, logfile=logf)
        aside(self.src, do)

    def pyextra(self, logf):
        req = self.overlay / "twister-requirements.txt"
        return aside(CACHE / "pyextra-aside" / sha256_file(req)[:16],
                     lambda d: run([sys.executable, "-m", "pip", "install", "-q", "--no-deps", "--target", d, "-r", req],
                                   logfile=logf))

    def build(self, work, dest, jobs, logf):
        env = {"ZEPHYR_BASE": str(self.zbase), "ZEPHYR_TOOLCHAIN_VARIANT": "zephyr",
               "PYTHONPATH": str(self.pyextra(logf)), "CCACHE_DIR": str(CACHE / "ccache")}
        (dest / "zephyr").mkdir()
        tests, failures, filtered = [], [], []
        passes = [(work / "twister", ZEPHYR_SCOPE, "semihost-console", "")]
        passes += [(work / f"twister{suffix}", [scope], f"semihost-console;{snippet}", suffix)
                   for scope, snippet, suffix in ZEPHYR_VARIANTS]
        for tw, scope, snippet, suffix in passes:
            cmd = [sys.executable, self.zbase / "scripts/twister", "--build-only", "-p", self.s["board"],
                   "--outdir", tw, "--report-filtered", "-j", jobs,
                   f"-x=SNIPPET_ROOT={self.overlay}", f"-x=SNIPPET={snippet}"]
            for t in scope:
                cmd += ["-T", t]
            rc = run(cmd, cwd=self.zbase, env=env, logfile=logf, check=False)  # non-zero on any build error
            report = json.loads((tw / "twister.json").read_text())
            if not suffix:
                shutil.copy(tw / "twister.json", dest / "twister.json")
            before = len(failures)
            self.collect(report, tw, dest, snippet, suffix, tests, failures, filtered)
            if rc and len(failures) == before:
                failures.append({"name": tw.name, "reason": first_error(logf), "log": "logs/build.log"})
        return tests, failures, {"filtered": filtered}

    def collect(self, report, tw, dest, snippet, suffix, tests, failures, filtered):
        """Appends the built scenarios of a twister report (outdir tw) to tests, the failed ones to failures and the
        filtered ones to filtered; the entry of a variant build (suffix) is named <scenario><suffix>."""
        for ts in report["testsuites"]:
            name, status = ts["name"], ts["status"]
            entry = name + suffix
            if status == "filtered":
                filtered.append({"name": entry, "path": ts["path"], "reason": ts.get("reason")})
                continue
            bdir = next(iter(tw.glob(f"*/*/{ts['path']}/{name}")), None)
            elf = bdir / "zephyr/zephyr.elf" if bdir else None
            if status in ("error", "failed") or not elf or not elf.exists():
                blog = bdir / "build.log" if bdir else None
                reason = first_error(blog) if blog and blog.exists() else (ts.get("reason") or status)
                if blog and blog.exists():
                    shutil.copy(blog, dest / "logs" / f"{entry}.log")
                failures.append({"name": entry, "path": ts["path"], "status": status,
                                 "twister_reason": ts.get("reason"), "reason": reason,
                                 "log": f"logs/{entry}.log" if blog and blog.exists() else None})
                continue
            shutil.copy(elf, dest / "zephyr" / f"{entry}.elf")
            shutil.copy(bdir / "zephyr/.config", dest / "zephyr" / f"{entry}.config")
            tests.append({"name": entry, "path": ts["path"], "elf": f"zephyr/{entry}.elf",
                          "kconfig": f"zephyr/{entry}.config",
                          "testcases": [tc["identifier"] for tc in ts.get("testcases", [])],
                          "build_config": {"board": self.s["board"], "snippet": snippet,
                                           "scenario": entry},
                          "pass_fail": self.pass_fail(ts["path"], name)})

    def pass_fail(self, path, name):
        d = self.zbase / path
        y = next((d / f for f in ("testcase.yaml", "sample.yaml") if (d / f).exists()), None)
        scen = {}
        if y:
            import yaml  # in the dev image (west dependency)
            doc = yaml.safe_load(y.read_text()) or {}
            scen = dict(doc.get("common", {}), **(doc.get("tests", {}).get(name) or {}))
        harness = scen.get("harness") or ""
        pf = {"channel": "Arm semihosting SYS_WRITEC (0x03), one call per character (Zephyr semihost console)",
              "harness": harness or "ztest (twister default)", "timeout_s": scen.get("timeout", 60)}
        if harness == "console":
            pf["harness_config"] = scen.get("harness_config", {})
            pf["pass"] = "console output matches harness_config regex(es) (type one_line/multi_line, ordered)"
        elif harness in ("", "ztest", "test"):
            pf["pass"] = "line 'PROJECT EXECUTION SUCCESSFUL'"
            pf["fail"] = "line 'PROJECT EXECUTION FAILED', a '>>> ZEPHYR FATAL ERROR' line, or timeout"
            pf["per_testcase"] = "' PASS - <case> in N s' / ' FAIL - ' / ' SKIP - ' lines after 'START - <case>'"
        else:
            pf["harness_config"] = scen.get("harness_config", {})
            pf["pass"] = f"needs twister harness {harness!r} (not supported by the plain console runner)"
        if scen.get("ignore_faults"):
            pf["note"] = "test deliberately triggers faults (ignore_faults)"
        return pf


# ---------------------------------------------------------------------------------------------- embassy

EMBASSY_TARGET = "thumbv8m.main-none-eabihf"


class Embassy:
    recipe = 1

    def __init__(self, s):
        self.s = s
        self.src = source_dir("embassy", {"repo": s["repo"], "commit": s["commit"]})
        self.overlay = OVERLAYS / "embassy"

    def config(self):
        return {"recipe": self.recipe, "package": "tests/stm32", "features": self.s["features"],
                "target": EMBASSY_TARGET, "profile": "release", "toolchain": "rust-toolchain.toml channel",
                "overlay_sha256": hash_tree(self.overlay)}

    def fetch(self, logf):
        fetch_source(self.src, self.s["repo"], self.s["commit"], logf)

    def toolchain(self, logf):
        channel = tomllib.loads((self.src / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
        # The image's RUSTUP_HOME is not persistent; keep extra toolchains in the cache volume, one home per channel, so
        # it is one cache entry. Only the target and components we need are installed (the toml also lists wasm/riscv/
        # armv7a targets).
        env = {"RUSTUP_TOOLCHAIN": channel, "CARGO_HOME": str(CACHE / "cargo")}
        home = aside(CACHE / "rustup-homes" / channel,
                     lambda d: run(["rustup", "toolchain", "install", channel, "--profile", "minimal", "--no-self-update",
                                    "-c", "rust-src", "-c", "llvm-tools", "-t", EMBASSY_TARGET],
                                   env={**env, "RUSTUP_HOME": str(d)}, logfile=logf))
        env["RUSTUP_HOME"] = str(home)
        return env, channel, out(["rustc", "-V"], env=env)

    def expected_bins(self, pkg):
        cargo = tomllib.loads((pkg / "Cargo.toml").read_text())
        feats, todo = set(), [self.s["features"]]
        while todo:  # closure over the package's own features
            f = todo.pop()
            if f in feats or "/" in f:
                continue
            feats.add(f)
            todo += cargo["features"].get(f, [])
        bins = [b["name"] for b in cargo.get("bin", []) if set(b.get("required-features", [])) <= feats]
        return bins, sorted(feats)

    def build(self, work, dest, jobs, logf):
        env, channel, rustc = self.toolchain(logf)
        tree = work / "embassy"
        copy_tree(self.src, tree)
        pkg = tree / "tests/stm32"
        lock = self.overlay / "Cargo.lock"
        if not lock.exists():
            raise RuntimeError(f"missing {lock}; run with --lock to resolve and record it")
        shutil.copy(lock, pkg / "Cargo.lock")
        env["CARGO_TARGET_DIR"] = str(work / "target")
        base = ["cargo", "build", "--locked", "--release", "--target", EMBASSY_TARGET,
                "--features", self.s["features"], "-j", str(jobs)]
        rc = run(base + ["--bins", "--keep-going"], cwd=pkg, env=env, logfile=logf, check=False)
        bins, feats = self.expected_bins(pkg)
        tests, failures = [], []
        (dest / "embassy").mkdir()
        for b in bins:
            elf = work / "target" / EMBASSY_TARGET / "release" / b
            if not elf.exists():
                blog = dest / "logs" / f"{b}.log"
                run(base + ["--bin", b], cwd=pkg, env=env, logfile=blog, check=False)
                failures.append({"name": b, "reason": first_error(blog), "log": f"logs/{b}.log"})
                continue
            shutil.copy(elf, dest / "embassy" / f"{b}.elf")
            m = re.search(r"teleprobe_meta::timeout!\((\d+)\)", (pkg / f"src/bin/{b}.rs").read_text())
            tests.append({"name": b, "elf": f"embassy/{b}.elf",
                          "build_config": {"features": self.s["features"], "target": EMBASSY_TARGET,
                                           "profile": "release", "toolchain": rustc},
                          "pass_fail": {"channel": "defmt over RTT (SEGGER RTT control block '_SEGGER_RTT' in RAM); "
                                                   "decode with the .defmt section of this ELF",
                                        "pass": "defmt info 'Test OK' followed by BKPT (cortex_m::asm::bkpt)",
                                        "fail": "panic-probe: defmt error with the panic message, then UDF/HardFault; or timeout",
                                        "timeout_s": int(m.group(1)) if m else None,
                                        "teleprobe_target": "iot-stm32u585ai",
                                        "note": "linked with link_ram.x unless listed otherwise in build.rs: the runner "
                                                "loads the image into SRAM and starts at the ELF entry (teleprobe-style)"}})
        if rc and not failures:
            failures.append({"name": "cargo build", "reason": first_error(logf), "log": "logs/build.log"})
        return tests, failures, {"toolchain_channel": channel, "rustc": rustc, "enabled_features": feats}

    def resolve_lock(self, logf):
        """Resolve tests/stm32 dependencies once and record the lock file in the overlay (upstream has none)."""
        env, _, _ = self.toolchain(logf)
        tmp = BUILD / "embassy-lock"
        copy_tree(self.src, tmp)
        run(["cargo", "generate-lockfile"], cwd=tmp / "tests/stm32", env=env, logfile=logf)
        self.overlay.mkdir(parents=True, exist_ok=True)
        shutil.copy(tmp / "tests/stm32/Cargo.lock", self.overlay / "Cargo.lock")
        shutil.rmtree(tmp)
        log(f"wrote {self.overlay / 'Cargo.lock'}")


# ---------------------------------------------------------------------------------------------- cmsis6

CMSIS_TARGET = "CM33"          # Cortex-M33, TrustZone off (layer Target/CM33)
CMSIS_BUILD_TYPES = ["none", "balanced", "size", "speed"]


class Cmsis6:
    recipe = 2

    def __init__(self, s):
        self.s = s
        self.src = source_dir("cmsis6", {"repo": s["repo"], "commit": s["commit"]})
        self.overlay = OVERLAYS / "cmsis6"

    def config(self):
        return {"recipe": self.recipe, "solution": "CMSIS/CoreValidation/Project/Validation.csolution.yml",
                "target_type": CMSIS_TARGET, "build_types": CMSIS_BUILD_TYPES, "toolchain": "GCC",
                "cbuild": ["--update-rte", "--frozen-packs"], "overlay_sha256": hash_tree(self.overlay)}

    def fetch(self, logf):
        fetch_source(self.src, self.s["repo"], self.s["commit"], logf)

    def packs(self, lock, logf):
        """The CMSIS pack root of the pack lock file LOCK: one cache entry per lock file."""
        def fill(root):
            env = {"CMSIS_PACK_ROOT": str(root)}
            run(["cpackget", "init", "https://www.keil.com/pack/index.pidx"], env=env, logfile=logf)
            for m in re.finditer(r"^\s*- resolved-pack: (\S+)@(\S+)", lock.read_text(), re.M):
                run(["cpackget", "add", f"{m.group(1)}@{m.group(2)}", "--agree-embedded-license"], env=env, logfile=logf)

        return aside(CACHE / "cmsis-pack-roots" / sha256_file(lock)[:16], fill)

    def build(self, work, dest, jobs, logf):
        tree = work / "cmsis6"
        copy_tree(self.src, tree)   # cbuild writes RTE files and build/ into the tree
        proj = tree / "CMSIS/CoreValidation/Project"
        lock = self.overlay / "Validation.cbuild-pack.yml"
        shutil.copy(lock, proj / lock.name)
        gcc = shutil.which("arm-none-eabi-gcc")
        ver = out([gcc, "-dumpversion"])
        env = {f"GCC_TOOLCHAIN_{ver.replace('.', '_')}": str(pathlib.Path(gcc).parent),
               "CMSIS_PACK_ROOT": str(self.packs(lock, logf))}
        tests, failures = [], []
        (dest / "cmsis6").mkdir()
        for bt in CMSIS_BUILD_TYPES:
            name = f"CoreValidation-{CMSIS_TARGET}-GCC-{bt}"
            blog = dest / "logs" / f"{name}.log"
            rc = run(["cbuild", "Validation.csolution.yml", "--context", f"Validation.{bt}+{CMSIS_TARGET}",
                      "--toolchain", "GCC", "--update-rte", "--frozen-packs", "-j", jobs],
                     cwd=proj, env=env, logfile=blog, check=False)
            elf = proj / f"build/{CMSIS_TARGET}/GCC/{bt}/Validation/outdir/Validation.elf"
            if rc or not elf.exists():
                failures.append({"name": name, "reason": first_error(blog), "log": f"logs/{name}.log"})
                continue
            shutil.copy(elf, dest / "cmsis6" / f"{name}.elf")
            tests.append({"name": name, "elf": f"cmsis6/{name}.elf",
                          "build_config": {"context": f"Validation.{bt}+{CMSIS_TARGET}", "device": "ARMCM33",
                                           "trustzone": "off", "toolchain": f"GCC {ver}", "optimize": bt},
                          "pass_fail": {"harness": "cmsis-corevalidation", "timeout_s": 60,
                                        "channel": "Arm semihosting via newlib rdimon (--specs=rdimon.specs): "
                                                   "SYS_OPEN ':tt', SYS_WRITE, SYS_ISTTY, SYS_HEAPINFO, ...",
                                        "pass": "XML report on stdout between '<?xml version=\"1.0\"?>' and "
                                                "'</report>'; <summary><tres>PASSED</tres> and <fail>0</fail>",
                                        "fail": "<tres>FAILED</tres> or any <res>FAILED</res>; or no report / timeout",
                                        "end": "exit(0) -> semihosting SYS_EXIT (ADP_Stopped_ApplicationExit)"}})
        return tests, failures, {"memory_map": "ARMCM33 generic device (FVP layout): ROM0 0x00000000 2 MB, "
                                               "RAM0 0x20000000 128 KB; not the STM32U585 map",
                                 "cortex_dfp": "ARM::Cortex_DFP@1.2.0 (upstream CI uses Cortex_DFP git main)"}


# ---------------------------------------------------------------------------------------------- cube

class Cube:
    recipe = 1
    submodules = ["Drivers/STM32U5xx_HAL_Driver", "Drivers/CMSIS/Device/ST/STM32U5xx",
                  "Drivers/BSP/B-U585I-IOT02A", "Drivers/BSP/Components/Common"]

    def __init__(self, s):
        self.s = s
        self.src = source_dir("stm32cubeu5", {"repo": s["repo"], "commit": s["commit"], "submodules": self.submodules})
        self.overlay = OVERLAYS / "cube"
        self.examples = tomllib.loads((self.overlay / "examples.toml").read_text())["example"]

    def config(self):
        return {"recipe": self.recipe, "board_dir": "Projects/B-U585I-IOT02A", "ide_config": "Debug",
                "examples": [e["path"] for e in self.examples], "compiler": "arm-none-eabi-gcc",
                "overlay_sha256": hash_tree(self.overlay)}

    def fetch(self, logf):
        fetch_source(self.src, self.s["repo"], self.s["commit"], logf, self.submodules)

    @staticmethod
    def ide_project(ide):
        """Sources, include dirs, defines, linker script and -O level from an STM32CubeIDE project."""
        import xml.etree.ElementTree as ET

        def loc(s):
            m = re.match(r"PARENT-(\d+)-PROJECT_LOC/(.*)", s)
            if m:
                return (ide.joinpath(*[".."] * int(m.group(1))) / m.group(2)).resolve()
            return (ide / s.replace("PROJECT_LOC/", "")).resolve()

        srcs = []
        for link in ET.parse(ide / ".project").getroot().iter("link"):
            p = loc(link.findtext("location") or link.findtext("locationURI") or "")
            if p.suffix in (".c", ".s"):
                srcs.append(p)
        # Files that live in the IDE folder itself (startup .s, syscalls.c, sysmem.c)
        srcs += sorted(p.resolve() for p in ide.rglob("*") if p.suffix in (".c", ".s") and p.is_file())
        cfg = next(c for c in ET.parse(ide / ".cproject").getroot().iter("cconfiguration")
                   if "debug" in c.get("id", "").lower())
        incs, defs, ld, opt = [], [], None, "-O0"
        for o in cfg.iter("option"):
            sc = o.get("superClass", "")
            vals = [v.get("value") for v in o.iter("listOptionValue")]
            if sc.endswith("c.compiler.option.includepaths"):
                # relative to the IDE's build directory STM32CubeIDE/Debug
                incs += [os.path.normpath(ide / "Debug" / v) for v in vals]
            elif sc.endswith("c.compiler.option.definedsymbols"):
                defs += vals
            elif sc.endswith("c.linker.option.script") and o.get("value"):
                ld = o.get("value").replace("${workspace_loc:/${ProjName}/", "").rstrip("}")
            elif sc.endswith("c.compiler.option.optimization.level") and o.get("value"):
                lvl = o.get("value").rsplit(".", 1)[-1]
                opt = {"o0": "-O0", "o1": "-O1", "o2": "-O2", "o3": "-O3", "os": "-Os", "og": "-Og",
                       "ofast": "-Ofast", "oz": "-Oz"}.get(lvl, "-O0")
        return list(dict.fromkeys(srcs)), list(dict.fromkeys(incs)), list(dict.fromkeys(defs)), ide / ld, opt

    def build(self, work, dest, jobs, logf):
        tests, failures = [], []
        (dest / "cube").mkdir()
        board = self.src / "Projects/B-U585I-IOT02A"
        for ex in self.examples:
            name = ex["path"].replace("/TrustZoneDisabled", "").split("/")[-1]
            blog = dest / "logs" / f"{name}.log"
            try:
                srcs, incs, defs, ld, opt = self.ide_project(board / ex["path"] / "STM32CubeIDE")
                missing = [str(p) for p in srcs + [ld] if not p.exists()]
                if missing:
                    raise RuntimeError(f"missing sources: {missing[:3]}")
                o = work / "cube" / name
                run(["make", "-f", self.overlay / "Makefile", f"-j{jobs}", f"OUT={o}", f"NAME={name}",
                     f"SRCS={' '.join(map(str, srcs))}", f"INCS={' '.join(incs)}", f"DEFS={' '.join(defs)}",
                     f"LDSCRIPT={ld}", f"OPT={opt}"], logfile=blog)
            except Exception as e:  # record and continue with the next example
                with open(blog, "a") as f:
                    f.write(f"\n{e}\n")
                failures.append({"name": name, "path": ex["path"], "reason": first_error(blog), "log": f"logs/{name}.log"})
                continue
            shutil.copy(o / f"{name}.elf", dest / "cube" / f"{name}.elf")
            tests.append({"name": name, "path": f"Projects/B-U585I-IOT02A/{ex['path']}", "elf": f"cube/{name}.elf",
                          "build_config": {"ide_config": "Debug", "opt": opt, "defines": defs,
                                           "linker_script": ld.name, "specs": "nano"},
                          "pass_fail": {"channel": "no console; observe pins/registers",
                                        "observable": ex["observable"], "pass": ex["pass_fail"]}})
        return tests, failures, {}


# ---------------------------------------------------------------------------------------------- source

class Source:
    """A suite of `kind = "source"`: a project only read. Its source at the pinned commit, with the `submodules` the suite
    lists, and nothing built; its manifest names the source directory."""
    recipe = 1

    def __init__(self, s):
        self.s = s
        self.submodules = s.get("submodules", [])
        self.src = source_dir(s["name"], {"repo": s["repo"], "commit": s["commit"], "submodules": self.submodules})

    def config(self):
        return {"recipe": self.recipe, "kind": "source", "submodules": self.submodules}

    def fetch(self, logf):
        fetch_source(self.src, self.s["repo"], self.s["commit"], logf, self.submodules)


# ---------------------------------------------------------------------------------------------- driver

RECIPES = {"zephyr": Zephyr, "embassy": Embassy, "cmsis6": Cmsis6, "stm32cubeu5": Cube}
KINDS = {"source": Source}


def recipe_of(s):
    """The recipe of suite S: its `kind`'s, else the build recipe of its name."""
    if "kind" in s:
        if s["kind"] not in KINDS:
            raise ValueError(f"{s['name']}: unknown kind {s['kind']!r} (known: {', '.join(KINDS)})")
        return KINDS[s["kind"]](s)
    if s["name"] not in RECIPES:
        raise ValueError(f"{s['name']}: no build recipe and no kind")
    return RECIPES[s["name"]](s)


def cache_key(s, recipe, env_image):
    blob = json.dumps({"suite": s["name"], "repo": s["repo"], "commit": s["commit"],
                       "config": recipe.config(), "env_image": env_image}, sort_keys=True)
    return hashlib.sha256(blob.encode()).hexdigest()


def tool_versions():
    v = {}
    for name, cmd in {"arm-none-eabi-gcc": ["arm-none-eabi-gcc", "-dumpversion"], "cbuild": ["cbuild", "--version"],
                      "zephyr_sdk": ["cat", f"{os.environ.get('ZEPHYR_SDK_INSTALL_DIR', '')}/sdk_version"]}.items():
        try:
            v[name] = out(cmd).splitlines()[0]
        except Exception:
            v[name] = None
    return v


def build_suite(s, recipe, key, env_image, jobs, keep):
    dest = OUT / key
    if (dest / "manifest.json").exists():
        log(f"{s['name']}: cached at {dest}")
        return dest
    unique = uuid.uuid4().hex[:8]  # builds of one key run at once: each has its own work and stage directories
    work = BUILD / f"{s['name']}-{key[:16]}-{unique}"
    stage = OUT / f".tmp-{key}-{unique}"
    (stage / "logs").mkdir(parents=True)
    work.mkdir(parents=True)
    logf = stage / "logs" / "build.log"
    try:
        log(f"{s['name']}: fetching {s['repo']} @ {s['commit']}")
        recipe.fetch(logf)
        manifest = {"suite": s["name"], "repo": s["repo"], "ref": s.get("ref"), "commit": s["commit"],
                    "cache_key": key, "env_image": env_image}
        if isinstance(recipe, Source):
            # relative to the cache root (/cache in the container, cache/ of the tool cache on the host)
            manifest.update(kind="source", submodules=recipe.submodules, source=str(recipe.src.relative_to(CACHE)))
            done = f"source in {recipe.src}"
        else:
            log(f"{s['name']}: building (log: {logf})")
            tests, failures, extra = recipe.build(work, stage, jobs, logf)
            for t in tests:
                elf = stage / t["elf"]
                info = elf_info(elf)
                t.update({"suite": s["name"], "commit": s["commit"], "sha256": sha256_file(elf), **info})
                if info.get("load_segments"):
                    t["loads_to"] = sorted({region(seg["paddr"]) for seg in info["load_segments"]})
            if problems := rejected(s, tests, failures):
                raise RuntimeError("; ".join(problems))
            manifest.update(build_config=recipe.config(), tools=tool_versions(), **extra, tests=tests,
                            build_failures=failures)
            done = f"{len(tests)} built, {len(failures)} failed"
        (stage / "manifest.json").write_text(json.dumps(manifest, indent=1) + "\n")
        try:
            stage.rename(dest)
        except OSError:
            if not (dest / "manifest.json").exists():
                raise
    except BaseException:
        log(f"{s['name']}: first error of the build log: {first_error(logf)}")  # the log is in the stage, which goes below
        raise
    finally:
        if not keep:
            shutil.rmtree(work, ignore_errors=True)
            shutil.rmtree(stage, ignore_errors=True)  # a failed build's, or another build of this key moved in first
    log(f"{s['name']}: {done} -> {dest}")
    return dest


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("suites", nargs="*")
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--keys", action="store_true")
    ap.add_argument("--keep-build", action="store_true")
    ap.add_argument("--lock", action="store_true", help="(re)resolve corpus/overlays/embassy/Cargo.lock")
    a = ap.parse_args()
    env_image = os.environ.get("SIM_ENV_IMAGE")
    if not env_image:
        sys.exit("SIM_ENV_IMAGE is not set; run via ./x corpus")
    suites = tomllib.loads((CORPUS / "suites.toml").read_text())["suite"]
    unknown = set(a.suites) - {s["name"] for s in suites}
    if unknown:
        sys.exit(f"unknown suite(s): {', '.join(sorted(unknown))}")
    failed = []
    for s in suites:
        if a.suites and s["name"] not in a.suites:
            continue
        try:
            recipe = recipe_of(s)
        except ValueError as e:
            sys.exit(f"corpus: {e}")
        if a.lock and isinstance(recipe, Embassy):
            recipe.fetch(BUILD / "embassy-lock.log")
            recipe.resolve_lock(BUILD / "embassy-lock.log")
        key = cache_key(s, recipe, env_image)
        if a.keys:
            print(f"{s['name']}\t{OUT / key}")
            continue
        try:
            build_suite(s, recipe, key, env_image, a.jobs, a.keep_build)
        except Exception as e:
            log(f"{s['name']}: FAILED: {e}")
            failed.append(s["name"])
    if failed:
        sys.exit(f"suites failed: {', '.join(failed)}")


if __name__ == "__main__":
    main()
