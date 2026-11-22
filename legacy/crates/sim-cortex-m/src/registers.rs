//! `CortexMRegisters`: the register block generated code reads and writes in place (`CoreModel::Registers`,
//! specs/architecture/core-machine.md "The core boundary", "The run loop") and its layout.

use std::mem::offset_of;

use serde::{Deserialize, Serialize};
use sim_isa_thumb::{StateReg, flags};
use sim_periph::State;
use sim_types::{LayoutOf, StateSlot};

use crate::core::cortex_m::Stack;
use crate::core::cortex_m::exception::lazy_fp::FpChecked;
use crate::core::cortex_m::exceptions::Mode;

/// The registers generated code reads and writes, as plain integers (any bit pattern is valid).
///
/// `APSR.N` and `APSR.Z` are words in the encoding of `sim_isa_thumb::flags` (`nf`, `zf`: the last
/// flag-setting result, N = bit 31, Z = word is 0); [`Self::xpsr`] and [`Self::set_xpsr_flags`] are the only
/// conversions. The other flags are stored one per field as 0/1 (`c`, `v`, `q`) or as their bit pattern
/// (`ge` = `APSR.GE`[3:0], `it` = `ITSTATE`[7:0]). `r[13]` is the stack pointer of the current mode and
/// `CONTROL.SPSEL`; `sp_inactive` holds the other one (crates/sim-cortex-m/spec/ref/registers-and-modes.md §6).
/// `r[15]` is the raw PC (no +4). Mask registers, `CONTROL` and the stack pointers are written only by the core
/// model (MSR/CPS are helper calls, core-machine.md), which keeps its interrupt state in step: the mask registers
/// only through `set_masks`, which writes the core's copy with them (the power-on value of the whole block aside,
/// which `take_reset` follows with `set_masks`). `excl_valid` is the
/// local exclusive monitor (core-model.md "Concepts"): set by `LDREX`, tested and cleared by `STREX`, cleared by
/// `CLREX` and by the core on exception entry and return.
#[repr(C)]
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable, Serialize, Deserialize,
)]
pub struct CortexMRegisters {
    /// R0-R15.
    pub r: [u32; 16],
    /// The stack pointer not selected by the current mode and `CONTROL.SPSEL`.
    pub sp_inactive: u32,
    /// MSPLIM (bits [2:0] RES0). Written only by `StackLimits`.
    msplim: u32,
    /// PSPLIM (bits [2:0] RES0). Written only by `StackLimits`.
    psplim: u32,
    /// The limit of the stack pointer in `r[13]`: `msplim` or `psplim` as `CONTROL.SPSEL` and the mode select
    /// (`sim_isa_thumb::StateReg::Splim`). Blocks read it for the stack limit checks. Derived state: written
    /// only by `StackLimits`, which every change of a limit or of the selected stack goes through
    /// (fp-and-stack-limit.md "Concepts").
    splim: u32,
    /// S0-S31.
    pub s: [u32; 32],
    /// FPSCR.
    pub fpscr: u32,
    /// The local exclusive monitor: 1 in Exclusive Access state (the M33's reservation granule is the whole
    /// address space, so no address is kept [100230 r1p0-08 §2.5 p.26]).
    pub excl_valid: u32,
    /// `APSR.N` as a word: bit 31 (`sim_isa_thumb::flags::n_of`).
    pub nf: u32,
    /// `APSR.Z` as a word: set when 0 (`sim_isa_thumb::flags::z_of`).
    pub zf: u32,
    /// Unused, always 0: the eleven byte fields that follow need one more byte to fill the struct's 4-byte
    /// alignment, which `Pod` requires to be explicit. Placed before them so that the layout's last slot ends
    /// the struct. Not part of a snapshot.
    #[serde(skip)]
    reserved: [u8; 1],
    /// `fp_ready` (`sim_isa_thumb::StateReg::FpReady`): 1 only when no FP instruction needs the `FpCheck`
    /// helper's work (fp-and-stack-limit.md "Concepts", "First FP instruction of a block"). Blocks read it.
    /// Derived state: the setters of the fields its condition reads clear it, and only the `FpCheck` helper sets
    /// it (`FpChecked`). Not part of a snapshot: a restored block reads 0.
    #[serde(skip)]
    fp_ready: u8,
    /// `APSR.C`.
    pub c: u8,
    /// `APSR.V`.
    pub v: u8,
    /// `APSR.Q`.
    pub q: u8,
    /// `APSR.GE`[3:0].
    pub ge: u8,
    /// `ITSTATE` (`EPSR.IT`[7:0]).
    pub it: u8,
    /// `EPSR.T`.
    pub t: u8,
    /// PRIMASK.PM. Written by the core only through `set_masks`.
    primask: u8,
    /// FAULTMASK.FM. Written by the core only through `set_masks`.
    faultmask: u8,
    /// BASEPRI[7:0]. Written by the core only through `set_masks`.
    basepri: u8,
    /// CONTROL[7:0] (nPRIV, SPSEL, FPCA). Written only by `change_control` and `reset_stacks`.
    control: u8,
}

