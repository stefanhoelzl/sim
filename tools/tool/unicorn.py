"""Unicorn's C library, static, which the bench Unicorn runner links (bench_unicorn.py): `<cache>/native/unicorn/` with
its pkg-config file, built with cmake from the pinned source of the crate unicorn-engine, which holds it."""
import pathlib, sys

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

NAME = "unicorn-engine"
# The configure flags: the targets the legacy oracle-unicorn enables, the all-in-one static archive the unicorn-engine
# crate's build script links, installed with the .pc (both default from PROJECT_IS_TOP_LEVEL, so they are explicit),
# no tests, and lib/ rather than GNUInstallDirs' lib64.
FLAGS = ["-DUNICORN_ARCH=arm;aarch64", "-DBUILD_SHARED_LIBS=OFF", "-DCMAKE_BUILD_TYPE=Release",
         "-DUNICORN_INSTALL=ON", "-DUNICORN_LEGACY_STATIC_ARCHIVE=ON", "-DUNICORN_BUILD_TESTS=OFF",
         "-DCMAKE_INSTALL_LIBDIR=lib"]
PC = "lib/pkgconfig/unicorn.pc"


def path(cache=None):
    """The installed tree in the cache root `cache` (fetch.CACHE), built first where its VERSION is missing or names
    another version. The new build replaces the old only once complete; cmake's output goes to a log file next to it."""
    version = fetch.pin(NAME)["version"]
    dest = install.root(cache) / "native" / "unicorn"
    if install.stamped(dest, version, PC):
        return dest
    with install.dir_lock(dest, "Unicorn"):
        if install.stamped(dest, version, PC):
            return dest
        archive = fetch.fetch(NAME, cache)
        log = install.build_log(dest)
        with install.scratch(dest, "new") as stage, install.scratch(dest, "build") as work, open(log, "w") as out:
            install.say(f"building Unicorn {version} into {dest}; cmake's output: {log}")
            src = install.unpack_tar(NAME, archive, work / "src")
            for step, args in (("configure", ["-S", src, "-B", work / "build", *FLAGS,
                                              f"-DCMAKE_INSTALL_PREFIX={stage}"]),
                               ("build", ["--build", work / "build", "--parallel", install.jobs()]),
                               ("install", ["--install", work / "build"])):
                install.run_step("Unicorn", f"cmake {step}", ["cmake", *args], out, log)
            pc = stage / PC
            if not pc.is_file():
                raise ToolError(f"Unicorn: cmake --install wrote no {PC}, see {log}")
            pc.write_text(pc.read_text().replace(str(stage), str(dest)))  # its libdir and includedir name the stage
            (stage / "VERSION").write_text(f"{version}\n")
            install.replace_dir(stage, dest)
    return dest


if __name__ == "__main__":
    install.main(path)
