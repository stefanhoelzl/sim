//! Architectural state exchanged with instruction oracles and stored in L1 vectors.

use serde::{Deserialize, Serialize};

/// xPSR.T (EPSR Thumb bit).
pub const XPSR_T: u32 = 1 << 24;
/// xPSR.Q.
pub const XPSR_Q: u32 = 1 << 27;
/// xPSR N, Z, C, V.
pub const XPSR_NZCV: u32 = 0xF000_0000;
/// xPSR.GE[3:0].
pub const XPSR_GE: u32 = 0xF << 16;

/// Places an 8-bit ITSTATE value into its xPSR bit positions: IT[1:0] at bits 26:25, IT[7:2] at bits 15:10.
#[must_use]
pub fn it_to_xpsr(it: u8) -> u32 {
    let it = u32::from(it);
    ((it & 0b11) << 25) | ((it >> 2) << 10)
}

/// A contiguous block of guest memory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemBlock {
    /// Start address.
    pub addr: u32,
    /// Bytes from `addr` upwards (hex string in JSON).
    #[serde(with = "hex_bytes")]
    pub data: Vec<u8>,
}

impl MemBlock {
    /// Address one past the last byte (64-bit so that blocks ending at 4 GiB are representable).
    #[must_use]
    pub fn end(&self) -> u64 {
        u64::from(self.addr) + self.data.len() as u64
    }

    /// True if `[addr, addr + len)` lies inside this block.
    #[must_use]
    pub fn contains(&self, addr: u32, len: u32) -> bool {
        addr >= self.addr && u64::from(addr) + u64::from(len) <= self.end()
    }
}

/// The local exclusive monitor is in the Exclusive Access state for this address and access size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusive {
    /// Address of the preceding load-exclusive.
    pub addr: u32,
    /// Size of the preceding load-exclusive in bytes (1, 2 or 4).
    pub size: u8,
}

/// CPACR with CP10 and CP11 at full access (format 2 default when a vector has FP state).
pub const CPACR_FULL: u32 = 0x00F0_0000;

/// The floating-point register file: S0-S31 and FPSCR (format 2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FpState {
    /// S0-S31 as raw bit patterns (`D<n>` = `S<2n>` low, `S<2n+1>` high).
    pub s: [u32; 32],
    /// FPSCR.
    pub fpscr: u32,
}

/// Context registers a format 2 vector may set; an absent field takes the default of [`Context`]. Any other field
/// (e.g. `ccr_stkofhfnmign`, design FP-2) is rejected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixedContext {
    /// CPACR (CP10/CP11 bits matter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpacr: Option<u32>,
    /// FPDSCR (the default FPSCR of a new FP context).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fpdscr: Option<u32>,
    /// An active FP context: CONTROL.FPCA, and in Secure state CONTROL.SFPA, set (true) or both clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_fpca: Option<bool>,
    /// MSPLIM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msplim: Option<u32>,
    /// PSPLIM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub psplim: Option<u32>,
}

/// The context registers of an oracle run, resolved from a snapshot ([`CpuSnapshot::context`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Context {
    /// CPACR.
    pub cpacr: u32,
    /// FPDSCR.
    pub fpdscr: u32,
    /// An active FP context (CONTROL.FPCA and, in Secure state, SFPA).
    pub control_fpca: bool,
    /// MSPLIM.
    pub msplim: u32,
    /// PSPLIM.
    pub psplim: u32,
}

impl Context {
    /// The context after reset: every field zero or clear (format 1's fixed context).
    pub const RESET: Self = Self {
        cpacr: 0,
        fpdscr: 0,
        control_fpca: false,
        msplim: 0,
        psplim: 0,
    };
}

