"""Tests of tools/docs/gen.py: the generators, gate statement 6 (--check) and ./x docs-gen
(spec-A-docs-tooling.md and spec-A-docs-hardware-page.md, commit 922dd838: D80 to D90, D92a and HWP-1 to HWP-12). Every test
runs on a temporary repository or tree built from the fixtures in testdata/ (testdata/SOURCES.txt); none reads or
writes the live repository."""
import io, json, os, pathlib, re, shutil, stat, subprocess, sys, tempfile, unittest
from unittest import mock
from contextlib import redirect_stderr, redirect_stdout

HERE = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import gen  # noqa: E402
import docs  # noqa: E402 (tools/gate/docs.py, on the path through gen)

DATA = HERE / "testdata"
REAL = DATA / "real"
HELP = DATA / "help"
RESULT = "20261025T181206Z-a66889952490.json"
BINARIES = ["sim", "u585-full", "u585-cpu-only", "armcm33"]
PACKAGES = {"sim": "sim-cli", "u585-full": "sim-board-stm32u585", "u585-cpu-only": "sim-board-stm32u585",
            "armcm33": "sim-board-armcm33", "u585-hardware": "sim-board-stm32u585"}
GROUPS = '[docs]\ncli-binaries = ["sim", "u585-full", "u585-cpu-only", "armcm33"]\n'


