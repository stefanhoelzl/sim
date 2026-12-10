"""cargo-gamma, the mutation runs of `./x mutants`: `<cache>/native/cargo-gamma-<version>/bin/cargo-gamma`, linked
from `<cache>/bin`, built from its pinned crate's source by `cargo install --locked` with the toolchain of
rust-toolchain.toml. The crate's Cargo.lock pins every dependency by checksum; cargo fetches them from crates.io."""
import os, pathlib, sys, tomllib

TOOLS = str(pathlib.Path(__file__).resolve().parents[1])
if TOOLS not in sys.path:  # run as a script: tools/, for the package tool
    sys.path.insert(0, TOOLS)
from tool import fetch, install  # noqa: E402
from tool.install import ToolError  # noqa: E402

ROOT = pathlib.Path(__file__).resolve().parents[2]
NAME = "cargo-gamma"
PROGRAM = "bin/cargo-gamma"


def toolchain():
    """The Rust toolchain of rust-toolchain.toml, which builds cargo-gamma."""
    return tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]


def path(cache=None):
    """The program in the cache root `cache` (fetch.CACHE), built first where its VERSION is missing or names another
    version. The crate is unpacked and built in a scratch directory next to the tree, which the build replaces only
    once complete; cargo's output goes to a log file next to it."""
    version = fetch.pin(NAME)["version"]
    root = install.root(cache)
    dest = root / "native" / f"{NAME}-{version}"
    if not install.stamped(dest, version, PROGRAM):
        with install.dir_lock(dest, NAME):
            if not install.stamped(dest, version, PROGRAM):
                build(fetch.fetch(NAME, cache), dest, version)
    install.link_programs(root / "bin", [dest / PROGRAM])
    return dest / PROGRAM


def build(archive, dest, version):
    """cargo-gamma from the crate `archive` into `dest`: the unpacked source, with the program below it."""
    log = install.build_log(dest)
    with install.scratch(dest, "build") as work, open(log, "w") as out:
        install.say(f"building cargo-gamma {version} into {dest}; cargo's output: {log}")
        top = install.unpack_tar(NAME, archive, work / "unpacked")
        env = {**os.environ, "RUSTUP_TOOLCHAIN": toolchain(), "CARGO_TARGET_DIR": str(work / "target")}
        install.run_step(NAME, "cargo install", ["cargo", "install", "--path", top, "--locked", "--root", top,
                                                 "--jobs", install.jobs()], out, log, cwd=work, env=env)
        if not (top / PROGRAM).is_file():
            raise ToolError(f"{NAME}: cargo install wrote no {PROGRAM}, see {log}")
        (top / "VERSION").write_text(f"{version}\n")
        install.replace_dir(top, dest)


def env(cache=None):
    """The PATH entries cargo finds `cargo gamma` by."""
    return [str(path(cache).parent)]


if __name__ == "__main__":
    install.main(path)