impl Default for CortexMRegisters {
    /// Every field 0 and every flag clear; Z clear is a non-zero word, so an all-zero block would read Z = 1.
    fn default() -> Self {
        let mut r: Self = bytemuck::Zeroable::zeroed();
        r.set_xpsr_flags(0);
        r
    }
}

/// `CONTROL.nPRIV` [DDI0553 rB.z §D1.2.13 p.1480].
pub(crate) const NPRIV: u8 = 1 << 0;
/// `CONTROL.SPSEL`.
pub(crate) const SPSEL: u8 = 1 << 1;
/// `CONTROL.FPCA`.
pub(crate) const FPCA: u8 = 1 << 2;

/// PRIMASK.PM, FAULTMASK.FM and BASEPRI[7:0], the priority-boosting registers, as values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Masks {
    pub(crate) primask: bool,
    pub(crate) faultmask: bool,
    pub(crate) basepri: u8,
}

/// The core's copy of the mask registers (its cell `masks`): the read methods of the core's window
/// (`ICSR.ISRPREEMPT`) and the execution priority they compute have the core alone, not the guest registers, which
/// sit beside it for generated code (core-machine.md "Registers in place"). A copy is made only from a register
/// block: [`CortexMRegisters::masks_copy`] (the cell's build-time value, from the power-on block) and
/// [`CortexMRegisters::set_masks`], which writes the guest registers with the same values, so the copy is theirs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct MasksCopy(Masks);

impl MasksCopy {
    /// The mask registers.
    pub(crate) const fn get(self) -> Masks {
        self.0
    }
}

/// The only writer of `msplim`, `psplim` and `splim`: `splim` is always the limit of the stack in use.
struct StackLimits<'a> {
    msplim: &'a mut u32,
    psplim: &'a mut u32,
    splim: &'a mut u32,
}

impl StackLimits<'_> {
    /// `splim` := the limit of `active`.
    fn select(&mut self, active: Stack) {
        *self.splim = match active {
            Stack::Main => *self.msplim,
            Stack::Process => *self.psplim,
        };
    }

    /// Writes the limit of `which`; `active` is the stack in use.
    fn write(&mut self, which: Stack, value: u32, active: Stack) {
        match which {
            Stack::Main => *self.msplim = value,
            Stack::Process => *self.psplim = value,
        }
        self.select(active);
    }

    fn clear(&mut self) {
        (*self.msplim, *self.psplim, *self.splim) = (0, 0, 0);
    }
}

