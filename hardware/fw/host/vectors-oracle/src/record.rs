//! A class on the board: the inputs without a current result (every input with `--all`), each run once with `PRIMASK` and
//! `FAULTMASK` 0 and once with its own where that completed; `--verify` runs each run twice, an unmasked one on both
//! stepping mechanisms where the routing allows the `DebugMonitor` step.
//!
//! The route of an unmasked run is the format crate's ([`route`]); a masked run is the debugger's, a BKPT's or a WFI's
//! on its own route.

use crate::Error;
use crate::board::{Batch, Board, Got, Owned, Step, outcome, record_of};
use fw_host::hardware_test::swd::Target;
use sim_vectors_format::{
    Exception, Input, InputFile, Outcome, Recorded, ResultFile, is_bkpt, is_executed_wfi, near_sp,
    route,
};
use vectors_protocol::Mode;

/// The runs of a class's record.
#[derive(Debug)]
pub struct Request<'a> {
    /// The class's inputs.
    pub inputs: &'a InputFile,
    /// Its results so far: those of a current hash stay.
    pub old: Option<&'a ResultFile>,
    /// Every input again.
    pub all: bool,
    /// Each run twice.
    pub verify: bool,
}

/// One kind of run of some inputs: their indices, their masks, and the mechanism.
struct Runs {
    idx: Vec<usize>,
    masked: bool,
}

impl<T: Target> Board<'_, T> {
    /// The runs `idx` of `inputs` on `mode` (the careful path for those in `careful`), each with its masks and its limits.
    fn runs(
        &mut self,
        inputs: &[Input],
        r: &Runs,
        mode: Mode,
        careful: &dyn Fn(usize) -> bool,
    ) -> Result<Vec<Got>, Error> {
        let records: Vec<_> = r
            .idx
            .iter()
            .map(|&j| record_of(&inputs[j], masks(&inputs[j], r.masked)))
            .collect();
        let steps: Vec<Step> = r
            .idx
            .iter()
            .map(|&j| Step {
                careful: careful(j),
                limits: (inputs[j].state.msplim, inputs[j].state.psplim),
            })
            .collect();
        let parts: Vec<_> = r.idx.iter().filter_map(|&j| inputs[j].state.fp).collect();
        self.batch_of(&Batch {
            records: &records,
            parts: &parts,
            steps: &steps,
            mode,
            options: 0,
        })
    }

    /// The unmasked or masked (`masked`) runs of `idx`: each on its route, a redo or a lost one again on the careful
    /// path; `other` the `DebugMonitor`'s runs on the debugger instead (the verify's second mechanism).
    fn round(
        &mut self,
        inputs: &[Input],
        idx: &[usize],
        masked: bool,
        other: bool,
    ) -> Result<Vec<(Outcome, bool)>, Error> {
        let mut out: Vec<Option<(Outcome, bool)>> = vec![None; idx.len()];
        for mode in [Mode::Bkpt, Mode::Monitor, Mode::Halting] {
            let pick: Vec<usize> = (0..idx.len())
                .filter(|&k| mode_of(&inputs[idx[k]], masked, other) == mode)
                .collect();
            if pick.is_empty() {
                continue;
            }
            let runs = Runs {
                idx: pick.iter().map(|&k| idx[k]).collect(),
                masked,
            };
            let got = self.runs(inputs, &runs, mode, &|j| {
                mode == Mode::Halting && near_sp(&inputs[j])
            })?;
            let mut again = Vec::new();
            for (k, g) in pick.iter().copied().zip(got) {
                match settle(&inputs[idx[k]], masked, mode, g)? {
                    Some(x) => out[k] = Some(x),
                    None => again.push(k),
                }
            }
            if again.is_empty() {
                continue;
            }
            let runs = Runs {
                idx: again.iter().map(|&k| idx[k]).collect(),
                masked,
            };
            let got = self.runs(inputs, &runs, Mode::Halting, &|_| true)?;
            for (k, g) in again.iter().copied().zip(got) {
                let id = inputs[idx[k]].id();
                out[k] = Some(
                    settle(&inputs[idx[k]], masked, Mode::Halting, g)?
                        .ok_or_else(|| Error::Case(id, "lost on the careful path".into()))?,
                );
            }
        }
        // Every run has one of the three mechanisms, so each has its outcome.
        out.into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or(Error::Board("a run without an outcome".into()))
    }

    /// Records a class: the results of `req.inputs`, the stale ones and the missing ones stepped.
    ///
    /// # Errors
    /// [`Error::Case`] with the case's id for an access outside the windows, a run that differs under `--verify`, or a
    /// run lost on the careful path; the port's and the board's errors.
    pub fn record(&mut self, req: &Request<'_>) -> Result<(ResultFile, usize), Error> {
        let inputs = &req.inputs.inputs;
        let mut keep: Vec<Option<Recorded>> = vec![None; inputs.len()];
        let old: &[Recorded] = req.old.filter(|_| !req.all).map_or(&[], |o| &o.results);
        for r in old {
            if let Some(j) = inputs.iter().position(|i| i.id() == r.id) {
                keep[j] = Some(r.clone());
            }
        }
        let todo: Vec<usize> = (0..inputs.len()).filter(|&j| keep[j].is_none()).collect();
        let plain = self.checked(inputs, &todo, false, req.verify)?;
        let masked_idx: Vec<usize> = todo
            .iter()
            .zip(&plain)
            .filter(|(j, o)| inputs[**j].masks() != (0, 0) && o.exception().is_none())
            .map(|(j, _)| *j)
            .collect();
        let masked = self.checked(inputs, &masked_idx, true, req.verify)?;
        for (n, &j) in todo.iter().enumerate() {
            let m = masked_idx
                .iter()
                .position(|&x| x == j)
                .map(|p| masked[p].clone());
            let hash = inputs[j]
                .hash()
                .map_err(|e| Error::Case(inputs[j].id(), e.to_string()))?;
            keep[j] = Some(Recorded {
                id: inputs[j].id(),
                hash,
                plain: plain[n].clone(),
                masked: m,
            });
        }
        let results = keep.into_iter().flatten().collect();
        Ok((
            ResultFile {
                class: req.inputs.class.clone(),
                results,
            },
            todo.len(),
        ))
    }

    /// The runs `idx` (masked or not), checked: no access outside the windows, and under `verify` a second run (an
    /// unmasked `DebugMonitor` run on the debugger) the same.
    fn checked(
        &mut self,
        inputs: &[Input],
        idx: &[usize],
        masked: bool,
        verify: bool,
    ) -> Result<Vec<Outcome>, Error> {
        let first = self.round(inputs, idx, masked, false)?;
        if first.iter().any(|(_, reset)| *reset) {
            self.reset_load()?;
        }
        for (k, (o, _)) in first.iter().enumerate() {
            if let Some(Exception::MemManage | Exception::BusFault) = o.exception() {
                return Err(Error::Case(
                    inputs[idx[k]].id(),
                    format!("an access outside the windows: {o:?}"),
                ));
            }
        }
        if verify {
            let second = self.round(inputs, idx, masked, true)?;
            let differ = first
                .iter()
                .zip(&second)
                .enumerate()
                .find(|(_, ((a, _), (b, _)))| a != b);
            if let Some((k, ((a, _), (b, _)))) = differ {
                return Err(Error::Case(
                    inputs[idx[k]].id(),
                    format!("the two runs differ: {a:?} / {b:?}"),
                ));
            }
        }
        Ok(first.into_iter().map(|(o, _)| o).collect())
    }
}

