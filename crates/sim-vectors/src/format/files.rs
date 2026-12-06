//! The four files: the inputs (`I`), an oracle's results (`R`), the expected outcomes (`E`), and the disagreements
//! (`D`). A header line, then one line per case in the plan's order; `<id>` is `<encoding> <row>`, unique per class.
//!
//! ```text
//!  I|<class>|<isa>        <id>|<insn>|<r0..r15>|<xpsr msp psp primask faultmask basepri control>|<memory>|<monitor>
//!  R|<class>|<oracle>     <id>|<outcome, masks 0>|<outcome, the case's masks, or ->|<accesses>
//!  E|<class>|<oracles>    <id>|<primask faultmask>|<outcome>|<rule>|<oracle>=<outcome>...   or   <id>|-<reason>
//!  D|<class>              <id>|<oracle>=<outcome>|...
//! ```

use std::collections::{BTreeMap, BTreeSet};

use super::text::{
    accesses, header, header_fields, numbers, outcome, parse_accesses, parse_insn, parse_outcome,
    parse_state, plain, state_fields,
};
use super::{Block, FormatError, ISA, Insn, Outcome, Pattern, State};
use crate::oracle::{Access, regions};

/// One case of the inputs: its id, its instruction, the state it runs from, and its memory's pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The encoding's name in the decode tables (`T3`; `T16` and `T32` for an undefined word).
    pub encoding: String,
    /// The row's name, unique per encoding.
    pub row: String,
    /// The instruction.
    pub insn: Insn,
    /// The state without memory; PRIMASK and FAULTMASK the case's own.
    pub state: State,
    /// What the three regions hold.
    pub pattern: Pattern,
}

impl Input {
    /// Its id, `<encoding> <row>`.
    #[must_use]
    pub fn id(&self) -> String {
        format!("{} {}", self.encoding, self.row)
    }

    /// Its PRIMASK and FAULTMASK.
    #[must_use]
    pub const fn masks(&self) -> (u32, u32) {
        (self.state.primask, self.state.faultmask)
    }

    /// The state an oracle runs, with PRIMASK and FAULTMASK `masks`: its blocks the three regions around the pc
    /// ([`regions`]), each byte the pattern's, then the instruction at R15.
    #[must_use]
    pub fn filled(&self, masks: (u32, u32)) -> State {
        self.filled_from(masks, &mut Fills::default())
    }

    /// [`Input::filled`], each region's bytes from `fills`, which keeps them for the next input.
    pub fn filled_from(&self, masks: (u32, u32), fills: &mut Fills) -> State {
        let pc = self.state.regs[15];
        let mut mem: Vec<Block> = regions(pc)
            .into_iter()
            .map(|(start, end)| Block {
                addr: start,
                data: fills.bytes(self.pattern, (start, end)).to_vec(),
            })
            .collect();
        let code = self.insn.bytes();
        for (addr, byte) in (pc..).zip(&code) {
            for b in mem.iter_mut().filter(|b| b.contains(addr, 1)) {
                b.data[(addr - b.addr) as usize] = *byte;
            }
        }
        State {
            mem,
            ..self.state.with_masks(masks)
        }
    }
}

/// The bytes of the regions a pattern fills, kept by the pattern and the region: the cases of a class fill each once.
#[derive(Debug, Default)]
pub struct Fills(BTreeMap<(Pattern, u32, u32), Vec<u8>>);

impl Fills {
    /// The bytes `pattern` gives the region `start..end`.
    fn bytes(&mut self, pattern: Pattern, (start, end): (u32, u32)) -> &[u8] {
        self.0
            .entry((pattern, start, end))
            .or_insert_with(|| (start..end).map(|a| pattern.byte(a)).collect())
    }
}

/// The inputs of a class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputFile {
    /// The class: a described instruction's name, or `undefined`.
    pub class: String,
    /// The cases, in the plan's order.
    pub inputs: Vec<Input>,
}