/// Processor state before a single instruction.
///
/// Fixed context (not stored): Secure, Thread mode, privileged,
/// MSP selected, CCR at reset values (`UNALIGN_TRP` = `DIV_0_TRP` = 0). Without `fp` and `fixed` (format 1)
/// there is no FP context and the context registers hold their reset values; see [`CpuSnapshot::context`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuSnapshot {
    /// r0-r15; r15 is the address of the instruction.
    pub regs: [u32; 16],
    /// xPSR (APSR flags, GE, ITSTATE, T; IPSR is 0).
    pub xpsr: u32,
    /// Memory contents the instruction may read or write; other memory is zero and not part of the vector.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mem: Vec<MemBlock>,
    /// Exclusive monitor state; `None` = Open Access.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclusive: Option<Exclusive>,
    /// FP registers (format 2); `None` = the instruction does not use FP state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fp: Option<FpState>,
    /// Context registers (format 2); absent fields take the defaults of [`CpuSnapshot::context`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<FixedContext>,
}

impl CpuSnapshot {
    /// The context registers to establish: `fixed` fields, else the defaults. A snapshot with FP state
    /// defaults to CPACR = [`CPACR_FULL`] and CONTROL.FPCA = 1 (so that FP instructions run on the given
    /// registers and not on FPDSCR); without FP state the defaults are the reset values.
    #[must_use]
    pub fn context(&self) -> Context {
        let fixed = self.fixed.clone().unwrap_or_default();
        let fp = self.fp.is_some();
        Context {
            cpacr: fixed.cpacr.unwrap_or(if fp { CPACR_FULL } else { 0 }),
            fpdscr: fixed.fpdscr.unwrap_or(0),
            control_fpca: fixed.control_fpca.unwrap_or(fp),
            msplim: fixed.msplim.unwrap_or(0),
            psplim: fixed.psplim.unwrap_or(0),
        }
    }
}

/// State after an instruction that completed without an exception.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalState {
    /// r0-r15; r15 is the address of the next instruction.
    pub regs: [u32; 16],
    /// xPSR after the instruction.
    pub xpsr: u32,
    /// Bytes inside the initial memory blocks whose value changed (runs of changed bytes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub writes: Vec<MemBlock>,
    /// FP registers after the instruction (format 2); present exactly when the initial state had `fp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fp: Option<FpState>,
}

/// Exception raised by the instruction itself, normalized across oracles.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exception {
    /// Usage fault UNDEFINSTR.
    UndefInstr,
    /// Usage fault INVSTATE.
    InvState,
    /// Usage fault INVPC.
    InvPc,
    /// Usage fault NOCP.
    NoCp,
    /// Usage fault UNALIGNED.
    Unaligned,
    /// Usage fault DIVBYZERO.
    DivByZero,
    /// Usage fault STKOF.
    StackOverflow,
    /// Bus fault.
    BusFault,
    /// Memory management fault.
    MemManage,
    /// Secure fault.
    SecureFault,
    /// Supervisor call.
    Svc,
    /// Breakpoint / debug event.
    Bkpt,
    /// Anything else, with the oracle's raw description.
    Other(String),
}

impl Exception {
    /// The name in the vector files (the serde form), for consumers that classify their own faults by name.
    #[must_use]
    pub fn kind(&self) -> &str {
        match self {
            Self::UndefInstr => "undef_instr",
            Self::InvState => "inv_state",
            Self::InvPc => "inv_pc",
            Self::NoCp => "no_cp",
            Self::Unaligned => "unaligned",
            Self::DivByZero => "div_by_zero",
            Self::StackOverflow => "stack_overflow",
            Self::BusFault => "bus_fault",
            Self::MemManage => "mem_manage",
            Self::SecureFault => "secure_fault",
            Self::Svc => "svc",
            Self::Bkpt => "bkpt",
            Self::Other(raw) => raw,
        }
    }
}

/// Result of single-stepping one instruction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The instruction completed.
    Final(Box<FinalState>),
    /// The instruction raised an exception (state after exception entry is not compared).
    Exception(Exception),
}

/// Runs of bytes that differ between the initial blocks and the same blocks after the instruction.
/// `after` must have the same layout as `before` (same addresses and lengths).
#[must_use]
pub fn changed_runs(before: &[MemBlock], after: &[MemBlock]) -> Vec<MemBlock> {
    let mut out = Vec::new();
    for (b, a) in before.iter().zip(after) {
        let mut run: Option<MemBlock> = None;
        for (i, (old, new)) in b.data.iter().zip(&a.data).enumerate() {
            if old == new {
                out.extend(run.take());
                continue;
            }
            let addr = b.addr.wrapping_add(u32::try_from(i).unwrap_or(u32::MAX));
            run.get_or_insert_with(|| MemBlock {
                addr,
                data: Vec::new(),
            })
            .data
            .push(*new);
        }
        out.extend(run);
    }
    out
}