impl CortexMRegisters {
    fn stack_limits(&mut self) -> StackLimits<'_> {
        StackLimits {
            msplim: &mut self.msplim,
            psplim: &mut self.psplim,
            splim: &mut self.splim,
        }
    }

    /// The stack pointer `mode` uses with `CONTROL.SPSEL` [DDI0553 rB.z §E2.1.277 p.2036].
    pub(crate) const fn stack_of(&self, mode: Mode) -> Stack {
        if matches!(mode, Mode::Thread) && self.control & SPSEL != 0 {
            Stack::Process
        } else {
            Stack::Main
        }
    }

    pub(crate) const fn control(&self) -> u8 {
        self.control
    }

    /// PRIMASK, FAULTMASK and BASEPRI.
    pub(crate) const fn masks(&self) -> Masks {
        Masks {
            primask: self.primask != 0,
            faultmask: self.faultmask != 0,
            basepri: self.basepri,
        }
    }

    /// The core's copy of PRIMASK, FAULTMASK and BASEPRI as this block holds them.
    pub(crate) const fn masks_copy(&self) -> MasksCopy {
        MasksCopy(self.masks())
    }

    /// The core's only writer of PRIMASK, FAULTMASK and BASEPRI, apart from the power-on value of the whole block
    /// (which `take_reset` follows with this writer): writes `masks` to them and to the core's copy `copy` (its
    /// cell, written only when it changes). `LayoutOf::write` reaches the fields too, outside the core: tests use
    /// it to set up a block, and no product code writes a mask register through it.
    pub(crate) fn set_masks(&mut self, masks: Masks, copy: &mut State<MasksCopy>) {
        self.primask = u8::from(masks.primask);
        self.faultmask = u8::from(masks.faultmask);
        self.basepri = masks.basepri;
        if copy.0 != masks {
            **copy = MasksCopy(masks);
        }
    }

    pub(crate) const fn msplim(&self) -> u32 {
        self.msplim
    }

    pub(crate) const fn psplim(&self) -> u32 {
        self.psplim
    }

    #[cfg(test)]
    pub(crate) const fn splim(&self) -> u32 {
        self.splim
    }

    #[cfg(test)]
    pub(crate) const fn fp_ready(&self) -> bool {
        self.fp_ready != 0
    }

    /// Clears `fp_ready`: an input of its condition changed.
    pub(crate) fn clear_fp_ready(&mut self) {
        self.fp_ready = 0;
    }

    /// `fp_ready` := 1; only the `FpCheck` helper holds the token.
    pub(crate) fn set_fp_ready(&mut self, _: FpChecked) {
        self.fp_ready = 1;
    }

    /// The selected stack changed from `before` to `after`: swaps `r[13]` with the banked pointer and rewrites
    /// `splim`. Any change of the mode or of `CONTROL` can change the privilege or `FPCA`, so it clears
    /// `fp_ready` too.
    fn reselect(&mut self, before: Stack, after: Stack) {
        self.fp_ready = 0;
        if before != after {
            (self.r[13], self.sp_inactive) = (self.sp_inactive, self.r[13]);
            self.stack_limits().select(after);
        }
    }

    /// Sets the `CONTROL` bits in `bits` to `on` in mode `mode`.
    pub(crate) fn change_control(&mut self, mode: Mode, bits: u8, on: bool) {
        let before = self.stack_of(mode);
        if on {
            self.control |= bits;
        } else {
            self.control &= !bits;
        }
        self.reselect(before, self.stack_of(mode));
    }

    /// The mode changed from `from` to `to`.
    pub(crate) fn change_mode(&mut self, from: Mode, to: Mode) {
        self.reselect(self.stack_of(from), self.stack_of(to));
    }

    /// Writes `MSPLIM` or `PSPLIM` (the caller masks bits [2:0]); `mode` is the current mode.
    pub(crate) fn write_limit(&mut self, which: Stack, value: u32, mode: Mode) {
        let active = self.stack_of(mode);
        self.stack_limits().write(which, value, active);
    }

    /// The reset values of `CONTROL`, the limits and the banked stack pointer (Thread mode on `SP_main`).
    pub(crate) fn reset_stacks(&mut self) {
        self.fp_ready = 0;
        self.control = 0;
        self.sp_inactive = 0;
        self.stack_limits().clear();
    }

    /// XPSR from the flags and `ipsr` (layout: [DDI0553 rB.z §D1.2.221 p.1817-1818]; IT[7:2] at [15:10],
    /// IT[1:0] at [26:25], [DDI0553 rB.z §D1.2.79 p.1595-1596]).
    #[must_use]
    pub fn xpsr(&self, ipsr: u16) -> u32 {
        let flag = |f: u8, bit: u32| u32::from(f & 1) << bit;
        let it = u32::from(self.it);
        flag(self.n(), 31)
            | flag(self.z(), 30)
            | flag(self.c, 29)
            | flag(self.v, 28)
            | flag(self.q, 27)
            | (it & 3) << 25
            | flag(self.t, 24)
            | u32::from(self.ge & 0xF) << 16
            | (it >> 2) << 10
            | u32::from(ipsr) & 0x1FF
    }

    /// Restores APSR (N, Z, C, V, Q, GE), `EPSR.T` and `ITSTATE` from a (stacked) XPSR value; `IPSR` is the
    /// caller's business.
    pub fn set_xpsr_flags(&mut self, psr: u32) {
        let set = |n: u32| psr >> n & 1 == 1;
        let bit = |n: u32| u8::from(set(n));
        (self.nf, self.zf) = flags::encode_nz(set(31), set(30));
        (self.c, self.v, self.q) = (bit(29), bit(28), bit(27));
        self.t = bit(24);
        self.ge = ((psr >> 16) & 0xF) as u8;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "IT[7:2] and IT[1:0]: 8 bits"
        )]
        let it = (((psr >> 10) & 0x3F) << 2 | (psr >> 25) & 3) as u8;
        self.it = it;
    }

    /// `APSR.N` as 0/1.
    #[must_use]
    pub fn n(&self) -> u8 {
        u8::from(flags::n_of(self.nf))
    }

    /// `APSR.Z` as 0/1.
    #[must_use]
    pub fn z(&self) -> u8 {
        u8::from(flags::z_of(self.zf))
    }

    /// Sets `APSR.N`, keeping Z (tests).
    #[cfg(test)]
    pub(crate) const fn set_n(&mut self, n: bool) {
        self.nf = flags::encode_nz(n, false).0;
    }

    /// The APSR as read by MRS: N, Z, C, V, Q and GE.
    #[must_use]
    pub fn apsr(&self) -> u32 {
        self.xpsr(0) & 0xF80F_0000
    }
}

