//! L1 regression vector files (format documented in `tests/vectors/README.md`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::state::{CpuSnapshot, Outcome, from_hex};

/// Format of files whose vectors have no FP state and no `fixed` context.
pub const FORMAT: u32 = 1;

/// Format of files with vectors that carry `fp` or `fixed` (add-only extension of [`FORMAT`]).
pub const FORMAT_FP: u32 = 2;

/// One single-instruction test.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vector {
    /// Unique name inside the file: `<class>/<index> <encoding> <insn>`.
    pub name: String,
    /// Encoding name from the generator's class table.
    pub encoding: String,
    /// Instruction halfwords in hex, `hw1` first (`"4408"`, `"f102 0301"`).
    pub insn: String,
    /// State before the instruction.
    pub initial: CpuSnapshot,
    /// Expected result (all oracles agreed on it).
    pub outcome: Outcome,
}

/// A file of vectors of one encoding class.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorFile {
    /// Format version: [`FORMAT`], or [`FORMAT_FP`] if a vector has `fp` or `fixed` ([`format_of`]).
    pub format: u32,
    /// Encoding class.
    pub class: String,
    /// Architecture profile the vectors are valid for.
    pub isa: String,
    /// Generator seed.
    pub seed: u64,
    /// Oracles that agreed on every outcome.
    pub oracles: Vec<String>,
    /// The tests.
    pub tests: Vec<Vector>,
}

/// A case on which the oracles disagree (input for a hardware golden capture).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disagreement {
    /// Unique id (`<class>-s<seed>-<encoding>-<n>`), also the file name.
    pub id: String,
    /// Encoding class.
    pub class: String,
    /// Encoding name.
    pub encoding: String,
    /// Instruction halfwords in hex.
    pub insn: String,
    /// State before the instruction (operand values shrunk while the disagreement persisted).
    pub initial: CpuSnapshot,
    /// Outcome per oracle.
    pub outcomes: BTreeMap<String, Outcome>,
}

impl VectorFile {
    /// Serializes with one test per line (compact, diff-friendly).
    ///
    /// # Errors
    /// As [`json`].
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        let header = Self {
            tests: Vec::new(),
            ..self.clone()
        };
        // The errors pass through the combinators: none of the types of this module fails to serialize.
        let tests: Result<Vec<String>, _> = self.tests.iter().map(json).collect();
        json(&header).and_then(|head| tests.map(|tests| one_test_per_line(&head, &tests)))
    }

    /// Parses a vector file.
    ///
    /// # Errors
    /// Malformed JSON, an unsupported format version, or a format 1 file with format 2 fields.
    pub fn parse(text: &str) -> Result<Self, String> {
        let file: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        match file.format {
            FORMAT if format_of(&file.tests) != FORMAT => {
                return Err("format 1 file with fp or fixed fields (format 2)".to_string());
            }
            FORMAT | FORMAT_FP => {}
            other => return Err(format!("unsupported vector format {other}")),
        }
        match file.tests.iter().find(|t| final_fp_mismatch(t)) {
            Some(t) => Err(format!(
                "vector {}: final.fp must be present exactly when initial.fp is",
                t.name
            )),
            None => Ok(file),
        }
    }
}

/// The file text of [`VectorFile::to_json`]: the compact `header` (with an empty `tests` array, its last field)
/// and the compact `tests`, one per line.
fn one_test_per_line(header: &str, tests: &[String]) -> String {
    let head = header.strip_suffix("[]}").unwrap_or(header);
    let last = if tests.is_empty() { "" } else { "\n" };
    format!("{head}[\n{}{last}]}}\n", tests.join(",\n"))
}

/// `outcome.final` carries `fp` exactly when `initial` has it. An exception outcome has no final state
/// (state after exception entry is not compared), so it is exempt.
fn final_fp_mismatch(t: &Vector) -> bool {
    match &t.outcome {
        Outcome::Final(f) => f.fp.is_some() != t.initial.fp.is_some(),
        Outcome::Exception(_) => false,
    }
}

/// The lowest format that can store `tests`: [`FORMAT_FP`] if any vector has `fp` or `fixed` (initial or final).
#[must_use]
pub fn format_of(tests: &[Vector]) -> u32 {
    if tests.iter().any(|t| {
        t.initial.fp.is_some()
            || t.initial.fixed.is_some()
            || matches!(&t.outcome, Outcome::Final(f) if f.fp.is_some())
    }) {
        FORMAT_FP
    } else {
        FORMAT
    }
}

