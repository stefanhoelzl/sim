//! The three files: the inputs (`I`), the board's results (`R`), and the expected outcomes (`E`). A header line, then
//! one line per case; `<id>` is `<encoding> <row>`, unique per class.
//!
//! ```text
//!  I|<class>|<isa>         enc=<encoding>,i=<row>,insn=<insn>[,<key>=<value>]... (the fields not at their default)
//!  I|<class>|<isa>+fp      the same of an FP class, with the FP keys after them
//!  R|<class>|stm32u575     <id>|<hash>|<outcome, masks 0>|<outcome, the case's masks, or ->
//!  E|<class>|stm32u575     <id>|<primask faultmask>|<outcome>
//! ```
//!
//! A results line carries the hash of its input's filled state ([`Input::hash`]): a line whose id or hash no input has
//! is stale, and `record` steps that input again.

use alloc::borrow::ToOwned;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::line::{input_line, parse_fp_input, parse_input};
use super::text::{header, header_fields, numbers, outcome, parse_outcome};
use super::{Block, FormatError, ISA, ISA_FP, Insn, Outcome, State};
use crate::{Pattern, regions};

/// The oracle of every result and expected outcome: the STM32U575 of the NUCLEO-U575ZI-Q.
pub const ORACLE: &str = "stm32u575";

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
    /// The file's text, an FP class's where its cases have an FP state.
    ///
    /// # Errors
    /// [`FormatError::Text`] for a class, an encoding, or a row with a separator or a line break;
    /// [`FormatError::Inputs`] where some cases have an FP state and some haven't.
    pub fn to_text(&self) -> Result<String, FormatError> {
        let fp = self.inputs.iter().filter(|i| i.state.fp.is_some()).count();
        let isa = match fp {
            0 => ISA,
            n if n == self.inputs.len() => ISA_FP,
            n => {
                return Err(FormatError::Inputs(format!(
                    "{n} of {} inputs with an FP state",
                    self.inputs.len()
                )));
            }
        };
        let mut out = header('I', &[&self.class, isa])?;
        for i in &self.inputs {
            out.push_str(&input_line(i)?);
            out.push('\n');
        }
        Ok(out)
    }

    /// The file of `text`.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Line`] for a line that isn't an input (an unknown,
    /// repeated, or out-of-order key, `r13` among them, which the reader derives, or a limit not a multiple of 8), or
    /// whose id another line has.
    pub fn parse(text: &str) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("inputs", 'I', lines.next().unwrap_or_default(), 2)?;
        let fp = fields[1] == ISA_FP;
        if !fp && fields[1] != ISA {
            return Err(FormatError::Header(
                "inputs",
                text.lines().next().unwrap_or_default().into(),
            ));
        }
        let read = if fp { parse_fp_input } else { parse_input };
        let mut inputs: Vec<Input> = Vec::new();
        let mut ids = BTreeSet::new();
        for (n, line) in (2..).zip(lines) {
            let input = read(line).map_err(|e| FormatError::Line(n, e))?;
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

/// The board's result of one input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// The input's id.
    pub id: String,
    /// The hash of the input's filled state when it was recorded.
    pub hash: u64,
    /// The outcome with PRIMASK and FAULTMASK 0.
    pub plain: Outcome,
    /// The outcome with the case's own, where they aren't both 0 and the first run completed.
    pub masked: Option<Outcome>,
}

/// The board's results of a class's inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultFile {
    /// The class.
    pub class: String,
    /// The results, one per input at most.
    pub results: Vec<Recorded>,
}

impl ResultFile {
    /// The file's text: a line per result in the inputs' order, each outcome written against the state its run started
    /// from.
    ///
    /// # Errors
    /// [`FormatError::Inputs`] for another class or a result no input has, [`FormatError::Text`] for a text with a
    /// separator or a line break.
    pub fn to_text(&self, inputs: &InputFile) -> Result<String, FormatError> {
        same_class(&self.class, inputs)?;
        let mut by: BTreeMap<&str, &Recorded> =
            self.results.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut out = header('R', &[&self.class, ORACLE])?;
        for input in &inputs.inputs {
            let Some(r) = by.remove(input.id().as_str()) else {
                continue;
            };
            let plain = outcome(&r.plain, &input.state.with_masks((0, 0)), input.insn)?;
            let masked = match &r.masked {
                Some(o) => outcome(o, &input.state, input.insn)?,
                None => "-".into(),
            };
            let fields = [input.id(), format!("{:016x}", r.hash), plain, masked];
            out.push_str(&fields.join("|"));
            out.push('\n');
        }
        if let Some(id) = by.keys().next() {
            return Err(FormatError::Inputs(format!("{id}: a result of no input")));
        }
        Ok(out)
    }

