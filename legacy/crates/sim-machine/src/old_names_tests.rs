//! No name of the old access path remains in the product code of the workspace's crates (memory-access.md
//! "Interconnects"): the address spaces and their bus masters, the CPU's route cache and its learned routes, and the
//! space half of a part's state went with the old path.

use std::path::{Path, PathBuf};

/// The names of the old path, each a whole word of code (comments aside).
const OLD_NAMES: [&str; 15] = [
    "AddressSpace",
    "BusMaster",
    "BusFanOut",
    "RouteCache",
    "learn_route",
    "test_bus",
    "core_attached",
    "core_rule",
    "learn_pages",
    "learn_page",
    "taught_by_places",
    "Taught",
    "spaces",
    "PartState::master",
    "PartState::masters",
];

/// The product sources under `dir`: every `.rs` file outside a `tests` directory, but no test module's file
/// (`*_tests.rs`, `tests.rs`).
fn product_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).expect("a source directory");
    for path in entries.flatten().map(|e| e.path()) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a file name");
        if path.is_dir() {
            if name != "tests" && name != "target" {
                product_sources(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs")
            && !name.ends_with("_tests.rs")
            && name != "tests.rs"
        {
            out.push(path);
        }
    }
}

/// Whether `name` is a whole word in `code` (no identifier character on either side).
fn has_word(code: &str, name: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(name).any(|(at, _)| {
        let before = code[..at].chars().next_back();
        let after = code[at + name.len()..].chars().next();
        !before.is_some_and(ident) && !after.is_some_and(ident)
    })
}

/// The old names in `text`, a source file's, with their line numbers: in its code, not in its comments.
fn old_names_in(text: &str) -> Vec<(usize, &'static str)> {
    let code = |line: &str| line.split("//").next().unwrap_or_default().to_owned();
    (text.lines().enumerate())
        .flat_map(|(i, line)| {
            let code = code(line);
            (OLD_NAMES.iter())
                .filter(move |name| has_word(&code, name))
                .map(move |name| (i + 1, *name))
        })
        .collect()
}

#[test]
fn an_old_name_in_code_is_found_and_one_in_a_comment_is_not() {
    let text = "let s = AddressSpace::new();\n// AddressSpace went\nlet bus_master = 1;\nx.spaces.len();\n\
                describe::PartState::masters(&s);\n";
    let found = [
        (1, "AddressSpace"),
        (4, "spaces"),
        (5, "PartState::masters"),
    ];
    assert_eq!(
        old_names_in(text),
        found,
        "a qualified name only as a whole"
    );
}

#[test]
fn no_old_name_in_product_code() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    product_sources(&crates, &mut files);
    assert!(files.len() > 100, "the crates' sources: {}", files.len());
    let found: Vec<String> = (files.iter())
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).expect("a source file");
            let at = path.display().to_string();
            old_names_in(&text)
                .into_iter()
                .map(move |(line, name)| format!("{at}:{line}: {name}"))
        })
        .collect();
    assert!(
        found.is_empty(),
        "old names of the old path:\n{}",
        found.join("\n")
    );
}