const S: [&str; 32] = [
    "s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11", "s12", "s13", "s14",
    "s15", "s16", "s17", "s18", "s19", "s20", "s21", "s22", "s23", "s24", "s25", "s26", "s27",
    "s28", "s29", "s30", "s31",
];
const R: [&str; 16] = [
    "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp", "lr",
    "pc",
];

#[expect(
    clippy::cast_possible_truncation,
    reason = "offsets in a 232-byte struct"
)]
const fn at(name: &'static str, offset: usize, width: u8) -> StateSlot {
    StateSlot {
        name,
        offset: offset as u32,
        width,
    }
}

const SLOT_COUNT: usize = StateReg::COUNT + 3 + 5;

/// The fields translated blocks read and write besides `r0`-`r15` and `s0`-`s31`, by the Thumb front-end's
/// register (`StateReg`): the layout puts each at that register's id, which is the `RegId` of the IR.
const BLOCK_FIELDS: [(StateReg, &str, usize, u8); 11] = [
    (StateReg::N, "n", offset_of!(CortexMRegisters, nf), 4),
    (StateReg::Z, "z", offset_of!(CortexMRegisters, zf), 4),
    (StateReg::C, "c", offset_of!(CortexMRegisters, c), 1),
    (StateReg::V, "v", offset_of!(CortexMRegisters, v), 1),
    (StateReg::Q, "q", offset_of!(CortexMRegisters, q), 1),
    (StateReg::Ge, "ge", offset_of!(CortexMRegisters, ge), 1),
    (StateReg::ItState, "it", offset_of!(CortexMRegisters, it), 1),
    (
        StateReg::ExclValid,
        "excl_valid",
        offset_of!(CortexMRegisters, excl_valid),
        4,
    ),
    (
        StateReg::Fpscr,
        "fpscr",
        offset_of!(CortexMRegisters, fpscr),
        4,
    ),
    (
        StateReg::FpReady,
        "fp_ready",
        offset_of!(CortexMRegisters, fp_ready),
        1,
    ),
    (
        StateReg::Splim,
        "splim",
        offset_of!(CortexMRegisters, splim),
        4,
    ),
];

