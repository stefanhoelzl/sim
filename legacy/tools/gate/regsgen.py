"""The register-file generator command, shared by `./x regs` (regenerates) and gate statement 6 (checks that
the generated files in the tree are what the generator writes). Standard library only."""
import pathlib

SVD = "/sources/keil-stm32u5xx-dfp-3.2.0-extract/CMSIS/SVD/STM32U585.svd"  # inside the container
REGS = "crates/sim-periph-stm32"
STUBS = f"{REGS}/regs/stubs.toml"
BOARD_STUBS = "crates/sim-board-stm32u585/src/stubs_generated.rs"


def generated_files(root):
    """Repo-relative paths of the generated files: src/regs/<ip>.rs for every <ip>.overrides.toml, the U585
    peripheral windows (src/u585.rs), and the Default Stubs of regs/stubs.toml (the models in src/u585_stubs.rs, the
    board's composite in BOARD_STUBS), in generation order."""
    blocks = sorted((pathlib.Path(root) / REGS / "regs").glob("*.overrides.toml"))
    return [*(f"{REGS}/src/regs/{b.name.removesuffix('.overrides.toml')}.rs" for b in blocks),
            f"{REGS}/src/u585.rs", f"{REGS}/src/u585_stubs.rs", BOARD_STUBS]


def regen_script(root):
    """The bash script that regenerates generated_files(root) (svd2regs for every overrides file, --map, --stubs
    with its list and two outputs, then rustfmt; the generator output is rustfmt-stable already). Run from the
    repo root."""
    outs = generated_files(root)
    script = ["set -e", "cargo build -q -p sim-svd --bin svd2regs"]
    for out in outs[:-3]:
        block = f"{REGS}/regs/{pathlib.Path(out).stem}.overrides.toml"
        script.append(f"target/debug/svd2regs {SVD} {block} {out}")
    script.append(f"target/debug/svd2regs --map {SVD} {outs[-3]}")
    script.append(f"target/debug/svd2regs --stubs {SVD} {STUBS} {outs[-2]} {outs[-1]}")
    script.append("rustfmt --edition 2024 " + " ".join(outs))
    return "\n".join(script), outs