/// `value` as compact JSON.
///
/// # Errors
/// The [`serde_json::Error`] of a `Serialize` impl that fails, or of a map whose keys are not strings (the types
/// of this module have neither).
pub fn json<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string(value)
}

/// Like [`json`], indented.
///
/// # Errors
/// As [`json`].
pub fn json_pretty<T: Serialize>(value: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(value)
}

/// Formats instruction bytes (memory order) as halfwords in hex, `hw1` first.
#[must_use]
pub fn insn_hex(bytes: &[u8]) -> String {
    bytes
        .chunks(2)
        .map(|c| {
            format!(
                "{:04x}",
                u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parses [`insn_hex`] output back into memory-order bytes.
///
/// # Errors
/// If a halfword is not 4 hex digits or there are not 1 or 2 halfwords.
pub fn insn_bytes(text: &str) -> Result<Vec<u8>, String> {
    let halfwords: Vec<&str> = text.split_whitespace().collect();
    if !(1..=2).contains(&halfwords.len()) {
        return Err(format!("instruction {text:?} must have 1 or 2 halfwords"));
    }
    let mut out = Vec::new();
    for hw in halfwords {
        let b = from_hex(hw)?;
        if b.len() != 2 {
            return Err(format!("halfword {hw:?} must have 4 hex digits"));
        }
        out.extend([b[1], b[0]]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Exception, FinalState, FixedContext, FpState, XPSR_T};

    fn vector(n: usize) -> Vector {
        let initial = CpuSnapshot {
            regs: [u32::try_from(n).unwrap(); 16],
            xpsr: XPSR_T,
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        };
        let outcome = if n == 0 {
            Outcome::Exception(Exception::UndefInstr)
        } else {
            Outcome::Final(Box::new(FinalState {
                regs: [1; 16],
                xpsr: XPSR_T,
                writes: vec![],
                fp: None,
            }))
        };
        Vector {
            name: format!("c/{n}"),
            encoding: "E".into(),
            insn: "4408".into(),
            initial,
            outcome,
        }
    }

    #[test]
    fn file_round_trip_one_test_per_line() {
        let file = VectorFile {
            format: FORMAT,
            class: "c".into(),
            isa: "armv8m.main+dsp".into(),
            seed: 1,
            oracles: vec!["unicorn".into(), "qemu".into()],
            tests: vec![vector(0), vector(1)],
        };
        let text = file.to_json().unwrap();
        assert_eq!(text.lines().count(), 4);
        assert!(
            text.contains("\"tests\":[\n{") && text.ends_with("}\n]}\n"),
            "{text}"
        );
        assert!(text.starts_with(r#"{"format":1,"class":"c""#));
        assert_eq!(VectorFile::parse(&text).unwrap(), file);
        let empty = VectorFile {
            tests: vec![],
            ..file
        };
        assert_eq!(VectorFile::parse(&empty.to_json().unwrap()).unwrap(), empty);
        assert!(empty.to_json().unwrap().ends_with("\"tests\":[\n]}\n"));
        assert!(VectorFile::parse("{").is_err());
        let future = empty
            .to_json()
            .unwrap()
            .replace(r#""format":1"#, r#""format":3"#);
        assert_eq!(
            VectorFile::parse(&future).unwrap_err(),
            "unsupported vector format 3"
        );
    }

    fn fp_vector() -> Vector {
        let mut v = vector(1);
        v.initial.fp = Some(FpState {
            s: [0x3F80_0000; 32],
            fpscr: 0x0300_0000,
        });
        v.outcome = Outcome::Final(Box::new(FinalState {
            regs: [1; 16],
            xpsr: XPSR_T,
            writes: vec![],
            fp: v.initial.fp.clone(),
        }));
        v
    }

    #[test]
    fn format_2_round_trip_and_format_choice() {
        let mut fixed_only = vector(1);
        fixed_only.initial.fixed = Some(FixedContext {
            msplim: Some(0x1000),
            ..FixedContext::default()
        });
        assert_eq!(format_of(&[vector(0), vector(1)]), FORMAT);
        assert_eq!(format_of(&[vector(0), fp_vector()]), FORMAT_FP);
        assert_eq!(format_of(&[fixed_only.clone()]), FORMAT_FP);
        for tests in [vec![fp_vector()], vec![vector(0), fixed_only]] {
            let file = VectorFile {
                format: FORMAT_FP,
                class: "fp".into(),
                isa: "armv8m.main+dsp+fp".into(),
                seed: 2,
                oracles: vec!["qemu".into()],
                tests,
            };
            let text = file.to_json().unwrap();
            assert!(text.starts_with(r#"{"format":2,"class":"fp""#));
            assert_eq!(VectorFile::parse(&text).unwrap(), file);
        }
    }

    #[test]
    fn format_2_file_without_fp_fields_is_accepted_and_format_1_with_them_is_not() {
        let plain = VectorFile {
            format: FORMAT_FP,
            class: "c".into(),
            isa: "x".into(),
            seed: 1,
            oracles: vec![],
            tests: vec![vector(1)],
        };
        assert_eq!(VectorFile::parse(&plain.to_json().unwrap()).unwrap(), plain);
        let lying = VectorFile {
            format: FORMAT,
            tests: vec![fp_vector()],
            ..plain
        };
        assert_eq!(
            VectorFile::parse(&lying.to_json().unwrap()).unwrap_err(),
            "format 1 file with fp or fixed fields (format 2)"
        );
    }

    fn final_with_fp(fp: Option<FpState>) -> Outcome {
        Outcome::Final(Box::new(FinalState {
            regs: [1; 16],
            xpsr: XPSR_T,
            writes: vec![],
            fp,
        }))
    }

    #[test]
    fn format_1_file_with_final_fp_is_rejected() {
        let mut v = vector(1);
        v.outcome = final_with_fp(fp_vector().initial.fp);
        assert_eq!(format_of(std::slice::from_ref(&v)), FORMAT_FP);
        let file = VectorFile {
            format: FORMAT,
            class: "c".into(),
            isa: "x".into(),
            seed: 1,
            oracles: vec![],
            tests: vec![v],
        };
        assert_eq!(
            VectorFile::parse(&file.to_json().unwrap()).unwrap_err(),
            "format 1 file with fp or fixed fields (format 2)"
        );
    }

    #[test]
    fn final_fp_must_match_initial_fp() {
        let file = |tests| VectorFile {
            format: FORMAT_FP,
            class: "c".into(),
            isa: "x".into(),
            seed: 1,
            oracles: vec![],
            tests,
        };
        let mut missing = fp_vector();
        missing.outcome = final_with_fp(None);
        let mut extra = vector(1);
        extra.outcome = final_with_fp(fp_vector().initial.fp);
        for bad in [missing, extra] {
            let err = VectorFile::parse(&file(vec![bad]).to_json().unwrap()).unwrap_err();
            assert_eq!(
                err,
                "vector c/1: final.fp must be present exactly when initial.fp is"
            );
        }
        // an exception outcome has no final state and is exempt
        let mut exc = fp_vector();
        exc.outcome = Outcome::Exception(Exception::UndefInstr);
        assert!(VectorFile::parse(&file(vec![exc]).to_json().unwrap()).is_ok());
    }

    #[test]
    fn insn_text() {
        assert_eq!(insn_hex(&[0x08, 0x44]), "4408");
        assert_eq!(insn_hex(&[0x02, 0xf1, 0x01, 0x03]), "f102 0301");
        assert_eq!(insn_hex(&[0x08]), "0008");
        assert_eq!(
            insn_bytes("f102 0301").unwrap(),
            vec![0x02, 0xf1, 0x01, 0x03]
        );
        assert!(insn_bytes("").is_err());
        assert!(insn_bytes("1 2 3").is_err());
        assert!(insn_bytes("44").is_err());
        assert!(insn_bytes("zzzz").is_err());
    }

    #[test]
    fn a_value_that_does_not_serialize_is_an_error() {
        let tuple_keys = BTreeMap::from([((1_u8, 2_u8), 3_u8)]);
        let message = "key must be a string";
        assert_eq!(json(&tuple_keys).unwrap_err().to_string(), message);
        assert_eq!(json_pretty(&tuple_keys).unwrap_err().to_string(), message);
        assert_eq!(json(&[1_u8, 2]).unwrap(), "[1,2]");
        assert_eq!(json_pretty(&[1_u8]).unwrap(), "[\n  1\n]");
    }
}