/// The fields only the core model reads and writes, after the block fields.
const CORE_BYTES: [(&str, usize); 5] = [
    ("t", offset_of!(CortexMRegisters, t)),
    ("primask", offset_of!(CortexMRegisters, primask)),
    ("faultmask", offset_of!(CortexMRegisters, faultmask)),
    ("basepri", offset_of!(CortexMRegisters, basepri)),
    ("control", offset_of!(CortexMRegisters, control)),
];

/// Slot `i` of the layout is `RegId(i)`: `r0`-`r15`, `s0`-`s31` and the [`BLOCK_FIELDS`] at their front-end
/// ids (`StateReg::id`, 0-58), then the core-only fields.
const fn slots() -> [StateSlot; SLOT_COUNT] {
    let mut out = [at("", 0, 4); SLOT_COUNT];
    let mut i = 0;
    while i < 16 {
        out[i] = at(R[i], offset_of!(CortexMRegisters, r) + 4 * i, 4);
        i += 1;
    }
    let mut j = 0;
    while j < 32 {
        let id = StateReg::ALL[24 + j].id().0 as usize;
        out[id] = at(S[j], offset_of!(CortexMRegisters, s) + 4 * j, 4);
        j += 1;
    }
    let mut k = 0;
    while k < BLOCK_FIELDS.len() {
        let (reg, name, offset, width) = BLOCK_FIELDS[k];
        out[reg.id().0 as usize] = at(name, offset, width);
        k += 1;
    }
    let next = StateReg::COUNT;
    out[next] = at("sp_inactive", offset_of!(CortexMRegisters, sp_inactive), 4);
    out[next + 1] = at("msplim", offset_of!(CortexMRegisters, msplim), 4);
    out[next + 2] = at("psplim", offset_of!(CortexMRegisters, psplim), 4);
    let mut b = 0;
    while b < CORE_BYTES.len() {
        out[next + 3 + b] = at(CORE_BYTES[b].0, CORE_BYTES[b].1, 1);
        b += 1;
    }
    out
}

static SLOTS: [StateSlot; SLOT_COUNT] = slots();