/// The masks of a run: the case's own, or 0 0.
fn masks(input: &Input, masked: bool) -> (u32, u32) {
    if masked { input.masks() } else { (0, 0) }
}

/// The mechanism of a run of `input`: a BKPT's or a WFI's own route; a masked run, or the second of a `DebugMonitor` run under
/// `--verify` (`other`), the debugger's; else its route.
fn mode_of(input: &Input, masked: bool, other: bool) -> Mode {
    match (route(input), masked, other) {
        (Mode::Bkpt, _, _) => Mode::Bkpt,
        (_, true, _) | (Mode::Monitor, false, true) => Mode::Halting,
        (r, _, _) => r,
    }
}

/// The outcome of a run of `input` on `mode` and whether the board resets after it (a lockup); none for a run to do
/// again on the careful path.
///
/// A sleeping core is the outcome of an executed WFI on its own route alone, and a lockup no handler recorded that of
/// a BKPT there (its masked run); a run lost on that route isn't stepped instead, since a stepped WFI retires.
///
/// # Errors
/// [`Error::Case`] with the case's id for a sleep or a lockup where neither can arise, a run lost on its own route,
/// and a fault of no known kind.
fn settle(
    input: &Input,
    masked: bool,
    mode: Mode,
    g: Got,
) -> Result<Option<(Outcome, bool)>, Error> {
    let case = |why: String| Error::Case(input.id(), why);
    let own = mode == Mode::Bkpt;
    match g {
        Got::Run(Owned::Redo, _) | Got::Lost(_) if own => Err(case("lost on its own route".into())),
        Got::Run(Owned::Redo, _) | Got::Lost(_) => Ok(None),
        Got::Run(o, seen) => outcome(input, masks(input, masked), &o, &seen)
            .map(|x| Some((x, matches!(o, Owned::Lockup(_)))))
            .map_err(case),
        Got::Lockup if own && is_bkpt(input) => {
            Ok(Some((Outcome::Exception(Exception::Lockup), true)))
        }
        Got::Sleep if own && is_executed_wfi(input) => {
            Ok(Some((Outcome::Exception(Exception::Sleep), false)))
        }
        Got::Lockup | Got::Sleep => Err(case(format!(
            "{g:?} on the {mode:?} route, where it can't arise"
        ))),
    }
}
