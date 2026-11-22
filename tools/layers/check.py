#!/usr/bin/env python3
"""Layer check (specs/architecture/crates.md "How it works"): workspace-internal dependency edges, product crates
that depend on harness-only crates, the unsafe rule, and `.rs` files that name `__private` in a crate outside
`private_allowed` (ports.md "Guarantees"); every crate in `private_allowed` must be a workspace member.

Runs inside the dev container: python3 tools/layers/check.py. Exit code 1 on any violation.
"""
import json, pathlib, re, subprocess, sys, tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
PRIVATE = re.compile(r"(?<!\w)__private(?!\w)")


def rust_files(crate_dir):
    """Every `.rs` file under `crate_dir`, recursively, outside any `target` directory, in path order."""
    crate_dir = pathlib.Path(crate_dir)
    return sorted(p for p in crate_dir.rglob("*.rs")
                  if p.is_file() and "target" not in p.relative_to(crate_dir).parts[:-1])


def private_findings(name, crate_dir, allowed, root=ROOT):
    """One finding per line of a `.rs` file of crate `name` that names `__private` (comments and strings count),
    none for a crate in `allowed`. Paths in the findings are relative to `root`."""
    if name in allowed:
        return []
    findings = []
    for path in rust_files(crate_dir):
        for number, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
            if PRIVATE.search(line):
                findings.append(f"ERROR {name}: {path.relative_to(root)}:{number}: names __private")
    return findings


def stale_allowed(allowed, members):
    """One error per crate in `private_allowed` that is not a workspace member."""
    return [f"ERROR {name}: in private_allowed of tools/layers/layers.toml but not a workspace crate"
            for name in allowed if name not in members]


def violations(rules, packages, root=ROOT):
    """Every violation of RULES (layers.toml, parsed) by PACKAGES (the package dicts of `cargo metadata`), in crate
    order; paths in the findings are relative to ROOT."""
    allowed, meta = rules["allowed"], rules["rules"]
    members = {p["name"]: p for p in packages}
    errors = []
    for name, pkg in sorted(members.items()):
        if name not in allowed:
            errors.append(f"ERROR {name}: crate not listed in tools/layers/layers.toml")
            continue
        for dep in pkg["dependencies"]:
            if dep["name"] in members and dep["name"] not in allowed[name] and dep["kind"] != "dev":
                errors.append(f"ERROR {name} -> {dep['name']}: edge not allowed")
            if dep["name"] in meta["harness_only"] and name not in meta["harness_only"]:
                errors.append(f"ERROR {name} -> {dep['name']}: product crate depends on harness-only crate")
        crate_dir = pathlib.Path(pkg["manifest_path"]).parent
        lib = crate_dir / "src/lib.rs"
        head = lib.read_text() if lib.exists() else ""
        if name not in meta["unsafe_allowed"] and "#![forbid(unsafe_code)]" not in head:
            errors.append(f"ERROR {name}: missing #![forbid(unsafe_code)] in src/lib.rs")
        errors += private_findings(name, crate_dir, meta["private_allowed"], root)
    return errors + stale_allowed(meta["private_allowed"], members)


def main():
    rules = tomllib.loads((ROOT / "tools/layers/layers.toml").read_text())
    md = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps"],
                                   cwd=ROOT, capture_output=True, text=True, check=True).stdout)
    errors = violations(rules, md["packages"])
    for e in errors:
        print(e)
    print(f"layers: {len(md['packages'])} crates, {len(errors)} violations")
    sys.exit(1 if errors else 0)


if __name__ == "__main__":
    main()