/// Register name → offset of [`CortexMRegisters`] (`CoreModel::LAYOUT`).
pub(crate) static LAYOUT: &LayoutOf<CortexMRegisters> =
    sim_types::state_layout!(&SLOTS, CortexMRegisters);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use sim_types::RegId;
    use std::collections::BTreeSet;

    #[test]
    fn the_layout_names_every_field_at_its_offset() {
        assert_eq!(LAYOUT.size(), size_of::<CortexMRegisters>());
        let mut st = CortexMRegisters::default();
        st.r[13] = 0x2000_1000;
        st.s[31] = 7;
        let basepri = Masks {
            basepri: 0x40,
            ..Masks::default()
        };
        st.set_masks(basepri, &mut State::new(st.masks_copy()));
        let read = |name| LAYOUT.read(&st, LAYOUT.find(name).unwrap());
        assert_eq!(read("sp"), Some(0x2000_1000));
        assert_eq!(read("s31"), Some(7));
        assert_eq!(read("basepri"), Some(0x40));
        assert_eq!(LAYOUT.find("excl_valid"), Some(RegId(23)));
        assert_eq!(LAYOUT.slot(RegId(15)).map(|s| s.name), Some("pc"));
        assert_eq!(
            LAYOUT.slot(RegId(66)).map(|s| (s.name, s.width)),
            Some(("control", 1))
        );
        let names: BTreeSet<&str> = SLOTS.iter().map(|s| s.name).collect();
        assert_eq!(names.len(), SLOT_COUNT, "every slot named once");
        assert!(!names.contains(""));
    }

    /// Translated blocks address fields by the front-end's register ids: each must name its own field, wide
    /// enough for the register's IR type (a mismatch let blocks write ITSTATE into `s3` and the flags into
    /// `sp_inactive`..`s2`).
    #[test]
    fn front_end_register_ids_index_their_fields() {
        let names = [
            "r0",
            "r1",
            "r2",
            "r3",
            "r4",
            "r5",
            "r6",
            "r7",
            "r8",
            "r9",
            "r10",
            "r11",
            "r12",
            "sp",
            "lr",
            "pc",
            "n",
            "z",
            "c",
            "v",
            "q",
            "ge",
            "it",
            "excl_valid",
        ];
        let names: Vec<&str> = names
            .into_iter()
            .chain(S)
            .chain(["fpscr", "fp_ready", "splim"])
            .collect();
        assert_eq!(
            names.len(),
            StateReg::COUNT,
            "every front-end register is named"
        );
        for (reg, name) in StateReg::ALL.into_iter().zip(names) {
            let slot = LAYOUT.slot(reg.id()).unwrap();
            assert_eq!(slot.name, name, "{reg:?}");
            assert!(u32::from(slot.width) * 8 >= reg.ty().bits(), "{reg:?}");
        }
        assert_eq!((StateReg::N.ty().bits(), StateReg::Z.ty().bits()), (32, 32));
    }

    /// What a block writes into the N and Z slots (the result of a flag-setting instruction, by the
    /// front-end's ids) is what the core reads as N and Z: the encoding, not only the names and widths, is
    /// shared.
    #[test]
    fn results_written_through_the_n_and_z_slots_read_as_the_architected_flags() {
        for (res, nz) in [
            (0, 0b01_u8),
            (1, 0b00),
            (0x7FFF_FFFF, 0b00),
            (0x8000_0000, 0b10),
            (0x8000_0001, 0b10),
            (0xFFFF_FFFF, 0b10),
        ] {
            let mut st = CortexMRegisters::default();
            LAYOUT.write(&mut st, StateReg::N.id(), res);
            LAYOUT.write(&mut st, StateReg::Z.id(), res);
            assert_eq!(st.xpsr(0) >> 30, u32::from(nz), "result {res:#x}");
            assert_eq!((st.n(), st.z()), (nz >> 1, nz & 1));
        }
    }

    /// `set_xpsr_flags` and `xpsr` are the only conversions between the APSR and the N/Z words: every NZCV
    /// combination, N = Z = 1 included (MSR, exception return and the debugger can set it), round-trips, in the
    /// words of `sim_isa_thumb::flags` (N = bit 31 of `nf`, Z = `zf` is 0).
    #[test]
    fn every_nzcv_combination_round_trips_through_the_flag_words() {
        for nzcv in 0..16u32 {
            let (n, z) = (nzcv >> 3 & 1 == 1, nzcv >> 2 & 1 == 1);
            let mut st = CortexMRegisters::default();
            st.set_xpsr_flags(nzcv << 28);
            assert_eq!(st.nf >> 31 == 1, n, "N word of {nzcv:04b}");
            assert_eq!(st.zf == 0, z, "Z word of {nzcv:04b}");
            assert_eq!((st.nf, st.zf), flags::encode_nz(n, z));
            assert_eq!(
                (st.c, st.v),
                (u8::from(nzcv >> 1 & 1 == 1), u8::from(nzcv & 1 == 1))
            );
            assert_eq!(st.xpsr(0), nzcv << 28, "{nzcv:04b}");
            assert_eq!(st.apsr(), nzcv << 28);
        }
    }

    #[test]
    fn the_reset_flags_are_clear() {
        let st = CortexMRegisters::default();
        assert_eq!(st.xpsr(0), 0);
        assert_ne!(st.zf, 0, "Z clear");
        assert_eq!(
            st,
            CortexMRegisters {
                zf: 1,
                ..bytemuck::Zeroable::zeroed()
            }
        );
    }

    #[test]
    fn set_n_keeps_z() {
        let mut st = CortexMRegisters::default();
        st.set_xpsr_flags(0x4000_0000);
        st.set_n(true);
        assert_eq!((st.n(), st.z()), (1, 1));
        st.set_n(false);
        assert_eq!(st.xpsr(0), 0x4000_0000);
    }

    #[test]
    fn xpsr_places_every_field() {
        let st = CortexMRegisters {
            nf: 0x8000_0000,
            q: 1,
            t: 1,
            ge: 0b1010,
            it: 0b1010_0111,
            ..CortexMRegisters::default()
        };
        let x = st.xpsr(0x1F3);
        assert_eq!(
            x,
            0x8000_0000
                | 0x0800_0000
                | 0x0100_0000
                | 0x000A_0000
                | 0b10_1001 << 10
                | 3 << 25
                | 0x1F3
        );
        assert_eq!(st.apsr(), 0x880A_0000);
    }

    proptest! {
        #[test]
        fn flags_round_trip_through_xpsr(psr in any::<u32>()) {
            let mut st = CortexMRegisters::default();
            st.set_xpsr_flags(psr);
            prop_assert_eq!(st.xpsr(0), psr & 0xFF0F_FC00);
        }
    }

    /// One change of what selects the stack or of a limit.
    #[derive(Clone, Copy, Debug)]
    enum Change {
        Control(u8, bool),
        Mode(Mode),
        Limit(Stack, u32),
    }

    fn apply(regs: &mut CortexMRegisters, mode: &mut Mode, change: Change) {
        match change {
            Change::Control(bits, on) => regs.change_control(*mode, bits, on),
            Change::Mode(to) => {
                regs.change_mode(*mode, to);
                *mode = to;
            }
            Change::Limit(which, value) => regs.write_limit(which, value, *mode),
        }
    }

    fn changes() -> impl Strategy<Value = Change> {
        prop_oneof![
            (any::<u8>(), any::<bool>()).prop_map(|(b, on)| Change::Control(b, on)),
            prop_oneof![
                Just(Mode::Thread),
                Just(Mode::Handler(crate::core::cortex_m::exceptions::ExcNum(11)))
            ]
            .prop_map(Change::Mode),
            (
                prop_oneof![Just(Stack::Main), Just(Stack::Process)],
                any::<u32>()
            )
                .prop_map(|(s, v)| Change::Limit(s, v)),
        ]
    }

    proptest! {
        /// `splim` is the limit of the stack in use after every change, and `r[13]` stays the pointer of that
        /// stack: the invariant holds by construction (fp-and-stack-limit.md "Concepts").
        #[test]
        fn splim_is_the_limit_of_the_active_stack_after_any_change(
            seq in proptest::collection::vec(changes(), 0..40),
        ) {
            let mut regs = CortexMRegisters::default();
            let mut mode = Mode::Thread;
            regs.r[13] = 0xAAAA;
            regs.sp_inactive = 0xBBBB;
            for change in seq {
                regs.fp_ready = 1;
                apply(&mut regs, &mut mode, change);
                let active = regs.stack_of(mode);
                let limit = match active {
                    Stack::Main => regs.msplim(),
                    Stack::Process => regs.psplim(),
                };
                prop_assert_eq!(regs.splim(), limit);
                let main_is_live = active == Stack::Main;
                prop_assert_eq!(
                    regs.r[13] == 0xAAAA,
                    main_is_live,
                    "r13 is the pointer of the active stack"
                );
                if !matches!(change, Change::Limit(..)) {
                    prop_assert!(!regs.fp_ready(), "{change:?} clears fp_ready");
                }
            }
        }
    }

    #[test]
    fn reset_stacks_restores_the_reset_values() {
        let mut regs = CortexMRegisters::default();
        regs.write_limit(Stack::Main, 0x100, Mode::Thread);
        regs.change_control(Mode::Thread, SPSEL | FPCA, true);
        regs.fp_ready = 1;
        regs.reset_stacks();
        assert_eq!(
            (regs.control(), regs.msplim(), regs.psplim(), regs.splim()),
            (0, 0, 0, 0)
        );
        assert_eq!((regs.sp_inactive, regs.fp_ready()), (0, false));
    }

    #[test]
    fn the_static_layout_matches_its_construction() {
        assert_eq!(slots(), SLOTS);
    }
}
