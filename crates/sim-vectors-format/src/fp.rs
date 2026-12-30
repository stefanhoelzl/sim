//! The FP state of a case of an FP class: what it starts from ([`Fp`]) and what its run leaves ([`FpEnd`]), in `core`,
//! which the board's runner reads too.

/// The FP state a case starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fp {
    /// S0 to S31.
    pub s: [u32; 32],
    /// FPSCR.
    pub fpscr: u32,
    /// FPDSCR, from which a new FP context takes FPSCR.
    pub fpdscr: u32,
    /// CPACR.CP10, which CP11 equals: 0 off, 1 on for privileged code alone, 3 on.
    pub cp10: u32,
    /// CONTROL.FPCA: 1 where an FP context is active.
    pub fpca: u32,
}

/// The FP state a run leaves, also one that raises an exception, as its handler finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FpEnd {
    /// S0 to S31.
    pub s: [u32; 32],
    /// FPSCR.
    pub fpscr: u32,
    /// CONTROL.FPCA, of an exception before its entry clears it.
    pub fpca: u32,
}

impl From<Fp> for FpEnd {
    /// The end of a run that changes nothing.
    fn from(fp: Fp) -> Self {
        Self {
            s: fp.s,
            fpscr: fp.fpscr,
            fpca: fp.fpca,
        }
    }
}

/// The bits of FPSCR: N, Z, C, V, AHP, DN, FZ, `RMode`, and the cumulative ones [DDI0553 rB.z §D1.2.103].
pub const FPSCR_BITS: u32 = 0xF7C0_009F;
/// The bits of FPDSCR: AHP, DN, FZ, and `RMode` [DDI0553 rB.z §D1.2.102].
pub const FPDSCR_BITS: u32 = 0x07C0_0000;

/// The S registers a row sets nothing of, S0 to S31.
///
/// Their bytes go on where those of the core registers' markers end, by the same rule (steps of 53 modulo 256, without 0,
/// 1, 0x7F, 0x80, 0xFF, and those of low nibble 6), so that no two bytes of all the registers are equal and each byte a
/// store writes changes one of the memory's.
pub const FP_MARKERS: [u32; 32] = fp_markers();

/// The bytes of the rule, those of R0 to R14's 15 markers left out.
pub(crate) const fn fp_markers() -> [u32; 32] {
    let mut out = [0; 32];
    let (mut byte, mut kept) = (5u8, 0);
    while kept < 4 * (15 + 32) {
        if !matches!(byte, 0 | 1 | 0x7F | 0x80 | 0xFF) && byte & 0xF != 6 {
            if kept >= 60 {
                let k = kept - 60;
                out[k / 4] |= (byte as u32) << (8 * (k % 4));
            }
            kept += 1;
        }
        byte = byte.wrapping_add(53);
    }
    out
}

/// The default FP state of an FP class's line: the [`FP_MARKERS`], CP10 on, and a context active; the rest 0.
pub const FP_DEFAULT: Fp = Fp {
    s: FP_MARKERS,
    fpscr: 0,
    fpdscr: 0,
    cp10: 3,
    fpca: 1,
};
