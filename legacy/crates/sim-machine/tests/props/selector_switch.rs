//! `selector_switch_equivalence` (L5, specs/architecture/testing.md "L5, the engine configurations and the system"):
//! a selector that switches its key during a run, by its handlers, gives the same run in every engine configuration
//! as in the reference configuration, whole and split into slices.

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{BuildOptions, BusMatrix, Composite, EngineConfig, Machine, Memory, MemoryBlock};
use sim_periph::time::{Step, Timeline};
use sim_periph::{Freq, Instant, SimDuration};
use sim_periph_generic::FixedClock;

use keys::Keys;

/// The flash the core boots from, on C-AHB.
const FLASH: u32 = 0x0800_0000;
/// SRAM, on S-AHB behind `Keys`.
const SRAM: u32 = 0x2000_0000;
/// The length of a run, in ps: 200 cycles of the 10 MHz clock.
const TOTAL: u64 = 20_000_000;

/// The timeline that turns true at `ps`.
fn at(ps: u64) -> impl Timeline<Value = bool> {
    Step::now(false).then_at(Instant::from_ps(ps), true)
}

/// A selector on S-AHB's output to SRAM whose handlers switch its key during the run: 1 at 3 us, 2 at 7 us, 0 at 11
/// us, and 1 again at 15 us. Under key 2 its step answers every load of SRAM with 5, so the program's
/// sum shows which key each load ran under.
#[sim_regs_macro::model]
pub mod keys {
    use sim_periph::State;
    use sim_periph::access::{Kind, Neutral, Request, Route, Selector};
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_periph::model::Reply;

    /// The selector's description.
    pub struct Keys {}

    struct Model {
        key: State<u32>,
    }

    impl Model {
        #[on(super::at(3_000_000))]
        fn first(&mut self) {
            *self.key = 1;
        }

        #[on(super::at(7_000_000))]
        fn second(&mut self) {
            *self.key = 2;
        }

        #[on(super::at(11_000_000))]
        fn third(&mut self) {
            *self.key = 0;
        }

        #[on(super::at(15_000_000))]
        fn fourth(&mut self) {
            *self.key = 1;
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            let read = req.kind() == Kind::Read;
            let route = if *self.key == 2 && read {
                Route::answer(Reply::ok(5))
            } else {
                Route::pass()
            };
            route.within(super::SRAM..super::SRAM + 0x2000)
        }
    }

    impl Selector for Model {
        type Key = u32;

        fn key(&self) -> u32 {
            *self.key
        }
    }
}

/// The board: the core's ports on a matrix, the flash on C-AHB, SRAM behind `Keys` on S-AHB.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    flash: MemoryBlock,
    sram: MemoryBlock,
    keys: Keys,
    matrix: BusMatrix,
}

/// The program at 0x40, behind a vector table (the stack at SRAM's end, the reset at 0x40): `ldr r1, =SRAM;
/// L: ldr r0, [r1]; adds r2, r2, r0; str r2, [r1, #4]; adds r3, #1; b L` with the literal at 0x50, and SRAM's first
/// word 3.
fn program() -> Vec<u8> {
    let word = |w: u32| {
        let [a, b, c, d] = w.to_le_bytes();
        [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]
    };
    let mut halves = vec![0u16; 0x20];
    halves[0..2].copy_from_slice(&word(SRAM + 0x2000));
    halves[2..4].copy_from_slice(&word(FLASH + 0x41));
    let [a, b] = word(SRAM);
    halves.extend([0x4903, 0x6808, 0x1812, 0x604A, 0x3301, 0xE7FA, 0, 0, a, b]);
    halves.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// The board in the engine configuration `config`, the program loaded.
fn machine(config: EngineConfig) -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(10_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (flash, sram) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        MemoryBlock::new(Memory::ram(0x2000)),
    );
    let (keys, matrix) = (Keys::default(), BusMatrix::new());
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix
        .output(FLASH..FLASH + 0x1000)
        .to(&flash)
        .from([c_ahb]);
    (matrix.output(SRAM..SRAM + 0x2000))
        .with(keys.middleware())
        .to(&sram)
        .from([s_ahb]);
    let board = Board {
        cpu,
        hclk,
        flash,
        sram,
        keys,
        matrix,
    };
    let mut options = BuildOptions::new();
    options.jit(config);
    let mut m = Machine::build_with(&board, options).unwrap();
    assert!(m.write_memory(FLASH, &program()));
    assert!(m.write_memory(SRAM, &3u32.to_le_bytes()));
    m
}

/// The run of `config` to [`TOTAL`] in slices of `slice` ps: the core's registers, SRAM's first two words, and the
/// machine's time.
fn run(config: EngineConfig, slice: u64) -> ([u32; 16], [u8; 8], Instant) {
    let mut m = machine(config);
    let mut done = 0;
    while done < TOTAL {
        let step = slice.min(TOTAL - done);
        m.run_for(SimDuration::from_ps(step)).unwrap();
        done += step;
    }
    let mut words = [0; 8];
    assert!(m.read_memory(SRAM, &mut words));
    let cpu = m.core::<CortexM>().unwrap();
    (cpu.registers().r, words, m.now())
}

/// `selector_switch_equivalence`: the interpreter, the production mode, and runs split into slices end in the
/// reference configuration's state, and the loads ran under each key the handlers switched to: of the `n` loads
/// (`r3`), the `k` under key 2 read 5 and the others SRAM's 3, so the sum (`r2`) is `3 n + 2 k` with `0 < k < n`.
#[test]
fn selector_switch_equivalence() {
    let reference = run(EngineConfig::compile_first(), TOTAL);
    let (sum, n) = (reference.0[2], reference.0[3]);
    assert!(
        sum > 3 * n && (sum - 3 * n) / 2 < n,
        "loads of each key: {n} loads, sum {sum}"
    );
    let configs = [
        EngineConfig::interpret_only(),
        EngineConfig::production(),
        EngineConfig::compile_first(),
    ];
    for config in configs {
        for slice in [TOTAL, 100_000, 1_300_000, 999_999] {
            assert!(
                run(config, slice) == reference,
                "{config:?}, slices of {slice} ps"
            );
        }
    }
}