impl InputFile {
    /// The file's text.
    ///
    /// # Errors
    /// [`FormatError::Text`] for a class, an encoding, or a row with a separator or a line break.
    pub fn to_text(&self) -> Result<String, FormatError> {
        let mut out = header('I', &[&self.class, ISA])?;
        for i in &self.inputs {
            let [regs, special, exclusive] = state_fields(&i.state);
            let fields = [
                plain(&i.id())?.to_owned(),
                i.insn.to_string(),
                regs,
                special,
                i.pattern.to_string(),
                exclusive,
            ];
            out.push_str(&fields.join("|"));
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Line`] for a line that isn't an input, whose
    /// R13 isn't the stack pointer CONTROL.SPSEL selects, or whose id another line has.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("inputs", 'I', lines.next().unwrap_or_default(), 2)?;
        if fields[1] != ISA {
            return Err(FormatError::Header(
                "inputs",
                text.lines().next().unwrap_or_default().into(),
            ));
        }
        let mut inputs: Vec<Input> = Vec::new();
        let mut ids = BTreeSet::new();
        for (n, line) in (2..).zip(lines) {
            let input = parse_input(line).map_err(|e| FormatError::Line(n, e))?;
            if !ids.insert(input.id()) {
                return Err(FormatError::Line(n, format!("{} twice", input.id())));
            }
            inputs.push(input);
        }
        Ok(Self {
            class: fields[0].into(),
            inputs,
        })
    }

    /// The input of `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Input> {
        self.inputs.iter().find(|i| i.id() == id)
    }
}

/// The input of a line.
fn parse_input(line: &str) -> Result<Input, String> {
    let fields: Vec<&str> = line.split('|').collect();
    let [id, insn, regs, special, memory, exclusive] = fields[..] else {
        return Err(format!("{} fields, not 6", fields.len()));
    };
    let (encoding, row) = id.split_once(' ').ok_or("no encoding and row")?;
    Ok(Input {
        encoding: encoding.into(),
        row: row.into(),
        insn: parse_insn(insn)?,
        state: parse_state(regs, special, exclusive)?,
        pattern: memory.parse()?,
    })
}

/// A line of a file of one line per input: its number from 1, its input, and its fields after the id.
type PerInput<'t, 'i> = (usize, &'i Input, Vec<&'t str>);

/// The lines of a file that has one for each input of `inputs`, in their order: each line's fields after its id,
/// with its input; an error names the first line whose id isn't its input's.
fn per_input<'t, 'i>(
    lines: impl Iterator<Item = &'t str>,
    inputs: &'i InputFile,
) -> Result<Vec<PerInput<'t, 'i>>, FormatError> {
    let lines: Vec<&str> = lines.collect();
    if lines.len() != inputs.inputs.len() {
        return Err(FormatError::Inputs(format!(
            "{} lines, not one for each of the {} inputs",
            lines.len(),
            inputs.inputs.len()
        )));
    }
    let mut out = Vec::with_capacity(lines.len());
    for ((n, line), input) in (2..).zip(lines).zip(&inputs.inputs) {
        let mut fields = line.split('|');
        let id = fields.next().unwrap_or_default();
        if id != input.id() {
            return Err(FormatError::Inputs(format!(
                "line {n}: {id:?}, not the input's {:?}",
                input.id()
            )));
        }
        out.push((n, input, fields.collect()));
    }
    Ok(out)
}

/// Fails unless `class` is the inputs'.
fn same_class(class: &str, inputs: &InputFile) -> Result<(), FormatError> {
    if class == inputs.class {
        Ok(())
    } else {
        Err(FormatError::Inputs(format!(
            "class {class:?}, not the inputs' {:?}",
            inputs.class
        )))
    }
}

/// An oracle's result of one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// The input's id.
    pub id: String,
    /// The outcome with PRIMASK and FAULTMASK 0.
    pub plain: Outcome,
    /// The outcome with the case's own, where they aren't both 0 and the first run completed.
    pub masked: Option<Outcome>,
    /// The memory accesses of the first run, of an oracle that traces them.
    pub accesses: Vec<Access>,
}

/// An oracle's results of a class's inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultFile {
    /// The class.
    pub class: String,
    /// The oracle's name.
    pub oracle: String,
    /// A result per input, in the inputs' order.
    pub results: Vec<Recorded>,
}

impl ResultFile {
    /// The file's text; each outcome is written against the state its run started from.
    ///
    /// # Errors
    /// [`FormatError::Inputs`] where the results aren't those of `inputs`, [`FormatError::Text`] for a text with a
    /// separator or a line break.
    pub fn to_text(&self, inputs: &InputFile) -> Result<String, FormatError> {
        same_class(&self.class, inputs)?;
        let mut out = header('R', &[&self.class, &self.oracle])?;
        let ids = self.results.iter().map(|r| r.id.as_str());
        for ((_, input, _), r) in per_input(ids, inputs)?.into_iter().zip(&self.results) {
            let plain = outcome(&r.plain, &input.state.with_masks((0, 0)), input.insn)?;
            let masked = match &r.masked {
                Some(o) => outcome(o, &input.state, input.insn)?,
                None => "-".into(),
            };
            let fields = [input.id(), plain, masked, accesses(&r.accesses)];
            out.push_str(&fields.join("|"));
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`, the results of `inputs`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Inputs`] for another class or lines that aren't
    /// one for each input in their order, [`FormatError::Line`] for a line that isn't a result.
    pub fn parse(text: &str, inputs: &InputFile) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("results", 'R', lines.next().unwrap_or_default(), 2)?;
        same_class(fields[0], inputs)?;
        let mut results = Vec::with_capacity(inputs.inputs.len());
        for (n, input, rest) in per_input(lines, inputs)? {
            let line = |e: String| FormatError::Line(n, e);
            let [plain, masked, traced] = rest[..] else {
                return Err(line(format!("{} fields, not 4", rest.len() + 1)));
            };
            let unmasked = input.state.with_masks((0, 0));
            results.push(Recorded {
                id: input.id(),
                plain: parse_outcome(plain, &unmasked, input.insn).map_err(line)?,
                masked: match masked {
                    "-" => None,
                    o => Some(parse_outcome(o, &input.state, input.insn).map_err(line)?),
                },
                accesses: parse_accesses(traced).map_err(line)?,
            });
        }
        Ok(Self {
            class: fields[0].into(),
            oracle: fields[1].into(),
            results,
        })
    }
}

