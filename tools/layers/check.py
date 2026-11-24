"""Layer rules of a workspace (specs/architecture/crates.md "How it works"), the gate's check `layers`
(tools/gate/checks/rust.py): workspace-internal dependency edges, product crates that depend on harness-only crates,
the unsafe rule, and `.rs` files that name `__private` in a crate outside `private_allowed` (ports.md "Guarantees");
every crate in `private_allowed` must be a workspace member.

The rules are the `layers` table of the workspace data (`[workspace.metadata.gate.layers]`, tools/gate/workspace.py):
`allowed` maps each member to the members it may depend on, and `rules` holds the lists `harness_only`,
`unsafe_allowed`, and `private_allowed`; an absent list is empty. Members and their dependencies come from the
manifests (`workspace.edges`), not from `cargo metadata`."""
import pathlib, re

PRIVATE = re.compile(r"(?<!\w)__private(?!\w)")
DEV = "dev-dependencies"  # the dependency table whose edges the layers leave out


def rust_files(crate_dir):
    """Every `.rs` file under `crate_dir`, recursively, outside any `target` directory, in path order."""
    crate_dir = pathlib.Path(crate_dir)
    return sorted(p for p in crate_dir.rglob("*.rs")
                  if p.is_file() and "target" not in p.relative_to(crate_dir).parts[:-1])


def private_findings(name, crate_dir, allowed, root):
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


def stale_allowed(allowed, members, where):
    """One error per crate in `private_allowed` that is not a workspace member; WHERE names the rules' manifest."""
    return [f"ERROR {name}: in private_allowed of {where} but not a workspace crate"
            for name in allowed if name not in members]


def violations(rules, members, edges, root, where):
    """Every violation of RULES (the `layers` table) by the workspace's MEMBERS ({name: manifest directory relative to
    ROOT}) and their EDGES ({name: {(member, its table of workspace.DEP_TABLES)}}), in crate order; paths in the
    findings are relative to ROOT, and WHERE names the manifest that holds the rules. A dev-dependency is no edge of
    the layers, but a product crate's dev-dependency on a harness-only crate is a finding."""
    allowed, meta = rules.get("allowed", {}), rules.get("rules", {})
    harness, unsafe, private = (meta.get(key, []) for key in ("harness_only", "unsafe_allowed", "private_allowed"))
    errors = []
    for name in sorted(members):
        if name not in allowed:
            errors.append(f"ERROR {name}: crate not listed in the layers of {where}")
            continue
        for dep, kind in sorted(edges[name]):
            if dep not in allowed[name] and kind != DEV:
                errors.append(f"ERROR {name} -> {dep}: edge not allowed")
            if dep in harness and name not in harness:
                errors.append(f"ERROR {name} -> {dep}: product crate depends on harness-only crate")
        crate_dir = pathlib.Path(root) / members[name]
        lib = crate_dir / "src/lib.rs"
        head = lib.read_text() if lib.exists() else ""
        if name not in unsafe and "#![forbid(unsafe_code)]" not in head:
            errors.append(f"ERROR {name}: missing #![forbid(unsafe_code)] in src/lib.rs")
        errors += private_findings(name, crate_dir, private, root)
    return errors + stale_allowed(private, members, where)
