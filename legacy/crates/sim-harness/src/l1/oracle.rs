//! Oracle port: an instruction oracle single-steps one instruction from a given snapshot.

use super::state::{Context, CpuSnapshot, Exclusive, Outcome};

/// Memory layout shared by all oracles (inside the Secure alias of the AN505 SSRAM, `0x1000_0000..0x1040_0000`).
pub mod layout {
    /// Start of the memory every oracle provides.
    pub const RAM_BASE: u32 = 0x1000_0000;
    /// Size of the memory every oracle provides.
    pub const RAM_SIZE: u32 = 0x40_0000;
    /// Vector table (QEMU: Secure VTOR reset value).
    pub(crate) const VECTOR_TABLE: u32 = 0x1000_0000;
    /// Exception handlers (`b .` loops), one halfword pair per vector.
    pub const HANDLERS: u32 = 0x1000_0400;
    /// Where the oracles execute the exclusive-monitor prelude instruction.
    pub const PRELUDE: u32 = 0x1000_8000;
    /// Code window: the instruction under test is placed in here.
    pub const CODE: u32 = 0x1010_0000;
    /// Size of the code window.
    pub(crate) const CODE_SIZE: u32 = 0x2_0000;
    /// Data window used for base registers of loads and stores.
    pub const DATA: u32 = 0x1020_0000;
    /// Size of the data window.
    pub(crate) const DATA_SIZE: u32 = 0x1_0000;
    /// Stack window (SP points into it).
    pub(crate) const STACK: u32 = 0x1030_0000;
    /// Size of the stack window.
    pub(crate) const STACK_SIZE: u32 = 0x1000;
    /// Initial MSP after reset (top of the stack window).
    pub const STACK_TOP: u32 = STACK + STACK_SIZE;
}

/// One memory access observed by an oracle that can trace accesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// Address.
    pub addr: u32,
    /// Size in bytes.
    pub size: u32,
    /// True for writes.
    pub write: bool,
}

/// Host-side oracle failure (the guest's faults are [`Outcome::Exception`], never errors).
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum OracleError {
    /// I/O with an external oracle process failed.
    #[error("oracle I/O: {0}")]
    Io(String),
    /// The oracle answered something unexpected.
    #[error("oracle protocol: {0}")]
    Protocol(String),
    /// The emulator engine reported an error.
    #[error("oracle engine: {0}")]
    Engine(String),
}

impl From<std::io::Error> for OracleError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// An instruction-semantics oracle (Unicorn, QEMU, later hardware captures).
pub trait InstrOracle {
    /// Short name used in reports ("unicorn", "qemu").
    fn name(&self) -> &str;

    /// Executes exactly one instruction (`insn`, 2 or 4 bytes, placed at `init.regs[15]`) from `init`.
    ///
    /// # Errors
    /// Host-side failures only.
    fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError>;

    /// Memory accesses of the last [`InstrOracle::step`], if this oracle can trace them.
    fn accesses(&self) -> Option<&[Access]> {
        None
    }

    /// Whether this oracle can establish `init` (its FP context registers) and so answers what the hardware
    /// would. The generator compares an oracle on a snapshot only if it does, and a vector file lists the
    /// oracles that took part in all of its vectors. The default: every snapshot.
    fn supports(&self, _init: &CpuSnapshot) -> bool {
        true
    }
}

/// The instruction an oracle executes at [`layout::PRELUDE`] (with r0 = address) to establish the exclusive
/// monitor state: CLREX for Open Access, else `LDREX/LDREXB/LDREXH r0, [r0]`.
#[must_use]
pub fn prelude_insn(exclusive: Option<Exclusive>) -> [u8; 4] {
    let (hw1, hw2): (u16, u16) = match exclusive.map(|e| e.size) {
        None => (0xF3BF, 0x8F2F),
        Some(1) => (0xE8D0, 0x0F4F),
        Some(2) => (0xE8D0, 0x0F5F),
        Some(_) => (0xE850, 0x0F00),
    };
    let [a, b] = hw1.to_le_bytes();
    let [c, d] = hw2.to_le_bytes();
    [a, b, c, d]
}