    /// The current results of `text` for `inputs`: the lines whose id an input has and whose hash is its filled state's; the
    /// others, stale, go.
    ///
    /// # Errors
    /// [`FormatError::Header`] for another first line, [`FormatError::Inputs`] for another class, [`FormatError::Line`]
    /// for a line that isn't a result or an id twice.
    pub fn parse(text: &str, inputs: &InputFile) -> Result<Self, FormatError> {
        let mut lines = text.lines();
        let fields = header_fields("results", 'R', lines.next().unwrap_or_default(), 2)?;
        same_class(fields[0], inputs)?;
        if fields[1] != ORACLE {
            return Err(FormatError::Header(
                "results",
                text.lines().next().unwrap_or_default().into(),
            ));
        }
        let by: BTreeMap<String, &Input> = inputs.inputs.iter().map(|i| (i.id(), i)).collect();
        let mut seen = BTreeSet::new();
        let mut results = Vec::new();
        for (n, line) in (2..).zip(lines) {
            let err = |e: String| FormatError::Line(n, e);
            let [id, hash, plain, masked] = line.split('|').collect::<Vec<_>>()[..] else {
                return Err(err("not 4 fields".into()));
            };
            if !seen.insert(id.to_owned()) {
                return Err(err(format!("{id} twice")));
            }
            let hash =
                u64::from_str_radix(hash, 16).map_err(|e| err(format!("hash {hash:?}: {e}")))?;
            let Some(input) = by.get(id).filter(|i| i.hash().ok() == Some(hash)) else {
                continue;
            };
            results.push(Recorded {
                id: id.to_owned(),
                hash,
                plain: parse_outcome(plain, &input.state.with_masks((0, 0)), input.insn)
                    .map_err(err)?,
                masked: match masked {
                    "-" => None,
                    o => Some(parse_outcome(o, &input.state, input.insn).map_err(err)?),
                },
            });
        }
        Ok(Self {
            class: fields[0].into(),
            results,
        })
    }
}

/// The outcome a case is tested for, with the masks it holds with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The input's id.
    pub id: String,
    /// PRIMASK and FAULTMASK the outcome holds with: the case's own where its masked run completed, else 0 0.
    pub masks: (u32, u32),
    /// The outcome.
    pub outcome: Outcome,
}

/// The expected outcomes of a class's inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpectedFile {
    /// The class.
    pub class: String,
    /// A line per input, in the inputs' order.
    pub lines: Vec<Expected>,
}

impl ExpectedFile {
    /// The file's text; each outcome is written against the input's state with its masks.
    ///
    /// # Errors
    /// [`FormatError::Inputs`] where the lines aren't one for each input in their order, [`FormatError::Text`] for a
    /// text with a separator or a line break.
    pub fn to_text(&self, inputs: &InputFile) -> Result<String, FormatError> {
        same_class(&self.class, inputs)?;
        if self.lines.len() != inputs.inputs.len() {
            return Err(FormatError::Inputs(format!(
                "{} lines, not one for each of the {} inputs",
                self.lines.len(),
                inputs.inputs.len()
            )));
        }
        let mut out = header('E', &[&self.class, ORACLE])?;
        for (line, input) in self.lines.iter().zip(&inputs.inputs) {
            if line.id != input.id() {
                return Err(FormatError::Inputs(format!(
                    "{}, not the input's {}",
                    line.id,
                    input.id()
                )));
            }
            let state = input.state.with_masks(line.masks);
            let fields = [
                input.id(),
                format!("{:x} {:x}", line.masks.0, line.masks.1),
                outcome(&line.outcome, &state, input.insn)?,
            ];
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
        if fields[1] != ORACLE {
            return Err(FormatError::Header(
                "expected",
                text.lines().next().unwrap_or_default().into(),
            ));
        }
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
            let err = |e: String| FormatError::Line(n, e);
            let [id, masks, end] = line.split('|').collect::<Vec<_>>()[..] else {
                return Err(err("not 3 fields".into()));
            };
            if id != input.id() {
                return Err(FormatError::Inputs(format!(
                    "line {n}: {id:?}, not the input's {:?}",
                    input.id()
                )));
            }
            let [primask, faultmask] = numbers::<2>(masks).map_err(err)?;
            let state = input.state.with_masks((primask, faultmask));
            out.push(Expected {
                id: id.to_owned(),
                masks: (primask, faultmask),
                outcome: parse_outcome(end, &state, input.insn).map_err(err)?,
            });
        }
        Ok(Self {
            class: fields[0].into(),
            lines: out,
        })
    }
}

#[cfg(test)]
mod tests;
