//! The bus's code tracking of a reaction's stores (specs/architecture/signals.md, "A reaction's stores"):
//! firmware's access to a producer whose consumer's reaction rewrites code the core ran from, in another target than
//! the access's, discards that code at the next instruction: for a write, for a read callback on a chip whose reads may
//! change code by a connection alone (`Bus::READS_CHANGE`), and for a callback that sets the value and then faults,
//! whose handler is the rewritten code.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, ModelId,
    Producer, Shape, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::Instant;
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::stats;
use sim_engine::Translator;

use crate::{HARD_FAULT, Timed, arch, bkpt, halted, marked};

/// The window of the code: plain bytes, the code, the vector table, and the stack among them.
const BASE: u32 = 0x2000_0000;
const SIZE: u32 = 0x400;
/// The handler of `HardFault`, in the code's bytes, and the vector table.
const HANDLER: u32 = 0x100;
const TABLE: u32 = 0x200;
/// The switch, a producer of no bytes, in the SRAM region beside the code, Normal memory, where an unaligned load is
/// split into transfers; in the Device region it would fault before any transfer.
const SWITCH: u32 = 0x2000_1000;
/// The switch's register whose write sets its line, the one whose read turns the line over, and the one whose write
/// sets the line and whose read turns it over, each then refusing.
const SET: u32 = 0x0;
const TURN: u32 = 0x4;
const REFUSE: u32 = 0x8;

/// `MOVS r0, #1` (T1, §C2.4.119) and `MOVS r0, #7`, which the reaction stores over it.
const MOVS_1: u16 = 0x2001;
const MOVS_7: u16 = 0x2007;
/// `BKPT #0` (§C2.4.25).
const BKPT: u16 = 0xBE00;
/// `STR r1, [r2]` (T1, §C2.4.183) and `LDR r1, [r2]` (T1, §C2.4.78).
const STR: u16 = 0x6011;
const LDR: u16 = 0x6811;

/// The code's bytes, the consumer of the switch's line: its reaction stores `MOVS r0, #7` at offset 2 and over the
/// handler's first instruction.
#[derive(Clone, Debug, PartialEq)]
struct Code {
    line: Input<Digital>,
}

impl MemoryView for Code {
    const SIZE: u32 = SIZE;
    const BACKED: u32 = SIZE;
    const RANGES: &'static [CallbackRange] = &[];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A switch of no bytes: its registers set its line.
#[derive(Clone, Debug, PartialEq)]
struct Switch {
    line: Outputs<Digital, 1>,
}

impl Switch {
    /// Turns its line over at `at`.
    fn turn(&mut self, at: Instant) {
        self.line
            .set(0, (!self.line.values()[0].level_from(at)).into());
    }
}

impl MemoryView for Switch {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        match access.offset() {
            TURN => self.turn(access.instant().into()),
            REFUSE => {
                self.turn(access.instant().into());
                return Err(BusFault::new());
            }
            _ => {}
        }
        Ok(0)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.line.set(0, Level::from(value != 0).into());
        if access.offset() == REFUSE {
            return Err(BusFault::new());
        }
        Ok(())
    }
}

/// The chip's state.
#[derive(Clone, Debug, PartialEq)]
struct Wired {
    code: Code,
    switch: Switch,
}

/// The switch's output, its line.
struct FromSwitch;

impl Producer<WiredChip> for FromSwitch {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(SWITCH));
    const OUTPUTS: fn(&mut Wired) -> &mut Self::Outputs = |w| &mut w.switch.line;
}

/// The switch's line into the code, whose reaction rewrites it.
struct Line;

impl Consumer<WiredChip> for Line {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(BASE));
    const INPUT: fn(&mut Wired) -> &mut Input<Digital> = |w| &mut w.code.line;
    const REACTION: fn(&mut Wired, &mut View<'_>, Change<Digital>) = |_, view, _| {
        for at in [2, HANDLER] {
            view.store(at, Width::W16, u32::from(MOVS_7))
                .expect("the code's bytes hold the halfword");
        }
    };
}

/// The chip: the code at [`BASE`], the switch at [`SWITCH`].
struct WiredChip;