/// Why a case has no expected outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// The oracles disagree and no rule of DDI0553 decides.
    Disagree,
    /// UNPREDICTABLE: SP's bits 1:0 set, or a load of the pc from an address that isn't a multiple of 4.
    Unpredictable,
    /// A fault of the memory map, or an access outside the regions.
    Platform,
    /// The oracles agree on an outcome that isn't DDI0553's.
    Unexpected,
}

impl Reason {
    /// Every reason.
    pub const ALL: [Self; 4] = [
        Self::Disagree,
        Self::Unpredictable,
        Self::Platform,
        Self::Unexpected,
    ];

    /// Its name in the files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Disagree => "disagree",
            Self::Unpredictable => "unpredictable",
            Self::Platform => "platform",
            Self::Unexpected => "unexpected",
        }
    }
}

/// An outcome a rule of DDI0553 set where the oracles disagree: the rule, and each other oracle's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruled {
    /// `<instruction> <encoding>: <reason>`, with DDI0553's section.
    pub rule: String,
    /// The outcome of each oracle that doesn't give the rule's.
    pub others: BTreeMap<String, Outcome>,
}

/// The outcome a case is tested for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedOutcome {
    /// PRIMASK and FAULTMASK the outcome holds with.
    pub masks: (u32, u32),
    /// The outcome.
    pub outcome: Outcome,
    /// The ruling that set it, where one did.
    pub ruled: Option<Ruled>,
}

/// What a case is tested for: an outcome, or nothing, for a reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    /// The outcome.
    Outcome(ExpectedOutcome),
    /// No outcome.
    Skipped(Reason),
}

/// The expected line of one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedLine {
    /// The input's id.
    pub id: String,
    /// What it is tested for.
    pub expected: Expected,
}

/// The expected outcomes of a class's inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedFile {
    /// The class.
    pub class: String,
    /// The oracles whose results gave them.
    pub oracles: Vec<String>,
    /// A line per input, in the inputs' order.
    pub lines: Vec<ExpectedLine>,
}

impl ExpectedFile {
    /// The file's text; each outcome is written against the input's state with its masks.
    ///
    /// # Errors
    /// [`FormatError::Inputs`] where the lines aren't those of `inputs`, [`FormatError::Text`] for a text with a
    /// separator or a line break.
    pub fn to_text(&self, inputs: &InputFile) -> Result<String, FormatError> {
        same_class(&self.class, inputs)?;
        let mut out = header('E', &[&self.class, &self.oracles.join(" ")])?;
        let ids = self.lines.iter().map(|l| l.id.as_str());
        for ((_, input, _), line) in per_input(ids, inputs)?.into_iter().zip(&self.lines) {
            let mut fields = vec![input.id()];
            match &line.expected {
                Expected::Skipped(reason) => fields.push(format!("-{}", reason.name())),
                Expected::Outcome(e) => fields.extend(outcome_fields(input, e)?),
            }
            out.push_str(&fields.join("|"));
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`, the expected outcomes of `inputs`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Inputs`] for another class or lines that aren't
    /// one for each input in their order, [`FormatError::Line`] for a line that isn't an expected one.
    pub fn parse(text: &str, inputs: &InputFile) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("expected", 'E', lines.next().unwrap_or_default(), 2)?;
        same_class(fields[0], inputs)?;
        let mut out = Vec::with_capacity(inputs.inputs.len());
        for (n, input, rest) in per_input(lines, inputs)? {
            let expected = parse_expected(input, &rest).map_err(|e| FormatError::Line(n, e))?;
            out.push(ExpectedLine {
                id: input.id(),
                expected,
            });
        }
        Ok(Self {
            class: fields[0].into(),
            oracles: fields[1]
                .split(' ')
                .filter(|o| !o.is_empty())
                .map(String::from)
                .collect(),
            lines: out,
        })
    }
}