/// `MSR CONTROL, r0`, `MSR MSPLIM, r0` and `MSR PSPLIM, r0` (`SYSm` 20, 10 and 11), the instructions that
/// establish the context registers of a snapshot. An `MSR` is used instead of a debugger register write because
/// it also refreshes the translation flags (FPCA, stack-limit checking) that QEMU-based oracles cache.
const MSR_CONTROL: [u8; 4] = [0x80, 0xF3, 0x14, 0x88];
const MSR_MSPLIM: [u8; 4] = [0x80, 0xF3, 0x0A, 0x88];
const MSR_PSPLIM: [u8; 4] = [0x80, 0xF3, 0x0B, 0x88];

/// The setup instructions for `want`, each with its name and the value r0 must hold when it runs.
///
/// CONTROL
/// (MSP selected, privileged; an active FP context is FPCA and, in Secure state, SFPA both set: QEMU creates a
/// new FP context before an FP instruction otherwise), MSPLIM and PSPLIM.
#[must_use]
pub fn msr_setup(want: &Context) -> [(&'static str, [u8; 4], u32); 3] {
    [
        (
            "CONTROL",
            MSR_CONTROL,
            if want.control_fpca { 0xC } else { 0 },
        ),
        ("MSPLIM", MSR_MSPLIM, want.msplim),
        ("PSPLIM", MSR_PSPLIM, want.psplim),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msr_setup_carries_the_context_values() {
        let want = Context {
            control_fpca: true,
            msplim: 0x2000_0000,
            psplim: 0x1000_0000,
            ..Context::RESET
        };
        let [control, msplim, psplim] = msr_setup(&want);
        assert_eq!(control, ("CONTROL", [0x80, 0xF3, 0x14, 0x88], 0xC));
        assert_eq!(msplim, ("MSPLIM", [0x80, 0xF3, 0x0A, 0x88], 0x2000_0000));
        assert_eq!(psplim, ("PSPLIM", [0x80, 0xF3, 0x0B, 0x88], 0x1000_0000));
        assert_eq!(msr_setup(&Context::RESET)[0].2, 0);
    }

    struct Null;
    impl InstrOracle for Null {
        fn name(&self) -> &'static str {
            "null"
        }
        fn step(&mut self, _: &CpuSnapshot, _: &[u8]) -> Result<Outcome, OracleError> {
            Err(OracleError::Engine("none".into()))
        }
    }

    #[test]
    fn prelude_encodings() {
        assert_eq!(prelude_insn(None), [0xbf, 0xf3, 0x2f, 0x8f]);
        assert_eq!(
            prelude_insn(Some(Exclusive { addr: 0, size: 4 })),
            [0x50, 0xe8, 0x00, 0x0f]
        );
        assert_eq!(
            prelude_insn(Some(Exclusive { addr: 0, size: 2 })),
            [0xd0, 0xe8, 0x5f, 0x0f]
        );
        assert_eq!(
            prelude_insn(Some(Exclusive { addr: 0, size: 1 })),
            [0xd0, 0xe8, 0x4f, 0x0f]
        );
    }

    #[test]
    fn default_accesses_and_errors() {
        let mut n = Null;
        assert_eq!(n.name(), "null");
        assert!(n.accesses().is_none());
        let reset = CpuSnapshot {
            regs: [0; 16],
            xpsr: 0,
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        };
        assert!(n.supports(&reset));
        assert_eq!(
            n.step(&reset, &[0, 0]).unwrap_err().to_string(),
            "oracle engine: none"
        );
        let io: OracleError = std::io::Error::other("boom").into();
        assert_eq!(io, OracleError::Io("boom".into()));
    }
}