def real_tree(dest):
    """The REAL fixture as a tree at DEST: `*.txt` copies of Cargo.toml and Markdown files get their names back."""
    for src in REAL.rglob("*"):
        if src.is_file():
            rel = src.relative_to(REAL).as_posix()
            if rel.endswith((".md.txt", "Cargo.toml.txt")):
                rel = rel.removesuffix(".txt")
            (dest / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(src, dest / rel)
    return dest


def write(path, text, mode=None):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    if mode:
        path.chmod(path.stat().st_mode | mode)
    return path


FAKE_CARGO = """#!/usr/bin/env python3
import json, os, pathlib, sys
here = pathlib.Path(__file__).parent
with open(here / "calls.log", "a") as f:
    f.write(" ".join(sys.argv[1:]) + "\\n")
if sys.argv[1] == "metadata":
    print((here / "metadata.json").read_text())
    sys.exit(0)
fail = here / "build-fails.txt"
if sys.argv[1] == "build" and fail.exists():
    sys.stderr.write(fail.read_text())
    sys.exit(101)
sys.exit(0)
"""


class Sandbox:
    """A temporary git repository with a fake cargo (it logs its calls and serves the metadata of PACKAGES) and fake
    binaries in the target directory, each printing a text file or exiting with a status."""

    def __init__(self, test):
        self.dir = pathlib.Path(tempfile.mkdtemp())
        test.addCleanup(shutil.rmtree, self.dir, True)
        self.root = self.dir / "repo"
        self.root.mkdir()
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        self.tools = self.dir / "tools"
        self.cargo = write(self.tools / "cargo", FAKE_CARGO, stat.S_IXUSR)
        targets = {}
        for name, package in PACKAGES.items():
            targets.setdefault(package, []).append({"name": name, "kind": ["bin"]})
        write(self.tools / "metadata.json", json.dumps({"packages": [
            {"name": p, "targets": t} for p, t in targets.items()] + [{"name": "sim-types", "targets": [
                {"name": "sim_types", "kind": ["lib"]}]}]}))
        self.target = self.dir / "target"
        self.environ = {**os.environ, "CARGO_TARGET_DIR": str(self.target)}

    def binary(self, name, stdout="", status=0):
        out = write(self.dir / "out" / f"{name}.txt", stdout)
        write(self.target / "debug" / name, f"#!/bin/sh\ncat '{out}'\nexit {status}\n", stat.S_IXUSR)

    def repo(self):
        return gen.Repo(self.root, str(self.cargo), self.environ)

    def calls(self):
        log = self.tools / "calls.log"
        return log.read_text().splitlines() if log.exists() else []

    def fail_build(self, stderr):
        write(self.tools / "build-fails.txt", stderr)

    def main(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = gen.main(list(argv), self.root, str(self.cargo), self.environ)
        return code, out.getvalue(), err.getvalue()


def layers_tree(root, allowed, descriptions=None):
    """A tree with tools/layers/layers.toml of ALLOWED and one Cargo.toml per crate (DESCRIPTIONS, default 'd <c>')."""
    lines = ["[allowed]"] + [f'"{c}" = [{", ".join(json.dumps(d) for d in deps)}]' for c, deps in allowed.items()]
    write(root / gen.LAYERS, "\n".join(lines) + "\n")
    for c in allowed:
        desc = (descriptions or {}).get(c, f"d {c}")
        line = "" if desc is None else f'description = "{desc}"\n'
        write(root / "crates" / c / "Cargo.toml", f'[package]\nname = "{c}"\n{line}')


CRATES_MD = """# Crates

Crates: every crate of the workspace

<!-- BEGIN GENERATED (tools/docs/gen.py layers) -->
{body}<!-- END GENERATED -->

## How it works
"""


class GeneratedPages(unittest.TestCase):
    def sandbox_with_section(self):
        box = Sandbox(self)
        layers_tree(box.root, {"a": ["b"], "b": []})
        body = gen.gen_layers(box.repo(), [])
        write(box.root / "specs/architecture/crates.md", CRATES_MD.format(body=body))
        for p in gen.PAGES:  # the pages are current too: their generators are tested on their own
            write(box.root / p, "")
        return box, body

    def current_pages(self, box):
        box.binary("u585-hardware", "assembly CpuOnly u585-cpu-only\n")
        write(box.root / gen.GROUPS, '[docs]\ncli-binaries = ["sim"]\n')
        box.binary("sim", "Usage: sim\n")
        write(box.root / gen.INVENTORY, '[[peripheral]]\nname = "RCC"\nbase = 0x46020C00\n')
        for path, name in gen.PAGES.items():
            write(box.root / path, gen.GENERATORS[name](box.repo(), []))

    def test_D80_current_page_passes(self):
        box, _ = self.sandbox_with_section()
        self.current_pages(box)
        self.assertEqual(gen.check(box.repo()), [])
        code, out, err = box.main("--check")
        self.assertEqual((code, out, err), (0, "", ""))

    def test_D81_hand_edit(self):
        box, body = self.sandbox_with_section()
        self.current_pages(box)
        path = box.root / "specs/architecture/crates.md"
        path.write_text(path.read_text().replace("| d a |", "| d A |"))
        self.assertEqual(gen.check(box.repo()), [
            "specs/architecture/crates.md: generated layers differs from tools/docs/gen.py layers; run ./x docs-gen"])
        code, out, _ = box.main("--check")
        self.assertEqual((code, out.count("\n")), (1, 1))

    def test_D82_broken_markers(self):
        box, _ = self.sandbox_with_section()
        self.current_pages(box)
        write(box.root / "docs/a.md", "# A\n\n<!-- BEGIN GENERATED (tools/docs/gen.py layers) -->\ntext\n")
        self.assertEqual(gen.check(box.repo()), ["docs/a.md:3: BEGIN GENERATED without END"])
        write(box.root / "docs/a.md", "# A\n<!-- BEGIN GENERATED (tools/docs/gen.py tables) -->\n<!-- END GENERATED -->\n")
        self.assertEqual(gen.check(box.repo()), ["docs/a.md:2: unknown generator tables"])
        code, _, err = box.main()
        self.assertEqual((code, err), (1, "docs-gen: docs/a.md:2: unknown generator tables\n"))

    def test_D83_foreign_markers_left_alone(self):
        box, _ = self.sandbox_with_section()
        self.current_pages(box)
        rel = "crates/sim-board-stm32u585/spec/ref/inventory.md"
        text = (REAL / f"{rel}.txt").read_text()
        self.assertIn("<!-- BEGIN GENERATED (tools/inventory/analyze.py) -->", text)
        write(box.root / rel, text)
        self.assertEqual(gen.check(box.repo()), [])
        self.assertEqual(box.main()[0], 0)
        self.assertEqual((box.root / rel).read_text(), text)

    def test_D84_docs_gen_writes_all_or_nothing(self):
        box, _ = self.sandbox_with_section()
        crates = box.root / "specs/architecture/crates.md"
        stale = crates.read_text().replace("| d a |", "| old |")
        crates.write_text(stale)
        write(box.root / gen.GROUPS, GROUPS)
        box.fail_build("   Compiling sim-cli\nerror[E0425]: cannot find value `x`\nerror: aborting\n")
        before = {p: (box.root / p).read_text() for p in gen.PAGES}
        code, out, err = box.main()
        self.assertEqual((code, out), (1, ""))
        self.assertEqual(err, "docs-gen: docs/reference/cli.md:1: cli: build failed: "
                              "error[E0425]: cannot find value `x`\n")
        self.assertEqual(crates.read_text(), stale)
        self.assertEqual({p: (box.root / p).read_text() for p in gen.PAGES}, before)
        self.assertEqual([p.name for p in crates.parent.iterdir()], ["crates.md"])  # no temporary file left
        (box.tools / "build-fails.txt").unlink()
        self.current_pages(box)
        code, out, _ = box.main()
        self.assertEqual((code, out), (0, "wrote specs/architecture/crates.md\n"))
        self.assertEqual(gen.check(box.repo()), [])

    def test_D85_layering(self):
        root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root, True)
        self.assertEqual(gen.layer_numbers({"a": ["b"], "b": ["c"], "c": [], "d": []}),
                         {"a": 2, "b": 1, "c": 0, "d": 0})
        many = {f"crate-{i:02}-with-a-long-name": [] for i in range(12)} | {"top": ["crate-00-with-a-long-name"]}
        layers_tree(root, many)
        text = gen.gen_layers(gen.Repo(root), [])
        block = text.split("```text\n", 1)[1].split("```", 1)[0].splitlines()
        self.assertEqual(block[0], "layer 1 │ top")
        self.assertTrue(block[1].startswith("layer 0 │ crate-00-with-a-long-name  crate-01"))
        self.assertTrue(all(len(line) <= 100 for line in block), block)
        self.assertGreater(len(block), 3)  # layer 0 wraps
        self.assertTrue(all(line.startswith("        │ ") for line in block[2:]))
        names = " ".join(block).replace("│", " ").split()
        self.assertEqual([n for n in names if n.startswith("crate")], sorted(n for n in many if n != "top"))
        self.assertIn("| `top` | 1 | `crate-00-with-a-long-name` | d top |", text)

    def test_D86_layers_errors(self):
        root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root, True)
        repo = gen.Repo(root)
        cases = [({"a": []}, {"a": None}, None, "layers: a has no description in its Cargo.toml"),
                 ({"a": ["b"], "b": ["a"]}, None, None, "layers: cycle a -> b -> a"),
                 ({"a": []}, None, "x", "layers: x has a Cargo.toml but no entry in tools/layers/layers.toml"),
                 ({"a": [], "y": []}, None, None, "layers: y in tools/layers/layers.toml has no Cargo.toml")]
        for allowed, descriptions, extra, message in cases:
            shutil.rmtree(root)
            root.mkdir()
            layers_tree(root, allowed, descriptions)
            if extra:
                write(root / "crates" / extra / "Cargo.toml", f'[package]\nname = "{extra}"\ndescription = "x"\n')
            if message.startswith("layers: y"):
                shutil.rmtree(root / "crates/y")
            with self.assertRaises(gen.GenError) as e:
                gen.gen_layers(repo, [])
            self.assertEqual(str(e.exception), message)

    def test_D87_todays_crates(self):
        root = real_tree(pathlib.Path(tempfile.mkdtemp()))
        self.addCleanup(shutil.rmtree, root, True)
        text = gen.gen_layers(gen.Repo(root), [])
        self.assertEqual(text, gen.gen_layers(gen.Repo(root), []))
        rows = [l for l in text.splitlines() if l.startswith("| `")]
        self.assertEqual(len(rows), 28)
        block = text.split("```text\n", 1)[1].split("```", 1)[0].splitlines()
        layer, n = {}, None
        for line in block:
            head, crates = line.split(" │ ")
            if head.strip():  # a continuation line keeps the layer of the line before
                n = int(head.split()[1])
            layer.setdefault(n, []).extend(crates.split())
        self.assertEqual(layer[0], ["sim-host", "sim-l1-format", "sim-machine-macro", "sim-regs-macro", "sim-svd",
                                    "sim-types"])
        self.assertEqual(layer[max(layer)], ["oracle-unicorn"])
        self.assertTrue(all(len(line) <= 100 for line in block))
        self.assertEqual(sum(map(len, layer.values())), 28)

    def test_D88_bench_table(self):
        root = real_tree(pathlib.Path(tempfile.mkdtemp()))
        self.addCleanup(shutil.rmtree, root, True)
        text = gen.gen_bench(gen.Repo(root), [RESULT])
        summary = (root / gen.RESULTS / RESULT.replace(".json", ".txt")).read_text().split("\n\n")[0].splitlines()
        sims = summary[1].split()[1:]
        expected = {}
        for line in summary[3:]:
            scenario, rest = line.split(maxsplit=1)
            cells = [rest[i * bench_width(): (i + 1) * bench_width()].split() for i in range(len(sims))]
            expected[scenario] = [" ".join(w for w in c if not re.fullmatch(r"[\d.]+%!?", w)) for c in cells]
        rows = {r.split(" | ")[0].lstrip("| "): r.strip("| ").split(" | ")[1:] for r in text.splitlines()
                if r.startswith("| S") and not r.startswith("| Scenario")}
        self.assertEqual(rows, expected)
        self.assertEqual(rows["S1-coremark"][sims.index("ours")], "0.78x 1.51 Gc rt 14.6")
        self.assertEqual(rows["S3-timdma"][sims.index("qemu")], "N/A")
        self.assertIn(f"Result `{RESULT}` of commit `a66889952490`", text)
        self.assertIn("| Scenario | qemu | qemu-icount | renode | unicorn | ours |", text)

    def test_D88_bench_errors(self):
        root = real_tree(pathlib.Path(tempfile.mkdtemp()))
        self.addCleanup(shutil.rmtree, root, True)
        with self.assertRaises(gen.GenError) as e:
            gen.gen_bench(gen.Repo(root), ["nope.json"])
        self.assertEqual(str(e.exception), "bench: nope.json: no such result")
        result = json.loads((root / gen.RESULTS / RESULT).read_text())
        for cells in result["cells"].values():
            for c in cells.values():
                c.pop("primary", None)
        write(root / gen.RESULTS / "empty.json", json.dumps(result))
        with self.assertRaises(gen.GenError) as e:
            gen.gen_bench(gen.Repo(root), ["empty.json"])
        self.assertEqual(str(e.exception), "bench: empty.json: no primary metric")

    def test_D89_cli_page(self):
        box = Sandbox(self)
        write(box.root / gen.GROUPS, '[docs]\ncli-binaries = ["u585-full", "sim"]\n')
        box.binary("sim", "Usage: sim X\n")
        box.binary("u585-full", "Usage: u585-full Y\n\nOptions:\n  --a  A.\n")
        page = gen.gen_cli(box.repo(), [])
        self.assertEqual(page, "<!-- GENERATED by tools/docs/gen.py cli; do not edit -->\n"
                               "# Command-line reference\n\n"
                               "The binaries of the simulator and their options, as each prints them with `--help`.\n\n"
                               "## `u585-full`\n\n```text\nUsage: u585-full Y\n\nOptions:\n  --a  A.\n```\n\n"
                               "## `sim`\n\n```text\nUsage: sim X\n```\n")

    def test_D89a_signed_off_help_text(self):
        # The binaries' byte equality with the signed-off blocks is the Rust tests' (sim-cli, sim-board and the board
        # crates); here the page holds each block unchanged, in cli-binaries order.
        box = Sandbox(self)
        write(box.root / gen.GROUPS, GROUPS)
        blocks = {name: (HELP / f"{name}.txt").read_text() for name in BINARIES}
        for name, text in blocks.items():
            box.binary(name, text)
        page = gen.gen_cli(box.repo(), [])
        found = re.findall(r"^## `(\S+)`\n\n```text\n(.*?)```\n", page, re.S | re.M)
        self.assertEqual(found, [(n, blocks[n]) for n in BINARIES])
        self.assertTrue(blocks["sim"].startswith("Usage: sim profile show <file> [--view <view>]\n"))

    def test_D90_cli_errors(self):
        box = Sandbox(self)
        write(box.root / gen.GROUPS, GROUPS)
        for name in BINARIES:
            box.binary(name, "help\n")
        box.binary("u585-cpu-only", "unknown option --help\n", status=2)
        with self.assertRaises(gen.GenError) as e:
            gen.gen_cli(box.repo(), [])
        self.assertEqual(str(e.exception), "cli: u585-cpu-only --help exited 2")
        box.fail_build("warning: x\nerror: could not compile `sim-cli`\n")
        with self.assertRaises(gen.GenError) as e:
            gen.gen_cli(box.repo(), [])
        self.assertEqual(str(e.exception), "cli: build failed: error: could not compile `sim-cli`")

    def test_D90a_cli_build_command(self):
        box = Sandbox(self)
        write(box.root / gen.GROUPS, GROUPS)
        for name in BINARIES:
            box.binary(name, "help\n")
        gen.gen_cli(box.repo(), [])
        gen.gen_cli(box.repo(), [])
        builds = [c for c in box.calls() if c.startswith("build")]
        self.assertEqual(builds, ["build -q --bins -p sim-cli -p sim-board-stm32u585 -p sim-board-armcm33"] * 2)

    def hardware_box(self, spec, listing=None):
        box = Sandbox(self)
        write(box.root / gen.INVENTORY, '[[peripheral]]\nname = "USART3"\nbase = 0x40004800\n\n'
                                        '[[peripheral]]\nname = "TIM2"\nbase = 0x40000000\n\n'
                                        '[[peripheral]]\nname = "EXTI"\nbase = 0x46022000\n')
        write(box.root / gen.SPECS / "usart/spec.md", spec)
        if listing is not None:
            box.binary("u585-hardware", listing)
        return box

    USART_SPEC = ("# USART\n\n## Ports\ntext\n\n## USART-001-windows Windows\nStatus: in (v1)\nThe USART ...\n\n"
                  "## USART-002-irq Irq\nStatus: in (v1); Notes: machine\n\n"
                  "## USART-003-dma Dma\nStatus: in (v1.1)  Conflicts: none  Test: `x`\n\n"
                  "### USART-004-sync Sync\nStatus: stub (v1)\n")
    HEADER = ["| Part | Peripheral | Model | Windows | Requirements |", "|---|---|---|---|---|"]

    def sections(self, page):
        """{program: (the lines of its section, its rows below the header)} of a hardware PAGE."""
        out = {}
        for section in page.split("\n## ")[1:]:
            lines = section.splitlines()
            out[lines[0].strip("`")] = (lines, [l for l in lines if l.startswith("| ") and l not in self.HEADER])
        return out

    def test_HWP_6_page(self):
        box = self.hardware_box(self.USART_SPEC, "assembly Full u585-full\n"
                                "part usart3 usart Usart\nwindow 0x40004800 0x400\nwindow 0x50004800 0x400\n"
                                "part exti - Stub\nwindow 0x46022000 0x400\npart vdd - Supply\n"
                                "part buses.apb1_bridge - ApbBridge\n"
                                "assembly CpuOnly u585-cpu-only\npart cpu - CortexM\n")
        page = gen.gen_hardware(box.repo(), [])
        intro = page.split("\n## ")[0]
        self.assertTrue(intro.startswith("<!-- GENERATED by tools/docs/gen.py hardware; do not edit -->\n"
                                         "# Supported hardware\n\nEvery part of the machine that each board binary "
                                         "builds: its name, its model\n"), intro)
        self.assertTrue(intro.endswith("no behavior. Memories (flash, SRAM) aren't parts and don't "
                                       "appear.\n"), intro)
        sections = self.sections(page)
        self.assertEqual(list(sections), ["u585-full", "u585-cpu-only"])
        for program, assembly in [("u585-full", "Full"), ("u585-cpu-only", "CpuOnly")]:
            self.assertEqual(sections[program][0][1:6], ["", f"The `{assembly}` assembly.", "", *self.HEADER])
        self.assertEqual(sections["u585-full"][1], [
            "| `usart3` | USART3 | [`Usart`](../../crates/sim-periph-stm32/spec/usart/spec.md) | "
            "`0x40004800+0x400`, `0x50004800+0x400` | 2 modeled, 1 in v1.1, 1 registers only |",
            "| `exti` | EXTI | `Stub` | `0x46022000+0x400` |  |",
            "| `vdd` |  | `Supply` | none |  |",
            "| `buses.apb1_bridge` |  | `ApbBridge` | none |  |"])
        self.assertEqual(sections["u585-cpu-only"][1], ["| `cpu` |  | `CortexM` | none |  |"])
        self.assertNotIn("TIM2", page)
        builds = [c for c in box.calls() if c.startswith("build")]
        self.assertEqual(builds, ["build -q -p sim-board-stm32u585 --bin u585-hardware"])

    def test_HWP_6_requirements_cell_drops_zero_counts(self):
        cell = gen.requirements_cell
        self.assertEqual(cell({"in (v1)": 0, "in (v1.1)": 0, "stub": 0}), "0 modeled")
        self.assertEqual(cell({"in (v1)": 45, "in (v1.1)": 0, "stub": 25}), "45 modeled, 25 registers only")
        self.assertEqual(cell({"in (v1)": 3, "in (v1.1)": 2, "stub": 0}), "3 modeled, 2 in v1.1")

    def test_HWP_6_a_retired_requirement_counts_nowhere(self):
        spec = self.USART_SPEC + "\n## USART-005-old Old\nStatus: retired\nSuccessor: USART-004-sync.\n"
        counts = gen.requirement_counts(self.hardware_box(spec).repo(), "usart")
        self.assertEqual(counts, {"in (v1)": 2, "in (v1.1)": 1, "stub": 1})

    def test_HWP_7_generic_model(self):
        box = self.hardware_box(self.USART_SPEC, "assembly Full u585-full\npart x - Foo<A, B>\n"
                                "part y - A|B\n")
        rows = self.sections(gen.gen_hardware(box.repo(), []))["u585-full"][1]
        self.assertEqual(rows, ["| `x` |  | `Foo<A, B>` | none |  |", "| `y` |  | `A\\|B` | none |  |"])

    def test_HWP_9_spec_errors(self):
        box = self.hardware_box(self.USART_SPEC, "assembly Full u585-full\npart usart3 nope Usart\n")
        with self.assertRaises(gen.GenError) as e:
            gen.gen_hardware(box.repo(), [])
        self.assertEqual(str(e.exception), "hardware: usart3: spec directory nope does not exist")
        listing = "assembly Full u585-full\npart usart3 usart Usart\nwindow 0x40004800 0x400\n"
        box = self.hardware_box(self.USART_SPEC.replace("Status: in (v1.1)  ", ""), listing)
        with self.assertRaises(gen.GenError) as e:
            gen.gen_hardware(box.repo(), [])
        self.assertEqual(str(e.exception), "hardware: usart/spec.md: requirement USART-003-dma has no Status: line")
        box = self.hardware_box(self.USART_SPEC.replace("in (v1.1)", "deferred (v2)"), listing)
        with self.assertRaises(gen.GenError) as e:
            gen.gen_hardware(box.repo(), [])
        self.assertEqual(str(e.exception), "hardware: usart/spec.md: requirement USART-003-dma: unknown status "
                                           "'Status: deferred (v2)  Conflicts: none  Test: `x`'")

    def test_HWP_11_boundaries(self):
        box = self.hardware_box(self.USART_SPEC, "assembly Full u585-full\n"
                                "part otg - Stub\nwindow 0x42040000 0x80000\n"
                                "part z - Z\nwindow 0x00000000 0x10\n"
                                "part t - T\nwindow 0x60000000 0x4\nwindow 0x40004800 0x400\nwindow 0x10 0x4\n")
        self.assertEqual(self.sections(gen.gen_hardware(box.repo(), []))["u585-full"][1], [
            "| `otg` |  | `Stub` | `0x42040000+0x80000` |  |",
            "| `z` |  | `Z` | `0x00000000+0x10` |  |",
            "| `t` | USART3 | `T` | `0x00000010+0x4`, `0x40004800+0x400`, `0x60000000+0x4` |  |"])
        box.binary("u585-hardware", "assembly Full u585-full\nassembly CpuOnly u585-cpu-only\n")
        sections = self.sections(gen.gen_hardware(box.repo(), []))
        self.assertEqual(list(sections), ["u585-full", "u585-cpu-only"])
        for lines, rows in sections.values():
            self.assertEqual(lines[4:], self.HEADER)
            self.assertEqual(rows, [])

    def test_HWP_12_today(self):
        box = Sandbox(self)
        real_tree(box.root)
        listing = (DATA / "listing.txt").read_text()
        box.binary("u585-hardware", listing)
        page = gen.gen_hardware(box.repo(), [])
        blocks = listing.split("assembly ")[1:]
        self.assertEqual([b.split("\n", 1)[0] for b in blocks], ["Full u585-full", "CpuOnly u585-cpu-only"])
        names = [l.split()[1] for l in blocks[0].splitlines() if l.startswith("part ")]
        sections = self.sections(page)
        full = sections["u585-full"][1]
        self.assertEqual([r.split(" | ")[0] for r in full], [f"| `{n}`" for n in names])
        usart3 = next(r for r in full if r.startswith("| `usart3` |"))
        windows = re.search(r"^part usart3 .*\n((?:window .*\n)*)", blocks[0], re.M).group(1).split()
        self.assertEqual(windows[::3], ["window"] * 2)
        spans = [f"`{b}+{s}`" for b, s in zip(windows[1::3], windows[2::3])]
        self.assertEqual([s[:11] for s in spans], ["`0x40004800", "`0x50004800"])
        self.assertEqual(usart3, "| `usart3` | USART3 | [`Usart`](../../crates/sim-periph-stm32/spec/usart/spec.md) | "
                                 f"{', '.join(spans)} | 119 modeled, 24 registers only |")
        bridges = [r for r in full if r.startswith("| `buses.apb")]
        self.assertEqual([r.split(" | ")[2] for r in bridges], ["`ApbBridge`"] * 3)
        self.assertTrue(next(r for r in full if r.startswith("| `dbgmcu` |")).startswith(
            "| `dbgmcu` | DBGMCU | `Stub` | `0xE0044000+"))
        for r in full:
            peripheral, windows = r.split(" | ")[1], r.split(" | ")[3]
            self.assertEqual(peripheral == "", windows == "none", r)
        cpu_only = "\n".join(sections["u585-cpu-only"][0])
        self.assertNotIn("](", cpu_only)
        self.assertNotIn("Stub", cpu_only)
        # the page passes the diagram (D16) and link (D24) checks of gate statement 9
        path = "docs/reference/supported-hardware.md"
        write(box.root / path, page)
        doc = docs.parse(page)
        tree = docs.Tree(docs.worktree_paths(str(box.root)), {path: page})
        self.assertEqual(docs.diagram_findings(path, doc), [])
        self.assertEqual(docs.link_findings(path, doc, tree), [])
        self.assertGreater(len(docs.links(doc)), 0)



