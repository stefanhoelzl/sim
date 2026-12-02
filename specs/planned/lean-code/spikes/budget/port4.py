"""port4.py ROOT: the register spike's variant 3 (study/register-options-v3, ac3db9ff0) ported to b99684b41: the context
holds a copy of the state, copied in before each entry and out after it, r15 points at the copy, the context's hot words
(budget, pc, reason, the regions' host addresses) just below it within a disp8; r14 is free. Study code."""
import pathlib, re, sys

root = pathlib.Path(sys.argv[1])
s = ""


def rep(a, b, n=1):
    global s
    assert s.count(a) == n, (a, s.count(a))
    s = s.replace(a, b)


# ---- native.rs: the context's layout, the copy ----
p = root / 'crates/sim-engine/src/native.rs'
s = p.read_text()
rep("""/// What the generated code reads and writes besides the host registers; its layout is [`sim::Layout`]'s.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Context {
    /// The cycles left before the deadline, less one, and less the max of the block that runs.
    pub(crate) budget: i64,
    /// The pc an exit leaves.
    pub(crate) pc: u32,
    /// The [`sim::ExitReason`] of an exit.
    pub(crate) reason: u32,
    /// The host address just past the jump an unchained exit asks to patch, or of the block of a partial exit.
    pub(crate) patch: usize,
    /// The stack pointer of the entry stub, which the exit stub restores.
    rsp: u64,
    /// The host flags: at a patched stop, as `pushfq` gives them; at an entry at a boundary, those it loads.
    pub(crate) flags: u64,
    /// The state of the core being run.
    pub(crate) state: *mut u8,
    /// The address space of the core being run.
    pub(crate) space: *mut AddressSpace,
    /// The fault of the last slow-path access that faulted.
    pub(crate) fault: Fault,
    /// The host address of each region of the layout.
    pub(crate) regions: [u64; REGIONS],
    /// The indirect table.
    pub(crate) table: [Entry; TABLE],
}""", """/// The bytes of the state copy the context holds: at least any core's state (the register spike's variant 3).
const STATE_BYTES: usize = 256;

/// What the generated code reads and writes besides the host registers; its layout is [`sim::Layout`]'s. Study (the
/// budget spike's variant 4, the register spike's variant 3 ported): the context holds a copy of the core's state,
/// copied in before each entry and back after it, and r15 points at that copy, so one register reaches both; the hot
/// words sit just before it, within a disp8.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Context {
    /// The host address just past the jump an unchained exit asks to patch, or of the block of a partial exit.
    pub(crate) patch: usize,
    /// The stack pointer of the entry stub, which the exit stub restores.
    rsp: u64,
    /// The host flags: at a patched stop, as `pushfq` gives them; at an entry at a boundary, those it loads.
    pub(crate) flags: u64,
    /// The address space of the core being run.
    pub(crate) space: *mut AddressSpace,
    /// The fault of the last slow-path access that faulted.
    pub(crate) fault: Fault,
    /// The cycles left before the deadline, less one, and less the max of the block that runs.
    pub(crate) budget: i64,
    /// The pc an exit leaves.
    pub(crate) pc: u32,
    /// The [`sim::ExitReason`] of an exit.
    pub(crate) reason: u32,
    /// The host address of each region of the layout.
    pub(crate) regions: [u64; REGIONS],
    /// The copy of the core's state the code runs on, where r15 points.
    state: [u64; STATE_BYTES / 8],
    /// The indirect table.
    pub(crate) table: [Entry; TABLE],
}""")
rep("""            flags: 0,
            state: core::ptr::null_mut(),""", """            flags: 0,
            state: [0; STATE_BYTES / 8],""")
