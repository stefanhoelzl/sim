//! A `#[model]` model's behavior through the bus (model.md "Read and write methods", "Resets"): every answer form,
//! a write method that stores nothing, a field without methods by its access type, the effects, and the reset kinds.
//!
//! The valve is placed in a built machine, and each test runs a script of loads and stores through the test
//! firmware ([`firmware`], `firmware.s`): the accesses are the program's own, so they run the valve's read and write
//! methods as guest accesses do. An error answer is a bus fault, which the firmware's fault handler records in place
//! of the load's word; the test reads the results with `Machine::read_memory`.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// The register list of `Valve`: `CR` (`EN`, `OPEN` with a write method, `HOLD` a write method that stores
/// nothing), `SR` (`DONE` w1c, `LEFT` with a read method), `DR` a timeline, `ERR` a `Result`, `REP` a `Reply`, `KEEP`
/// surviving the system reset, and `RST`, whose write resets the valve.
macro_rules! valve_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { EN @ 0 rw; OPEN @ 1 rw; HOLD @ 4:4 rw; }
            SR @ 0x4 reset 0x1 { DONE @ 0 rw + w1c; LEFT @ 8:8 ro; }
            DR @ 0x8 reset 0x0 { V @ 0:16 ro; }
            ERR @ 0xC reset 0x0 { V @ 0:8 ro; }
            REP @ 0x10 reset 0x0 { V @ 0:8 ro; }
            KEEP @ 0x14 reset 0x0 survives(System) { V @ 0:32 rw; }
            RST @ 0x18 reset 0x0 { KIND @ 0 rw; }
        } }
    };
}

/// A valve whose registers answer in every form, and whose `RST` write resets it.
#[sim_regs_macro::model(regs = valve_regs)]
pub mod valve {
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, FieldWrite, Instant, State, Warning};
    use sim_regs_macro::ResetKind;

    /// The valve's reset kinds.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset: `KEEP` and `opened` survive.
        System,
        /// The power-on reset: everything.
        Power,
    }

    /// The valve's description.
    pub struct Valve {}

    struct Model {
        #[survives(System)]
        opened: State<u32>,
        #[default(5)]
        left: State<u8>,
    }

    impl Model {
        #[write(CR.OPEN)]
        fn open(&mut self, fx: &mut Effects, req: FieldWrite<ValveCr, bool>) {
            let on = req.written();
            if on && !*self.cr.en {
                fx.warn(Warning::Model {
                    model: "Valve",
                    name: "Closed",
                });
                return;
            }
            *self.cr.open = on;
            *self.opened += u32::from(on);
            *self.left = self.left.saturating_sub(1);
        }

        #[write(CR.HOLD)]
        fn hold(&mut self) {}

        #[read(SR.LEFT)]
        fn left(&self) -> u8 {
            *self.left
        }

        #[read(DR)]
        fn level(&self) -> impl Timeline<Value = u32> {
            Step::now(10_u32).then_at(Instant::from_ps(10_000_000), 20)
        }

        #[read(ERR)]
        fn err(&self) -> Result<u8, BusError> {
            if *self.cr.en {
                Ok(0x33)
            } else {
                Err(BusError::Denied)
            }
        }

        #[read(REP)]
        fn rep(&mut self, fx: &mut Effects) -> Reply<u8, BusError> {
            let opened = fx.value(&Step::now(*self.opened));
            if opened > 0 {
                Reply::ok(u8::try_from(opened).unwrap_or(u8::MAX))
            } else {
                Reply::err(BusError::Denied)
            }
        }

        #[write(RST.KIND)]
        fn reset_to(&mut self, req: FieldWrite<ValveRst, bool>) {
            self.reset(if req.written() {
                Reset::Power
            } else {
                Reset::System
            });
        }
    }
}

mod check;
mod firmware;
mod inspect;

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
use sim_periph::{Freq, SimDuration, Warning};
use sim_periph_generic::FixedClock;
use valve::Valve;

/// Where the flash, the SRAM, and the valve's registers are.
const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const VALVE: u32 = 0x4000_0000;
/// The firmware's script and results (firmware.s).
const SCRIPT: u32 = SRAM + 0x100;
const RESULTS: u32 = SRAM + 0x800;
/// What the firmware records for a load that faulted.
const FAULTED: u32 = 0xFA01_7ED0;

/// The valve's registers.
const CR: u32 = VALVE;
const SR: u32 = VALVE + 0x4;
const DR: u32 = VALVE + 0x8;
const ERR: u32 = VALVE + 0xC;
const REP: u32 = VALVE + 0x10;
const KEEP: u32 = VALVE + 0x14;
const RST: u32 = VALVE + 0x18;

/// One step of the firmware's script.
#[derive(Clone, Copy)]
enum Op {
    /// A store of the value at the address.
    Store(u32, u32),
    /// A load of the address; its word goes to the results.
    Load(u32),
    /// A loop of that many rounds (two cycles each, at least).
    Wait(u32),
    /// Thread mode turns unprivileged for the rest of the script.
    Unprivileged,
}