def bench_width():
    """The cell width of the bench summary's tables."""
    return gen.bench.CELL_W


class Scan(unittest.TestCase):
    def test_sections_are_found_in_the_docs_files_only(self):
        box = Sandbox(self)
        marker = "<!-- BEGIN GENERATED (tools/docs/gen.py layers) -->\n<!-- END GENERATED -->\n"
        for p in ["docs/a.md", "specs/architecture/b.md", "tools/docs/testdata/c.md", "ops/x/d.md", "specs/other/e.md"]:
            write(box.root / p, marker)
        self.assertEqual([p for p in box.repo().files() if "GENERATED" in (box.root / p).read_text()],
                         ["docs/a.md", "specs/architecture/b.md"])

    def test_a_section_marker_file_is_in_the_scope_of_both_stages(self):
        # one docs-file scope: what docs-generated scans for markers is what gate statement 9 checks
        box = Sandbox(self)
        marker = "<!-- BEGIN GENERATED (tools/docs/gen.py layers) -->\n<!-- END GENERATED -->\n"
        paths = ["docs/a.md", "specs/process/b.md", "crates/x/src/m.md", "AGENTS.md", "tools/docs/c.md",
                 "FAILED_APPROACHES.md", "specs/other/e.md"]
        for p in paths:
            write(box.root / p, marker)
        found = box.repo().files()
        self.assertEqual(found, sorted(p for p in paths if docs.is_docs_file(p)))
        self.assertEqual(found, ["AGENTS.md", "crates/x/src/m.md", "docs/a.md", "specs/process/b.md"])
        # the scope is docs.py's own, not a copy: a change to it changes what docs-generated scans
        with mock.patch.object(docs, "is_docs_file", lambda p: p == "tools/docs/c.md"):
            self.assertEqual(box.repo().files(), ["tools/docs/c.md"])
        self.assertFalse(any(hasattr(gen, n) for n in ("DOCS_FILES", "matches_any", "glob_re")))