/// The fields after the id of `input`'s expected outcome `e`: its masks, its outcome, and its rule and the others'
/// outcomes, both empty where no ruling set it.
fn outcome_fields(input: &Input, e: &ExpectedOutcome) -> Result<Vec<String>, FormatError> {
    let state = input.state.with_masks(e.masks);
    let mut fields = vec![
        format!("{:x} {:x}", e.masks.0, e.masks.1),
        outcome(&e.outcome, &state, input.insn)?,
    ];
    let Some(r) = &e.ruled else {
        fields.extend([String::new(), String::new()]);
        return Ok(fields);
    };
    fields.push(plain(&r.rule)?.into());
    for (oracle, o) in &r.others {
        let o = outcome(o, &state, input.insn)?;
        fields.push(format!("{}={o}", plain(oracle)?));
    }
    Ok(fields)
}

/// What the fields after the id of `input`'s expected line hold.
fn parse_expected(input: &Input, fields: &[&str]) -> Result<Expected, String> {
    if let [skipped] = fields {
        let name = skipped.strip_prefix('-').unwrap_or_default();
        let reason = Reason::ALL.into_iter().find(|r| r.name() == name);
        return reason
            .map(Expected::Skipped)
            .ok_or_else(|| format!("{skipped:?}: no reason"));
    }
    let [masks, end, rule, others @ ..] = fields else {
        return Err(format!("{} fields, not 2 or 5 and more", fields.len() + 1));
    };
    let [primask, faultmask] = numbers::<2>(masks)?;
    let state = input.state.with_masks((primask, faultmask));
    let ruled = match (*rule, others) {
        ("", [""]) => None,
        ("", _) | (_, [] | [""]) => return Err("a rule needs the others' outcomes".into()),
        (rule, others) => Some(Ruled {
            rule: rule.into(),
            others: oracle_outcomes(others, &state, input.insn)?,
        }),
    };
    Ok(Expected::Outcome(ExpectedOutcome {
        masks: (primask, faultmask),
        outcome: parse_outcome(end, &state, input.insn)?,
        ruled,
    }))
}

/// The outcomes of fields `<oracle>=<outcome>`, each of `insn` from `state`.
fn oracle_outcomes(
    fields: &[&str],
    state: &State,
    insn: Insn,
) -> Result<BTreeMap<String, Outcome>, String> {
    let mut out = BTreeMap::new();
    for field in fields {
        let (oracle, o) = field
            .split_once('=')
            .ok_or_else(|| format!("{field:?}: no oracle"))?;
        if out
            .insert(oracle.to_owned(), parse_outcome(o, state, insn)?)
            .is_some()
        {
            return Err(format!("{oracle} twice"));
        }
    }
    Ok(out)
}

/// The disagreements of a class: the cases whose expected line is `-disagree` or ruled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisagreementFile {
    /// The class.
    pub class: String,
    /// Per case, in the inputs' order, its id and each oracle's outcome with PRIMASK and FAULTMASK 0.
    pub lines: Vec<(String, BTreeMap<String, Outcome>)>,
}

impl DisagreementFile {
    /// The file's text.
    ///
    /// # Errors
    /// [`FormatError::Inputs`] for an id no input has, [`FormatError::Text`] for a text with a separator or a line
    /// break.
    pub fn to_text(&self, inputs: &InputFile) -> Result<String, FormatError> {
        same_class(&self.class, inputs)?;
        let mut out = header('D', &[&self.class])?;
        for (id, outcomes) in &self.lines {
            let input = inputs
                .find(id)
                .ok_or_else(|| FormatError::Inputs(format!("{id:?}: no input")))?;
            let state = input.state.with_masks((0, 0));
            let mut fields = vec![input.id()];
            for (oracle, o) in outcomes {
                fields.push(format!(
                    "{}={}",
                    plain(oracle)?,
                    outcome(o, &state, input.insn)?
                ));
            }
            out.push_str(&fields.join("|"));
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`, the disagreements of some of `inputs`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Inputs`] for another class,
    /// [`FormatError::Line`] for a line that isn't a disagreement or whose id no input has.
    pub fn parse(text: &str, inputs: &InputFile) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("disagreements", 'D', lines.next().unwrap_or_default(), 1)?;
        same_class(fields[0], inputs)?;
        let mut out = Vec::new();
        for (n, line) in (2..).zip(lines) {
            let bad = |e: String| FormatError::Line(n, e);
            let (id, rest) = line
                .split_once('|')
                .ok_or_else(|| bad("no outcomes".into()))?;
            let input = inputs
                .find(id)
                .ok_or_else(|| bad(format!("{id:?}: no input")))?;
            let state = input.state.with_masks((0, 0));
            let fields: Vec<&str> = rest.split('|').collect();
            out.push((
                id.to_owned(),
                oracle_outcomes(&fields, &state, input.insn).map_err(bad)?,
            ));
        }
        Ok(Self {
            class: fields[0].into(),
            lines: out,
        })
    }
}

#[cfg(test)]
mod tests;
