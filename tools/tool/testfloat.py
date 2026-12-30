"""Berkeley TestFloat's generator `testfloat_gen`, the oracle of the soft float's unit tests
(crates/sim-arch-armv8m/src/softfloat/tests/testfloat.rs): `<cache>/native/testfloat-<version>/bin/testfloat_gen`,
compiled with the host's cc from the pinned archives of TestFloat and of SoftFloat, on SoftFloat's specialization with
the Arm VFP's NaNs. The sources are untrusted data: only the compiler reads them."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402

SOFTFLOAT, TESTFLOAT = "berkeley-softfloat", "berkeley-testfloat"
PROGRAM = "bin/testfloat_gen"
PLATFORM = "build/Linux-x86_64-GCC"  # the directory of each one's platform.h for this host
SPECIALIZATION = "source/ARM-VFPv2"
SOFTFLOAT_OPTIONS = ["-DSOFTFLOAT_FAST_INT64", "-DSOFTFLOAT_ROUND_ODD", "-DINLINE_LEVEL=5",
                     "-DSOFTFLOAT_FAST_DIV32TO16", "-DSOFTFLOAT_FAST_DIV64TO32"]
# The files left out: SoftFloat's formats that no test uses, and the arithmetic in 32-bit words (`...M.c`), which
# doesn't compile with SOFTFLOAT_FAST_INT64.
LEFT_OUT = ("extF80", "ExtF80", "f128", "F128", "M.c")
# The files of the generator, of a directory that holds TestFloat's other programs too.
GENERATOR = ["genCases_*.c", "genLoops.c", "writeCase_*.c", "writeHex.c", "random.c", "uint128.c", "fail.c",
             "functions_common.c", "functionInfos.c", "standardFunctionInfos.c", "testfloat_gen.c"]


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), built first where its VERSION is missing or names other
    versions."""
    versions = [fetch.pin(name)["version"] for name in (SOFTFLOAT, TESTFLOAT)]
    stamp = " ".join(versions)
    dest = install.root(cache) / "native" / f"testfloat-{versions[1]}"
    if not install.stamped(dest, stamp, PROGRAM):
        with install.dir_lock(dest, "TestFloat"):
            if not install.stamped(dest, stamp, PROGRAM):
                build([fetch.fetch(name, cache) for name in (SOFTFLOAT, TESTFLOAT)], dest, stamp)
    return dest / PROGRAM


def build(archives, dest, stamp):
    """`testfloat_gen` from the ARCHIVES of SoftFloat and TestFloat into DEST with the stamp STAMP; cc's output goes to
    a log file next to it."""
    log = install.build_log(dest)
    with install.scratch(dest, "new") as stage, install.scratch(dest, "build") as work, open(log, "w") as out:
        install.say(f"building TestFloat into {dest}; cc's output: {log}")
        soft, test = (install.unpack_zip("TestFloat", archive, work / name)
                      for archive, name in zip(archives, ("softfloat", "testfloat")))
        objects = work / "objects"
        objects.mkdir()
        sources = [f for d in ("source", SPECIALIZATION) for f in sorted((soft / d).glob("*.c"))
                   if not any(name in f.name for name in LEFT_OUT)]
        include = soft / "source/include"
        install.run_step("TestFloat", "cc SoftFloat", ["cc", "-c", "-O2", *SOFTFLOAT_OPTIONS, f"-I{soft / PLATFORM}",
                                                       f"-I{soft / SPECIALIZATION}", f"-I{include}", *sources],
                         out, log, cwd=objects)
        (stage / PROGRAM).parent.mkdir()
        generator = [f for pattern in GENERATOR for f in sorted((test / "source").glob(pattern))]
        install.run_step("TestFloat", "cc testfloat_gen", ["cc", "-O2", "-DFLOAT16", f"-I{test / PLATFORM}",
                                                           f"-I{include}", f"-I{test / 'source'}", *generator,
                                                           *sorted(objects.iterdir()), "-o", stage / PROGRAM],
                         out, log)
        (stage / "VERSION").write_text(f"{stamp}\n")
        install.replace_dir(stage, dest)


def env(cache=None):
    """The PATH entries the tests find `testfloat_gen` by."""
    return [str(path(cache).parent)]


if __name__ == "__main__":
    install.main(path)
