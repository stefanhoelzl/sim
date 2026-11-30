//! A toy oracle for the tests of the generator and the commands: it completes every instruction, the pc on by its
//! length and every other register as it was, unless the script says otherwise.

use crate::format::{Exception, Final, Insn, Outcome, State, changed_runs};
use crate::oracle::{Access, Oracle, OracleError, layout};

/// The toy.
#[derive(Debug, Default)]
pub(crate) struct Toy {
    /// Its name.
    pub(crate) name: &'static str,
    /// Whether it traces: a read of a word at the first register in the data window, or at `read_at`.
    pub(crate) traces: bool,
    /// The address it reads instead, if any.
    pub(crate) read_at: Option<u32>,
    /// Raises `Other("quirk")` where R1 is odd and N set: a disagreement with a toy without it.
    pub(crate) quirk: bool,
    /// Raises this exception for every instruction.
    pub(crate) raises: Option<Exception>,
    /// The number of the step that fails, 0 for none.
    pub(crate) fail_at: usize,
    /// R0 after every step, if set: an outcome no other toy gives.
    pub(crate) r0: Option<u32>,
    calls: usize,
    trace: Vec<Access>,
}

impl Toy {
    /// A toy named `name` that traces or not.
    pub(crate) fn new(name: &'static str, traces: bool) -> Self {
        Self {
            name,
            traces,
            ..Self::default()
        }
    }

    /// It, boxed.
    pub(crate) fn boxed(self) -> Box<dyn Oracle> {
        Box::new(self)
    }

    fn read(&self, initial: &State) -> Option<Access> {
        let data = layout::DATA..layout::DATA + layout::DATA_SIZE;
        let addr = self.read_at.or_else(|| {
            let base = initial.regs[..13].iter().find(|r| data.contains(r))?;
            Some(base & !3)
        })?;
        Some(Access {
            addr,
            size: 4,
            write: false,
        })
    }
}

impl Oracle for Toy {
    fn name(&self) -> &'static str {
        self.name
    }

    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        self.calls += 1;
        if self.calls == self.fail_at {
            return Err(OracleError::Engine("injected".into()));
        }
        self.trace = self.read(initial).into_iter().collect();
        if let Some(kind) = &self.raises {
            return Ok(Outcome::Exception(kind.clone()));
        }
        if self.quirk && initial.regs[1] & 1 == 1 && initial.xpsr & 1 << 31 != 0 {
            return Ok(Outcome::Exception(Exception::Other("quirk".into())));
        }
        let mut regs = initial.regs;
        regs[15] += insn.size();
        if let Some(r0) = self.r0 {
            regs[0] = r0;
        }
        Ok(Outcome::Final(Box::new(Final {
            regs,
            xpsr: initial.xpsr,
            msp: initial.msp,
            psp: initial.psp,
            primask: initial.primask,
            faultmask: initial.faultmask,
            basepri: initial.basepri,
            control: initial.control,
            writes: changed_runs(&initial.mem, &initial.mem),
        })))
    }

    fn accesses(&self) -> Option<&[Access]> {
        self.traces.then_some(&self.trace[..])
    }
}