/// Lower-case hex encoding of a byte string.
#[must_use]
pub fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Decodes a hex string (even length, no separators).
///
/// # Errors
/// On odd length or a non-hex digit.
pub fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err(format!("odd-length hex string {text:?}"));
    }
    (0..text.len())
        .step_by(2)
        .map(|i| {
            text.get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| format!("bad hex string {text:?}"))
        })
        .collect()
}

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::to_hex(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        super::from_hex(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn itstate_lands_in_its_xpsr_bits() {
        assert_eq!(it_to_xpsr(0), 0);
        assert_eq!(it_to_xpsr(0b11), 0b11 << 25);
        assert_eq!(it_to_xpsr(0b1111_1100), 0b11_1111 << 10);
        assert_eq!(it_to_xpsr(0b1010_0110), (0b10 << 25) | (0b10_1001 << 10));
    }

    #[test]
    fn changed_runs_reports_only_differences() {
        let before = vec![MemBlock {
            addr: 0x100,
            data: vec![1, 2, 3, 4, 5],
        }];
        let after = vec![MemBlock {
            addr: 0x100,
            data: vec![1, 9, 9, 4, 7],
        }];
        assert_eq!(
            changed_runs(&before, &after),
            vec![
                MemBlock {
                    addr: 0x101,
                    data: vec![9, 9]
                },
                MemBlock {
                    addr: 0x104,
                    data: vec![7]
                }
            ]
        );
        assert_eq!(changed_runs(&before, &before), []);
    }

    #[test]
    fn kind_is_the_serde_name() {
        let all = [
            Exception::UndefInstr,
            Exception::InvState,
            Exception::InvPc,
            Exception::NoCp,
            Exception::Unaligned,
            Exception::DivByZero,
            Exception::StackOverflow,
            Exception::BusFault,
            Exception::MemManage,
            Exception::SecureFault,
            Exception::Svc,
            Exception::Bkpt,
        ];
        for e in all {
            let json = serde_json::to_string(&e).unwrap();
            assert_eq!(json, format!("\"{}\"", e.kind()));
        }
        assert_eq!(Exception::Other("x".into()).kind(), "x");
    }

    #[test]
    fn block_bounds() {
        let b = MemBlock {
            addr: 0xFFFF_FFFC,
            data: vec![0; 4],
        };
        assert_eq!(b.end(), 0x1_0000_0000);
        assert!(b.contains(0xFFFF_FFFC, 4));
        assert!(!b.contains(0xFFFF_FFFD, 4));
        assert!(!b.contains(0xFFFF_FFF0, 1));
    }

    #[test]
    fn hex_round_trip_and_errors() {
        assert_eq!(to_hex(&[0x0a, 0xff]), "0aff");
        assert_eq!(from_hex("0aff"), Ok(vec![0x0a, 0xff]));
        assert!(from_hex("abc").is_err());
        assert!(from_hex("zz").is_err());
        assert!(from_hex("é1").is_err());
    }

    fn plain_snapshot() -> CpuSnapshot {
        CpuSnapshot {
            regs: [0; 16],
            xpsr: XPSR_T,
            mem: vec![],
            exclusive: None,
            fp: None,
            fixed: None,
        }
    }

    fn fp_state() -> FpState {
        let mut s = [0; 32];
        s[1] = 0x7FC0_0001;
        s[31] = 0x8000_0000;
        FpState {
            s,
            fpscr: 0x0310_0000,
        }
    }

    #[test]
    fn context_defaults_without_fp_are_the_reset_values() {
        assert_eq!(plain_snapshot().context(), Context::RESET);
        let only_limit = CpuSnapshot {
            fixed: Some(FixedContext {
                msplim: Some(0x1000),
                ..FixedContext::default()
            }),
            ..plain_snapshot()
        };
        let want = Context {
            msplim: 0x1000,
            ..Context::RESET
        };
        assert_eq!(only_limit.context(), want);
    }

    #[test]
    fn context_defaults_with_fp_enable_the_fpu() {
        let snap = CpuSnapshot {
            fp: Some(fp_state()),
            ..plain_snapshot()
        };
        let want = Context {
            cpacr: CPACR_FULL,
            control_fpca: true,
            ..Context::RESET
        };
        assert_eq!(snap.context(), want);
    }

    #[test]
    fn a_fixed_context_with_an_unknown_field_is_rejected() {
        let text = r#"{"msplim":4096,"ccr_stkofhfnmign":true}"#;
        let err = serde_json::from_str::<FixedContext>(text).unwrap_err();
        assert!(err.to_string().contains("ccr_stkofhfnmign"), "{err}");
        assert!(serde_json::from_str::<FixedContext>(r#"{"msplim":4096}"#).is_ok());
    }

    #[test]
    fn fixed_fields_override_every_default() {
        let fixed = FixedContext {
            cpacr: Some(0),
            fpdscr: Some(0x0400_0000),
            control_fpca: Some(false),
            msplim: Some(0x2000),
            psplim: Some(0x3000),
        };
        let snap = CpuSnapshot {
            fp: Some(fp_state()),
            fixed: Some(fixed),
            ..plain_snapshot()
        };
        let want = Context {
            cpacr: 0,
            fpdscr: 0x0400_0000,
            control_fpca: false,
            msplim: 0x2000,
            psplim: 0x3000,
        };
        assert_eq!(snap.context(), want);
    }

    #[test]
    fn fp_and_fixed_serde_round_trip() {
        let snap = CpuSnapshot {
            fp: Some(fp_state()),
            fixed: Some(FixedContext {
                cpacr: Some(0),
                control_fpca: Some(false),
                ..FixedContext::default()
            }),
            ..plain_snapshot()
        };
        let text = serde_json::to_string(&snap).unwrap();
        assert!(text.contains(r#""fixed":{"cpacr":0,"control_fpca":false}"#));
        assert!(text.contains(r#""fpscr":51380224"#));
        assert_eq!(serde_json::from_str::<CpuSnapshot>(&text).unwrap(), snap);
        let fin = FinalState {
            regs: [0; 16],
            xpsr: XPSR_T,
            writes: vec![],
            fp: Some(fp_state()),
        };
        let text = serde_json::to_string(&fin).unwrap();
        assert_eq!(serde_json::from_str::<FinalState>(&text).unwrap(), fin);
        let bare = serde_json::to_string(&plain_snapshot()).unwrap();
        assert!(!bare.contains("fp") && !bare.contains("fixed"));
        let short_array = r#"{"s":[0],"fpscr":0}"#;
        assert!(serde_json::from_str::<FpState>(short_array).is_err());
    }

    #[test]
    fn serde_shapes() {
        let snap = CpuSnapshot {
            regs: [0; 16],
            xpsr: XPSR_T,
            mem: vec![MemBlock {
                addr: 4,
                data: vec![0xab],
            }],
            exclusive: Some(Exclusive { addr: 4, size: 4 }),
            fp: None,
            fixed: None,
        };
        let text = serde_json::to_string(&snap).unwrap();
        assert!(text.contains(r#""data":"ab""#));
        assert_eq!(serde_json::from_str::<CpuSnapshot>(&text).unwrap(), snap);
        let plain = serde_json::to_string(&CpuSnapshot {
            mem: vec![],
            exclusive: None,
            ..snap
        })
        .unwrap();
        assert!(!plain.contains("mem") && !plain.contains("exclusive"));
        let o = Outcome::Exception(Exception::UndefInstr);
        assert_eq!(
            serde_json::to_string(&o).unwrap(),
            r#"{"exception":"undef_instr"}"#
        );
        assert!(serde_json::from_str::<MemBlock>(r#"{"addr":1,"data":"x"}"#).is_err());
        assert!(serde_json::from_str::<MemBlock>(r#"{"addr":1,"data":5}"#).is_err());
    }
}