rep("""/// The offset of a field of the context, which is a few KiB.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "the context is a few dozen KiB: its offsets fit an i32"
)]
const fn offset(offset: usize) -> i32 {
    offset as i32
}

/// The offset of one of the context's first fields, which the code reaches with an 8-bit displacement: the budget and the
/// regions' host addresses, the last of them at 120 (`the_offsets_are_the_fields`).
const fn short_offset(offset: usize) -> i8 {
    offset.to_le_bytes()[0].cast_signed()
}""", """/// The offset of a field of the context from r15, the state copy; the context is a few KiB.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "the context is a few dozen KiB: its offsets fit an i32"
)]
const fn offset(offset: usize) -> i32 {
    offset as i32 - offset_of!(Context, state) as i32
}

/// The offset from r15 of one of the hot words just below the state copy, which the code reaches with an 8-bit
/// displacement: the budget and the regions' host addresses (`the_offsets_are_the_fields`).
const fn short_offset(at: usize) -> i8 {
    offset(at).to_le_bytes()[0].cast_signed()
}

/// The offset of the context's start from r15: the entry stub's bias, the slow paths' first argument.
pub(crate) const CONTEXT: i32 = offset(0);""")
rep("pub(crate) const STATE: i32 = offset(offset_of!(Context, state));\n", "")
rep("""/// Runs the generated code at host address `code`""", """/// Copies `state` into the context's copy, which the code runs on.
pub(crate) fn copy_in<S: Copy>(context: &mut Context, state: &S) {
    const { assert!(size_of::<S>() <= STATE_BYTES, "the state fits the context's copy") };
    // SAFETY: both ranges are valid for `size_of::<S>()` bytes, which the copy holds, and they don't overlap.
    unsafe {
        core::ptr::copy_nonoverlapping(
            core::ptr::from_ref(state).cast::<u8>(),
            context.state.as_mut_ptr().cast::<u8>(),
            size_of::<S>(),
        );
    }
}

/// Copies the context's copy back into `state`: the code wrote only values of its fields' types into it.
pub(crate) fn copy_out<S: Copy>(context: &Context, state: &mut S) {
    const { assert!(size_of::<S>() <= STATE_BYTES, "the state fits the context's copy") };
    // SAFETY: as in `copy_in`; the bytes are a value of `S`, copied in and written by code that keeps its fields'
    // types.
    unsafe {
        core::ptr::copy_nonoverlapping(
            context.state.as_ptr().cast::<u8>(),
            core::ptr::from_mut(state).cast::<u8>(),
            size_of::<S>(),
        );
    }
}

/// Runs the generated code at host address `code`""")
rep("""    fn the_offsets_are_the_fields() {
        assert_eq!(usize::try_from(BUDGET), Ok(offset_of!(Context, budget)));
        for k in 0..REGIONS {
            let field = offset_of!(Context, regions) + 8 * k;
            assert_eq!(usize::try_from(region(k)), Ok(field));
        }
        for field in [offset_of!(Context, pc), offset_of!(Context, table)] {
            assert_eq!(usize::try_from(offset(field)), Ok(field));
        }
    }""", """    fn the_offsets_are_the_fields() {
        let at = |field: usize| i64::try_from(field).unwrap() - i64::try_from(offset_of!(Context, state)).unwrap();
        assert_eq!(i64::from(BUDGET), at(offset_of!(Context, budget)));
        for k in 0..REGIONS {
            let field = offset_of!(Context, regions) + 8 * k;
            assert_eq!(i64::from(region(k)), at(field));
        }
        for field in [offset_of!(Context, pc), offset_of!(Context, table)] {
            assert_eq!(i64::from(offset(field)), at(field));
        }
    }""")
p.write_text(s)

# ---- lib.rs: the copy at each entry, the layout's context ----
p = root / 'crates/sim-engine/src/lib.rs'
s = p.read_text()
rep("""        context.state = (&raw mut core.state).cast();
        context.space = &raw mut core.address_space;
        native::enter(self.arena.memory(), at.stub, context, at.code);""", """        context.space = &raw mut core.address_space;
        native::copy_in(context, &core.state);
        native::enter(self.arena.memory(), at.stub, context, at.code);
        native::copy_out(&self.context, &mut core.state);""")