impl Op {
    /// The script's triplet: op, address, value.
    const fn words(self) -> [u32; 3] {
        match self {
            Self::Store(addr, value) => [1, addr, value],
            Self::Load(addr) => [2, addr, 0],
            Self::Wait(rounds) => [3, 0, rounds],
            Self::Unprivileged => [4, 0, 0],
        }
    }
}

/// A core at 100 MHz, its flash and SRAM at outputs of the system bus matrix, and the valve at another.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    sys: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
    valve: Valve,
}

/// The machine after the firmware ran `script` through the valve's registers: the results of its loads, in order.
fn run(script: &[Op]) -> (Machine, Vec<u32>) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(100_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let sys = BusMatrix::new();
    sys.input(cpu.port(CorePort::CAhb));
    sys.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let sram = MemoryBlock::new(Memory::ram(0x1_0000));
    sys.output(FLASH..FLASH + 0x1000).to(&flash);
    sys.output(SRAM..SRAM + 0x1_0000).to(&sram);
    let valve = Valve::default();
    // The window ends with the register list, as a placement at an address had it.
    sys.output(VALVE..RST + 4).to(&valve);
    let board = Board {
        cpu,
        hclk,
        sys,
        flash,
        sram,
        valve,
    };
    let mut m = Machine::build(&board).expect("the board builds");
    let results = script_on(&mut m, script);
    (m, results)
}

/// The results of the firmware's loads after it ran `script` on `m`, in order.
fn script_on(m: &mut Machine, script: &[Op]) -> Vec<u32> {
    let words: Vec<u8> = (script.iter().copied().flat_map(Op::words))
        .chain([0, 0, 0])
        .flat_map(u32::to_le_bytes)
        .collect();
    assert!(m.write_memory(FLASH, firmware::IMAGE), "the firmware");
    assert!(m.write_memory(SCRIPT, &words), "the script");
    m.run_for(SimDuration::from_ns(1_000_000).expect("1 ms"))
        .expect("the run");
    assert_eq!(word(m, SRAM), 1, "the script ran to its end");
    let loads = script.iter().filter(|op| matches!(op, Op::Load(_)));
    let results = (0u32..).zip(loads).map(|(i, _)| word(m, RESULTS + 4 * i));
    results.collect()
}

/// The word at `addr` of the SRAM.
fn word(m: &Machine, addr: u32) -> u32 {
    let mut b = [0; 4];
    assert!(m.read_memory(addr, &mut b), "memory");
    u32::from_le_bytes(b)
}

#[test]
fn every_answer_form_reaches_the_program() {
    let (_, results) = run(&[
        Op::Load(DR),
        Op::Load(ERR),
        Op::Load(REP),
        Op::Store(CR, 0x1), // `open` reads EN as before its write: enabled first
        Op::Store(CR, 0x3),
        Op::Load(ERR),
        Op::Load(REP),
        Op::Load(SR),
        Op::Wait(10_000),
        Op::Load(DR),
    ]);
    assert_eq!(
        results,
        [10, FAULTED, FAULTED, 0x33, 1, 0x301, 20],
        "a timeline before and after its change; a `Result` and a `Reply` error are bus faults, their values \
         answers; LEFT merged into SR, DONE at reset"
    );
}

#[test]
fn a_write_method_that_stores_nothing_leaves_its_field() {
    let (_, results) = run(&[Op::Store(CR, 0xF1), Op::Load(CR)]);
    assert_eq!(results, [0x1], "EN stored, HOLD kept at 0");
}

#[test]
fn a_field_without_methods_stores_by_its_access_type() {
    let (_, results) = run(&[
        Op::Store(SR, 0x0),
        Op::Load(SR),
        Op::Store(SR, 0x1),
        Op::Load(SR),
    ]);
    assert_eq!(
        results,
        [0x501, 0x500],
        "a 0 leaves the w1c bit, a 1 clears it"
    );
}

#[test]
fn an_action_warns_through_its_effects() {
    let (mut m, results) = run(&[Op::Store(CR, 0x2), Op::Load(CR)]);
    assert_eq!(results, [0], "the action stored nothing");
    let warnings: Vec<Warning> = m
        .take_warnings()
        .kept
        .into_iter()
        .map(|w| w.warning)
        .collect();
    assert_eq!(
        warnings,
        [Warning::Model {
            model: "Valve",
            name: "Closed"
        }]
    );
}

#[test]
fn a_reset_keeps_what_survives_its_kind_and_resets_the_rest() {
    let (_, results) = run(&[
        Op::Store(KEEP, 0xABCD),
        Op::Store(CR, 0x1), // `open` reads EN as before its write: enabled first
        Op::Store(CR, 0x3),
        Op::Load(SR),
        Op::Store(RST, 0x0),
        Op::Load(CR),
        Op::Load(SR),
        Op::Load(KEEP),
        Op::Load(REP),
        Op::Store(RST, 0x1),
        Op::Load(KEEP),
        Op::Load(REP),
    ]);
    assert_eq!(
        results,
        [0x301, 0, 0x501, 0xABCD, 1, 0, FAULTED],
        "LEFT's view 3 (each write of CR runs `open`); the system reset resets CR and LEFT (its view red: 5 \
         again), keeps KEEP and `opened`; the power-on reset resets both"
    );
}
