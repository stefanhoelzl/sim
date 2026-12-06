//! The second step: a class's inputs on one oracle, case by case, in one call.
//!
//! Each case runs from its input's filled state ([`crate::format::Input::filled`]) with PRIMASK and FAULTMASK 0; where
//! that completes and the case's own aren't both 0, it runs again with them. A fault with them set would lock the core
//! up, which QEMU aborts on (hw/intc/armv7m_nvic.c:665-673), and an SVC that PRIMASK masks escalates there. The
//! accesses are those of the first run, of an oracle that traces them.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::format::{Fills, Input, InputFile, Outcome, Recorded, ResultFile, State};
use crate::oracle::{Oracle, OracleError};

/// The results of `inputs` on `oracle`; a failure names its case. Ends at the next case once `stop` is set.
pub(crate) fn record(
    inputs: &InputFile,
    oracle: &mut dyn Oracle,
    stop: &AtomicBool,
) -> Result<ResultFile, OracleError> {
    let mut results = Vec::with_capacity(inputs.inputs.len());
    let mut fills = Fills::default();
    for input in &inputs.inputs {
        if stop.load(Ordering::Relaxed) {
            return Err(OracleError::Stopped);
        }
        let state = input.filled_from((0, 0), &mut fills);
        results.push(case(input, &state, oracle).map_err(|e| e.of_case(&input.id()))?);
    }
    Ok(ResultFile {
        class: inputs.class.clone(),
        oracle: oracle.name().into(),
        results,
    })
}

/// The result of `input` on `oracle` from `state`, its filled state with both masks 0: with those, then, where that
/// completed, with the case's own.
fn case(input: &Input, state: &State, oracle: &mut dyn Oracle) -> Result<Recorded, OracleError> {
    let plain = oracle.step(state, input.insn)?;
    let accesses = oracle.accesses().to_vec();
    let masked = if input.masks() != (0, 0) && matches!(plain, Outcome::Final(_)) {
        Some(oracle.step(&state.with_masks(input.masks()), input.insn)?)
    } else {
        None
    };
    Ok(Recorded {
        id: input.id(),
        plain,
        masked,
        accesses,
    })
}

#[cfg(test)]
mod tests;
