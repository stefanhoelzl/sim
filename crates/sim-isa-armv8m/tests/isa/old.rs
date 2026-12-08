//! The one-time check of vector-pipeline feature 3 against feature 2's vectors (6aaa7af21), run by hand: `SIM_OLD`
//! names a directory of feature 2's format A files, its `tests/vectors/thumb/`.
//!
//! Every vector there but those of `again` rows has an expected line of its id with an outcome, its input the same
//! instruction, registers, special registers (PRIMASK and FAULTMASK the expected line's), and monitor, and the same
//! outcome, ruled or not; and each byte of its blocks but the instruction's is its input's pattern byte
//! ([`Pattern::byte`]): feature 2's bytes came from the generator's pattern, so this is the one check of both pattern
//! implementations from outside them.

use super::{BTreeMap, PathBuf, Pattern, hex, instruction, read};

/// A minimal reader of format A: the fields of a vector's line, `|` apart.
fn fields(line: &str) -> Vec<&str> {
    line.split('|').collect()
}

/// The lines of the inputs and the expected file of `name`, by id.
fn new_lines(name: &str) -> BTreeMap<String, (String, String)> {
    let (inputs, expected) = (read("inputs", name), read("expected", name));
    let pairs = inputs.lines().skip(1).zip(expected.lines().skip(1));
    pairs
        .map(|(i, e)| (fields(i)[0].to_owned(), (i.to_owned(), e.to_owned())))
        .collect()
}

/// The pc of an input's registers field: its sixteenth register, in hex.
fn pc_of(regs: &str) -> u32 {
    let pc = regs.split(' ').nth(15).expect("the input has 16 registers");
    u32::from_str_radix(pc, 16).expect("the pc is hex")
}

/// What differs between the old vector `line` and its new input and expected line, if anything; the bytes checked.
fn differs(line: &str, new: &BTreeMap<String, (String, String)>) -> (Option<String>, usize) {
    let old = fields(line);
    let Some((input, expected)) = new.get(old[0]) else {
        return (Some("no input".into()), 0);
    };
    let (i, e) = (fields(input), fields(expected));
    if e[0] != i[0] {
        return (
            Some(format!(
                "expected line {:?} beside the input {:?}",
                e[0], i[0]
            )),
            0,
        );
    }
    if e.len() == 2 {
        return (Some(format!("expected {}", e[1])), 0);
    }
    let mut special: Vec<&str> = i[3].split(' ').collect();
    let masks: Vec<&str> = e[1].split(' ').collect();
    special[3] = masks[0];
    special[4] = masks[1];
    let rule = e.get(3).copied().filter(|r| !r.is_empty());
    let checks = [
        ("insn", old[1] == i[1]),
        ("registers", old[2] == i[2]),
        ("special registers", old[3] == special.join(" ")),
        ("monitor", old[5] == i[5]),
        ("outcome", old[6] == e[2]),
        ("rule", old.get(7).copied() == rule),
    ];
    if let Some((what, _)) = checks.iter().find(|(_, same)| !same) {
        let short = |s: &str| s.chars().take(160).collect::<String>();
        return (
            Some(format!(
                "{what}: {} against {}",
                short(line),
                short(expected)
            )),
            0,
        );
    }
    let pattern = i[4]
        .parse::<Pattern>()
        .expect("the input has a memory pattern");
    let pc = pc_of(i[2]);
    let insn =
        pc..pc + u32::try_from(instruction(i[1]).len()).expect("the instruction size fits a u32");
    let mut checked = 0;
    for block in old[4].split(' ').filter(|b| !b.is_empty()) {
        let (addr, data) = block.split_once(':').expect("a write block is addr:data");
        let addr = u32::from_str_radix(addr, 16).expect("a write address is hex");
        for (at, byte) in (addr..).zip(hex(data)) {
            if insn.contains(&at) {
                continue;
            }
            checked += 1;
            if pattern.byte(at) != byte {
                return (Some(format!("byte at {at:#010x}: {line}")), checked);
            }
        }
    }
    (None, checked)
}

#[test]
#[ignore = "the one-time check against feature 2's vectors, by hand: SIM_OLD is feature 2's tests/vectors/thumb"]
fn feature_2s_vectors_are_unchanged_but_the_again_rows() {
    let old = PathBuf::from(std::env::var("SIM_OLD").expect("SIM_OLD names the old vectors"));
    let mut names: Vec<String> = std::fs::read_dir(&old)
        .expect("the old vector directory reads")
        .map(|e| {
            e.expect("each directory entry reads")
                .file_name()
                .into_string()
                .expect("a file name is UTF-8")
        })
        .filter(|n| {
            std::path::Path::new(n)
                .extension()
                .is_some_and(|x| x == "txt")
        })
        .collect();
    names.sort();
    let (mut vectors, mut again, mut bytes, mut others) = (0, 0, 0, 0);
    let mut changed = Vec::new();
    for name in &names {
        let new = new_lines(name);
        let text = std::fs::read_to_string(old.join(name)).expect("the old vector file reads");
        for line in text.lines().skip(1) {
            vectors += 1;
            let row = line
                .split('|')
                .next()
                .expect("a line has an id")
                .split_once(' ')
                .expect("an id is an encoding and a row")
                .1;
            if row.starts_with("again") {
                again += 1;
                continue;
            }
            let (differs, checked) = differs(line, &new);
            bytes += checked;
            let id = line.split('|').next().expect("a line has an id");
            let others_now = new
                .get(id)
                .map(|(_, e)| fields(e).get(4..).map(<[&str]>::to_vec));
            let others_then = fields(line).get(8..).map(<[&str]>::to_vec);
            if differs.is_none() && others_then.is_some() && others_now != Some(others_then) {
                others += 1;
            }
            changed.extend(differs.map(|d| format!("{name}: {d}")));
        }
    }
    println!(
        "{} files, {vectors} vectors, {again} of again rows, {} changed, {bytes} bytes checked against their pattern; \
         {others} ruled vectors whose other oracle's outcome changed",
        names.len(),
        changed.len()
    );
    for c in changed.iter().take(20) {
        println!("{c}");
    }
    assert!(changed.is_empty(), "{} changed", changed.len());
}