impl Chip for WiredChip {
    type State = Wired;
    const TARGETS: &'static [Target<Wired>] = &[
        Target {
            base: BASE,
            shape: Shape::of::<Code>(),
            read: |w: &mut Wired, view, access| sim::memory::read(&mut w.code, view, access),
            write: |w: &mut Wired, view, access, value| {
                sim::memory::write(&mut w.code, view, access, value)
            },
        },
        Target {
            base: SWITCH,
            shape: Shape::of::<Switch>(),
            read: |w: &mut Wired, view, access| sim::memory::read(&mut w.switch, view, access),
            write: |w: &mut Wired, view, access, value| {
                sim::memory::write(&mut w.switch, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromSwitch, 0, Line>()];
}

/// A core on the chip whose code at its start is `code`, `r2` the register `register` of the switch and `r1` 1, its
/// `HardFault` handler `MOVS r0, #1; BKPT` at [`HANDLER`], its stack at the code's end.
fn core(code: &[u16], register: u32) -> Timed<WiredChip> {
    let mut bus = Bus::<WiredChip>::new(Wired {
        code: Code {
            line: Input::new(Digital::LOW),
        },
        switch: Switch {
            line: Outputs::new([Digital::LOW]),
        },
    });
    let bytes = bus.view_mut(BASE).expect("the code has a view");
    let mut put = |at: u32, halfwords: &[u16]| {
        for (k, halfword) in halfwords.iter().enumerate() {
            let at = at as usize + 2 * k;
            bytes[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
        }
    };
    put(0, code);
    put(HANDLER, &[MOVS_1, BKPT]);
    let vector = (TABLE + 4 * HARD_FAULT) as usize;
    bytes[vector..vector + 4].copy_from_slice(&((BASE + HANDLER) | 1).to_le_bytes());
    let mut state = Armv8mState {
        t: 1,
        sp: BASE + SIZE,
        vtor: BASE + TABLE,
        ..Armv8mState::default()
    };
    (state.r[1], state.r[2]) = (1, SWITCH + register);
    crate::timed_of(arch(48), state, bus)
}

/// Runs `core` from `pc` on `translator` for 100 cycles.
fn run_from(
    translator: &mut Translator<Armv8m, WiredChip>,
    core: &mut Timed<WiredChip>,
    pc: u32,
) -> crate::End {
    core.jump(pc);
    let deadline = core.now().get() + 100;
    crate::run(translator, core, deadline)
}

/// `STR r1, [r2]` to the switch, whose consumer's reaction stores `MOVS r0, #7` over the next instruction, `MOVS r0,
/// #1`, in the code's target: the run leaves the block after the store, the code is discarded, and the new
/// instruction runs.
#[test]
fn a_store_whose_reaction_rewrites_code_in_another_target_discards_it() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[STR, MOVS_1, BKPT], SET);
    let flushes = stats(&translator).flushes;
    assert_eq!(run_from(&mut translator, &mut core, BASE), bkpt(BASE + 4));
    assert_eq!(core.state().r[0], 7);
    assert_eq!(stats(&translator).flushes, flushes + 2);
    assert_eq!(core.bus().state().code.line.value(), Digital::HIGH);
}

/// `LDR r1, [r2]` of the switch's register whose read turns its line over: the chip's reads may change code only by
/// the connection, from a producer of no bytes with a read callback into a consumer that backs bytes; the new
/// instruction runs.
#[test]
fn a_load_whose_reaction_rewrites_code_in_another_target_discards_it() {
    const { assert!(Bus::<WiredChip>::READS_CHANGE) };
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[LDR, MOVS_1, BKPT], TURN);
    assert_eq!(run_from(&mut translator, &mut core, BASE), bkpt(BASE + 4));
    assert_eq!((core.state().r[0], core.state().r[1]), (7, 0));
    assert_eq!(core.bus().state().code.line.value(), Digital::HIGH);
}

/// The run of `program` from the code's start, `r2` the switch's register `register`, after a run of the same
/// program whose access faults where no window is and enters the handler in Handler mode, translating it: the end, r0,
/// and IPSR of each run.
fn faulting(program: &[u16], register: u32) -> [(crate::End, u32, u32); 2] {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(program, register);
    let start = *core.state();
    core.state_mut().r[2] = 0x1000_0000;
    let mut ends = [(crate::End::Running, 0, 0); 2];
    for end in &mut ends {
        let ran = run_from(&mut translator, &mut core, BASE);
        *end = (ran, core.state().r[0], core.state().ipsr);
        *core.state_mut() = start;
    }
    ends
}

/// `STR r1, [r2]`, then `LDR r1, [r2]`, to the switch's register that sets or turns the line and refuses, and an
/// unaligned `LDR` at the byte before it, split into a byte at 7, a halfword at 8, the register's, and a byte at 0xA: the
/// reaction rewrites the handler's first instruction, which an earlier run translated in Handler mode, entered by an
/// access's bus fault where no window is, and the access's bus fault, escalated to `HardFault`, enters the rewritten
/// handler.
#[test]
fn a_faulting_access_whose_reaction_rewrites_code_discards_it() {
    let handler = halted(BASE + HANDLER + 2);
    for (access, register) in [(STR, REFUSE), (LDR, REFUSE), (LDR, REFUSE - 1)] {
        assert_eq!(
            faulting(&[access, MOVS_1, BKPT], register),
            [(handler, 1, HARD_FAULT), (handler, 7, HARD_FAULT)],
            "{access:#x} {register:#x}"
        );
    }
}

/// `STR r1, [r2]` and `LDR r1, [r2]` of the switch's register that sets its line to what it is, and that reads
/// nothing: no delivery, and the code runs as translated.
#[test]
fn an_access_that_delivers_nothing_keeps_the_code() {
    for access in [STR, LDR] {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core(&[access, MOVS_1, BKPT], SET);
        core.state_mut().r[1] = 0;
        assert_eq!(run_from(&mut translator, &mut core, BASE), bkpt(BASE + 4));
        assert_eq!(core.state().r[0], 1, "{access:#x}");
    }
}

/// The core's write from Rust to the switch: one that delivers and whose reaction stores into the translated handler
/// changes the code, one that delivers nothing keeps it, and one that refuses after it delivered changes it too.
#[test]
fn a_write_from_rust_changes_the_code_where_a_reaction_stores_into_it() {
    let word = |register| Transfer::new(SWITCH + register, Width::W32).expect("a word transfer");
    for (register, value, answer, changed) in [
        (SET, 1, Ok(()), true),
        (SET, 0, Ok(()), false),
        (REFUSE, 1, Err(BusFault::new()), true),
    ] {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core(&[], SET);
        assert_eq!(
            run_from(&mut translator, &mut core, BASE + HANDLER),
            bkpt(BASE + HANDLER + 2)
        );
        assert!(marked(&core, BASE + HANDLER));
        assert_eq!(core.write(word(register), value), answer, "{register:#x}");
        assert_eq!(
            marked(&core, BASE + HANDLER),
            !changed,
            "{register:#x} {value}"
        );
    }
}