rep("""            budget: native::BUDGET,
            pc: native::PC,""", """            context: native::CONTEXT,
            budget: native::BUDGET,
            pc: native::PC,""")
p.write_text(s)

# ---- stubs.rs ----
p = root / 'crates/sim-engine/src/stubs.rs'
s = p.read_text()
rep("use crate::native::{FLAGS, PC, REASON, RSP, STATE};", "use crate::native::{CONTEXT, FLAGS, PC, REASON, RSP};")
rep("""        dynasm!(asm ; .arch x64 ; mov DWORD [r14 + BlockOut::field(w)], Rd(r.host().id()));""",
    """        dynasm!(asm ; .arch x64 ; mov DWORD [r15 + BlockOut::field(w)], Rd(r.host().id()));""")
rep("""        ; mov r15, rdi
        ; mov QWORD [r15 + RSP], rsp
        ; mov rax, rsi
        ; mov r14, QWORD [r15 + STATE]
    );
    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r14 + BlockOut::field(w)]);""", """        ; lea r15, [rdi - CONTEXT]
        ; mov QWORD [r15 + RSP], rsp
        ; mov rax, rsi
    );
    for (r, &w) in registers.iter().zip(fields) {
        dynasm!(asm ; .arch x64 ; mov Rd(r.host().id()), DWORD [r15 + BlockOut::field(w)]);""")
p.write_text(s)

# ---- block.rs: STATE is r15, the layout's context, the slow paths' argument, r14 a map register ----
p = root / 'crates/sim/src/exec/block.rs'
s = p.read_text()
rep("""    /// r13.
    pub const R13: Self = Self(HostReg::R13);
""", """    /// r13.
    pub const R13: Self = Self(HostReg::R13);
    /// r14, free with the state in the context (study: the budget spike's variant 4).
    pub const R14: Self = Self(HostReg::R14);
""")
rep("""            | HostReg::Rsp
            | HostReg::R14
            | HostReg::R15 => None,""", """            | HostReg::Rsp
            | HostReg::R15 => None,""")
rep("""pub struct Layout {
""", """pub struct Layout {
    /// The offset of the context's start, the slow paths' first argument (study: r15 points at the state copy inside
    /// the context).
    pub context: i32,
""")
rep("""    /// The register that holds the address of the state.
    pub const STATE: HostReg = HostReg::R14;""", """    /// The register that holds the address of the state: the context's copy (study: the budget spike's variant 4).
    pub const STATE: HostReg = HostReg::R15;""")
rep("""        let function = function as u64;
        x64!(self.asm
            ; mov esi, eax
            ; mov edx, DWORD access.cast_signed()
            ; mov rdi, r15""", """        let (function, context) = (function as u64, self.layout.context);
        x64!(self.asm
            ; mov esi, eax
            ; mov edx, DWORD access.cast_signed()
            ; lea rdi, [r15 + context]""")
rep("""        Layout {
            budget: 0,""", """        Layout {
            context: 0,
            budget: 0,""")
rep("""            HostReg::Rsp,
            HostReg::R14,
            HostReg::R15,""", """            HostReg::Rsp,
            HostReg::R15,""")
p.write_text(s)

# ---- the ISA: every state access through r15 ----
for p in sorted((root / 'crates/sim-isa-armv8m/src').rglob('*.rs')):
    s = p.read_text()
    t = re.sub(r"\[(BYTE )?r14 \+", lambda m: f"[{m.group(1) or ''}r15 +", s)
    if t != s:
        p.write_text(t)
p = root / 'crates/sim-isa-armv8m/src/translate/tests.rs'
s = p.read_text()
rep("""    Layout {
        budget: 0,""", """    Layout {
        context: 0,
        budget: 0,""")
p.write_text(s)