class OneLineErrors(unittest.TestCase):
    """Unreadable inputs end in one GenError line (tooling guidelines), never a traceback."""

    def tree(self):
        root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root, True)
        return root

    def error(self, generator, repo, args=()):
        with self.assertRaises(gen.GenError) as e:
            generator(repo, list(args))
        self.assertNotIn("\n", str(e.exception))
        return str(e.exception)

    def test_D86_unreadable_cargo_toml(self):
        root = self.tree()
        layers_tree(root, {"a": []})
        write(root / "crates/a/Cargo.toml", "[package\nname = 1\n")
        self.assertTrue(self.error(gen.gen_layers, gen.Repo(root)).startswith("layers: crates/a/Cargo.toml: "))

    def test_D86_unreadable_layers_toml(self):
        root = self.tree()
        layers_tree(root, {"a": []})
        write(root / gen.LAYERS, "[allowed\n")
        self.assertTrue(self.error(gen.gen_layers, gen.Repo(root)).startswith("layers: tools/layers/layers.toml: "))

    def test_D90_unreadable_groups_toml(self):
        box = Sandbox(self)
        write(box.root / gen.GROUPS, "[docs]\ncli-binaries = [\n")
        self.assertTrue(self.error(gen.gen_cli, box.repo()).startswith("cli: tools/gate/crate-groups.toml: "))

    def test_D90_unreadable_cargo_metadata(self):
        box = Sandbox(self)
        write(box.root / gen.GROUPS, GROUPS)
        write(box.tools / "metadata.json", "not json")
        self.assertTrue(self.error(gen.gen_cli, box.repo()).startswith("cli: cargo metadata: unreadable output ("))

    def hardware_box(self, inventory, listing="assembly Full u585-full\n"):
        box = Sandbox(self)
        write(box.root / gen.INVENTORY, inventory)
        box.binary("u585-hardware", listing)
        return box

    def test_HWP_8_listing_errors(self):
        head = "assembly Full u585-full\n"
        cases = [(head + "window 0x40004800 0x400\n", 2, "window 0x40004800 0x400"),
                 (head + "part usart3 usart\n", 2, "part usart3 usart"),
                 (head + "part x - X\nwindow 0x40004800 big\n", 3, "window 0x40004800 big"),
                 (head + "part x - X\nwindow 0xZZ 0x400\n", 3, "window 0xZZ 0x400"),
                 (head + "model USART3 0x40004800 Usart usart\n", 2, "model USART3 0x40004800 Usart usart"),
                 ("part x - X\n" + head, 1, "part x - X")]
        for listing, n, line in cases:
            box = self.hardware_box('[[peripheral]]\nname = "RCC"\nbase = 1\n', listing)
            self.assertEqual(self.error(gen.gen_hardware, box.repo()),
                             f"hardware: u585-hardware line {n}: unexpected '{line}'")

    def test_HWP_10_inventory_errors(self):
        box = self.hardware_box("[[peripheral]\n")
        self.assertTrue(self.error(gen.gen_hardware, box.repo()).startswith(
            "hardware: crates/sim-board-stm32u585/spec/ref/inventory.toml: "))
        box = self.hardware_box('[[peripheral]]\nname = "RCC"\n')
        self.assertEqual(self.error(gen.gen_hardware, box.repo()),
                         "hardware: crates/sim-board-stm32u585/spec/ref/inventory.toml: [[peripheral]] 1 has no name "
                         "and integer base")

    def bench(self, text):
        root = self.tree()
        write(root / gen.RESULTS / "r.json", text)
        return self.error(gen.gen_bench, gen.Repo(root), ["r.json"])

    def test_D88_bench_not_json(self):
        self.assertTrue(self.bench("{").startswith("bench: r.json: not JSON ("))

    def test_D88_bench_without_commit(self):
        result = json.loads((REAL / gen.RESULTS / RESULT).read_text())
        del result["commit"]
        self.assertEqual(self.bench(json.dumps(result)), "bench: r.json: no commit")

    def test_D88_bench_without_a_cell(self):
        result = json.loads((REAL / gen.RESULTS / RESULT).read_text())
        del result["cells"]["S2-ptr"]["renode"]
        self.assertEqual(self.bench(json.dumps(result)), "bench: r.json: no cell S2-ptr / renode")

    def test_a_usage_error_is_one_line(self):
        box = Sandbox(self)
        self.assertEqual(box.main("--nope"), (1, "", "docs-gen: usage: ./x docs-gen [--check]\n"))


if __name__ == "__main__":
    unittest.main()
