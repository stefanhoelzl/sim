//! A core store at the instant of a TIM2 overflow (crates/sim-periph-stm32/spec/tim/spec.md TIM-049-overflow-udis,
//! TIM-064-ude-gating; instants.md "The order of actions in one instant"): the core's access at an instant runs
//! before the hardware's changes then, so the update event of that overflow follows the written `UDIS`, and its DMA
//! request the written `UDE`. The machine is the RCC, the core and TIM2 on the 4 MHz reset clock tree (k = 250 ns,
//! the core's cycle and the kernel cycle); TIM2's `upd_dma` drives a recorder. A probe configures TIM2 and reads
//! `SR` at exact instants (debugger accesses take the bus path of the core's); the core enables the counter with
//! a first store and makes the write under test with a second. A calibration run finds the instants of the two
//! stores; the auto-reload value then puts the overflow at the second store's instant (TIM-022-cen-start-instant:
//! the counter starts 1 k after the CEN write; TIM-024-count-up-overflow: it overflows after ARR + 1 ticks of 1 k
//! at PSC = 0). A control puts the overflow 1 k earlier, before the write.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod u585_core;

use sim_board::CortexM33;
use sim_board_stm32u585::APB;
use sim_machine::{BuildOptions, Composite, Machine, Memory, MemoryBlock, ProbeId};
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::u585;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};
use u585_core::{Fabric, core, range};

use recorder::Recorder;

const FLASH: u32 = 0x0800_0000;
const RCC: u32 = u585::RCC.base.get();
const TIM2: u32 = u585::TIM2.base.get();
const APB1ENR1: u32 = RCC + 0x09C;
const CR1: u32 = TIM2;
const DIER: u32 = TIM2 + 0x0C;
const SR: u32 = TIM2 + 0x10;
const EGR: u32 = TIM2 + 0x14;
const PSC: u32 = TIM2 + 0x28;
const ARR: u32 = TIM2 + 0x2C;

/// `CR1.CEN`, `CR1.UDIS`, `DIER.UDE`, `SR.UIF`.
const CEN: u32 = 1;
const UDIS: u32 = 1 << 1;
const UDE: u32 = 1 << 8;
const UIF: u32 = 1;

/// One kernel (= core) cycle at the reset clock tree, in ps.
const K: u64 = 250_000;
/// The delay from a change of `upd_dma` to its delivery at the recorder, in ps: root clock, `k = 1`.
const DELIVERY: u64 = 1;
/// TIM2EN set, then TIM2 configured (PSC = 0, ARR, UG, SR cleared), long before the core's first store.
const T_SET: u64 = 4 * K;
const T_CFG: u64 = 8 * K;

/// A probe access.
#[derive(Clone, Copy, Debug)]
enum Op {
    Write(u32, u32),
    Read(u32),
}

/// Makes its accesses at their instants (ps, ascending) and logs the reads: `(ps, address, value)`.
#[derive(Debug, Default)]
struct Script {
    ops: Vec<(u64, Op)>,
    reads: Vec<(u64, u32, u32)>,
}

impl Script {
    fn run(&mut self, op: Op, t: &mut dyn DebugAccess) {
        match op {
            Op::Write(a, v) => t.write(Addr::new(a), &v.to_le_bytes()).unwrap(),
            Op::Read(a) => {
                let mut b = [0; 4];
                t.read(Addr::new(a), &mut b).unwrap();
                self.reads.push((t.now().as_ps(), a, u32::from_le_bytes(b)));
            }
        }
    }

    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let now = t.now().as_ps();
        if let Some(&(at, _)) = self.ops.iter().find(|(at, _)| *at > now) {
            t.wake_at(Instant::from_ps(at));
        }
    }
}

impl Probe for Script {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => self.wake_after(t),
            DebugEvent::Wake => {
                let now = t.now().as_ps();
                for (_, op) in self.ops.clone().into_iter().filter(|(at, _)| *at == now) {
                    self.run(op, t);
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// Records the first request of its `dma` handshake: TIM2's `upd_dma`, whose one mirror it is; it never
/// acknowledges. The request is framework-sampled on the root clock with `k = 1` (an unattributed handshake, the
/// input sampling rule of crates/sim-periph-stm32/spec/README.md for a reacted input with no synchronizer), so a
/// request of `upd_dma` at `t` is recorded at `t` + [`DELIVERY`](super::DELIVERY).
#[sim_regs_macro::model]
pub mod recorder {
    use sim_iface::DmaRequest;
    use sim_periph::Instant;
    use sim_periph::model::Handshake;
    use sim_periph::time::{Change, Stamp};

    /// The recorder's description.
    pub struct Recorder {}

    struct Model {
        pub dma: Handshake<DmaRequest>,
        rose: Stamp,
    }

    impl Model {
        #[on(dma)]
        fn requested(&mut self, change: &Change<DmaRequest>) {
            if change.to().is_requested() && self.rose.is_none() {
                self.rose.record();
            }
        }

        /// The instant of the first request, if any.
        pub(crate) fn rose(&self) -> Option<Instant> {
            *self.rose
        }
    }
}

/// The core clocked by the RCC (with its supply and the system reset controller), the RCC and TIM2 on their buses,
/// TIM2's DMA request to the recorder.
#[derive(Composite)]
struct Bench {
    rcc: Rcc,
    core: CortexM33,
    tim2: Tim,
    dma: Recorder,
    flash: MemoryBlock,
    fabric: Fabric,
}

/// A store `str r1, [r0, #offset]` of `value` (`value` = `imm << shift`) to a TIM2 register.
#[derive(Clone, Copy, Debug)]
struct Store {
    offset: u32,
    imm: u8,
    shift: u8,
}

impl Store {
    const fn cr1(value: u32) -> Self {
        Self::of(CR1, value, 0)
    }

    const fn dier_ude(on: bool) -> Self {
        Self::of(DIER, on as u32, 8)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the immediate of the test's values fits 8 bits"
    )]
    const fn of(addr: u32, imm: u32, shift: u8) -> Self {
        Self {
            offset: addr - TIM2,
            imm: imm as u8,
            shift,
        }
    }

    /// `movs r1, #imm; lsls r1, r1, #shift; str r1, [r0, #offset]`: three instructions for every value.
    fn code(self) -> [u16; 3] {
        let str_imm5 = u16::try_from(self.offset / 4).unwrap() << 6;
        [
            0x2100 | u16::from(self.imm),
            (u16::from(self.shift) << 6) | 0x0009,
            0x6001 | str_imm5,
        ]
    }
}

/// The core's program: `r0` = TIM2, 40 NOPs (the probe configures TIM2 meanwhile), the first store, eight NOPs,
/// the second store, then `b .`.
fn program(first: Store, second: Store) -> Vec<u8> {
    let entry = FLASH + 0x11;
    let mut code: Vec<u16> = vec![0x2040, 0x0600]; // movs r0, #0x40; lsls r0, r0, #24
    code.extend([0xBF00; 40]);
    code.extend(first.code());
    code.extend([0xBF00; 8]);
    code.extend(second.code());
    code.push(0xE7FE);
    let vectors = [0x2001_0000, entry, entry, entry];
    let words = vectors.iter().flat_map(|w: &u32| w.to_le_bytes());
    words
        .chain(code.iter().flat_map(|h| h.to_le_bytes()))
        .collect()
}

/// The machine running `program` with the probe making `ops`.
fn machine(program: &[u8], mut ops: Vec<(u64, Op)>) -> (Machine, ProbeId) {
    let rcc = Rcc::default();
    let core = core();
    let tim2 = Tim::default();
    let dma = Recorder::default();
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let fabric = Fabric::new(&core, (&flash, 0x1000), APB[0].clone(), |matrix, s_ahb| {
        matrix.output(range(u585::RCC)).to(&rcc).from([s_ahb]);
    });
    (fabric.apb.output(range(u585::TIM2)))
        .with(rcc.tim2_bus())
        .to(&tim2);
    rcc.tim2_ker_ck().to(tim2.kernel_clock());
    tim2.upd_dma().to(dma.dma());
    rcc.hclk().to(core.cpu.processor_clock());
    rcc.systick_ref_ck().to(core.cpu.reference_clock());
    core.reset.sys_rst().to(rcc.reset());
    core.reset.sys_rst().to(tim2.reset());
    ops.sort_by_key(|(at, _)| *at);
    let mut options = BuildOptions::new();
    let probe = options.probe(Script {
        ops,
        reads: Vec::new(),
    });
    let bench = Bench {
        rcc,
        core,
        tim2,
        dma,
        flash,
        fabric,
    };
    let mut m = Machine::build_with(&bench, options).unwrap();
    assert!(m.write_memory(FLASH, program));
    (m, probe)
}

/// The probe's configuration: TIM2EN, PSC = 0, `arr`, UG (counter 0, UIF set), SR cleared, then `dier`.
fn configure(arr: u32, dier: u32) -> Vec<(u64, Op)> {
    vec![
        (T_SET, Op::Write(APB1ENR1, 1)),
        (T_CFG, Op::Write(PSC, 0)),
        (T_CFG, Op::Write(ARR, arr)),
        (T_CFG, Op::Write(EGR, 1)),
        (T_CFG, Op::Write(SR, 0)),
        (T_CFG + K, Op::Write(DIER, dier)),
    ]
}

/// The instants of the core's two stores to `CR1` in [`program`] (CEN, then CEN | UDIS): the probe reads `CR1`
/// 1 ps after each cycle; a store at `n` k shows from the read at `n` k + 1 ps on, and the reads 1 ps before
/// each found cycle confirm it lies in that cycle's instant.
fn store_instants() -> (u64, u64) {
    let cycles = 400;
    let scan = |extra: &[u64]| {
        let mut ops = configure(u32::MAX, 0);
        ops.extend((1..=cycles).map(|n| (n * K + 1, Op::Read(CR1))));
        ops.extend(extra.iter().map(|&at| (at, Op::Read(CR1))));
        let image = program(Store::cr1(CEN), Store::cr1(CEN | UDIS));
        let (mut m, probe) = machine(&image, ops);
        m.run_for(SimDuration::from_ps((cycles + 1) * K)).unwrap();
        m.probe::<Script>(probe).unwrap().reads.clone()
    };
    let reads = scan(&[]);
    let first_with = |value: u32| {
        let (at, ..) = reads.iter().find(|&&(_, _, v)| v == value).unwrap();
        at - 1
    };
    let (s1, s2) = (first_with(CEN), first_with(CEN | UDIS));
    let before = scan(&[s1 - 1, s2 - 1]);
    let at = |t: u64| before.iter().find(|&&(at, ..)| at == t).unwrap().2;
    assert_eq!(
        (at(s1 - 1), at(s2 - 1)),
        (0, CEN),
        "each store in its cycle's instant"
    );
    (s1, s2)
}

/// The auto-reload value that puts the first overflow of a counter enabled at `s1` at `overflow`: the counter
/// starts at `s1` + k and overflows after ARR + 1 ticks of k.
fn arr_for(s1: u64, overflow: u64) -> u32 {
    u32::try_from((overflow - s1) / K - 2).unwrap()
}

/// Runs `program(first, second)` with the counter's first overflow at `overflow` and `dier` set by the probe;
/// `SR` read at `reads`; the reads and the instant of the first DMA request.
fn run(
    first: Store,
    second: Store,
    (s1, overflow): (u64, u64),
    dier: u32,
    reads: &[u64],
) -> (Vec<u32>, Option<Instant>) {
    let mut ops = configure(arr_for(s1, overflow), dier);
    ops.extend(reads.iter().map(|&at| (at, Op::Read(SR))));
    let end = reads.iter().max().unwrap() + K;
    let (mut m, probe) = machine(&program(first, second), ops);
    m.run_for(SimDuration::from_ps(end)).unwrap();
    let sr = m
        .probe::<Script>(probe)
        .unwrap()
        .reads
        .iter()
        .map(|&(.., v)| v & UIF)
        .collect();
    let rose = m.model(m.find::<Recorder>("dma").unwrap()).rose();
    (sr, rose)
}

#[test]
fn udis_written_at_an_overflow_s_instant_decides_its_update_event() {
    let (s1, s2) = store_instants();
    let reads = [s2 - 1, s2 + 1, s2 + K];
    let set = run(Store::cr1(CEN), Store::cr1(CEN | UDIS), (s1, s2), 0, &reads);
    assert_eq!(
        set.0,
        [0, 0, 0],
        "UDIS set at the overflow's instant: no update event (TIM-049-overflow-udis)"
    );
    let cleared = run(Store::cr1(CEN | UDIS), Store::cr1(CEN), (s1, s2), 0, &reads);
    assert_eq!(
        cleared.0,
        [0, UIF, UIF],
        "UDIS cleared at the overflow's instant: the update event sets UIF"
    );
    let earlier = run(
        Store::cr1(CEN),
        Store::cr1(CEN | UDIS),
        (s1, s2 - K),
        0,
        &reads,
    );
    assert_eq!(
        earlier.0,
        [UIF, UIF, UIF],
        "control: the overflow 1 k before the write has its update event"
    );
}

#[test]
fn ude_written_at_an_overflow_s_instant_decides_its_dma_request() {
    let (s1, s2) = store_instants();
    let reads = [s2 + 1];
    let set = run(Store::cr1(CEN), Store::dier_ude(true), (s1, s2), 0, &reads);
    assert_eq!(
        set,
        (vec![UIF], Some(Instant::from_ps(s2 + DELIVERY))),
        "UDE set at the overflow's instant: the update event requests (TIM-064-ude-gating)"
    );
    let cleared = run(
        Store::cr1(CEN),
        Store::dier_ude(false),
        (s1, s2),
        UDE,
        &reads,
    );
    assert_eq!(
        cleared,
        (vec![UIF], None),
        "UDE cleared at the overflow's instant: no request"
    );
    let earlier = run(
        Store::cr1(CEN),
        Store::dier_ude(false),
        (s1, s2 - K),
        UDE,
        &reads,
    );
    assert_eq!(
        earlier.1,
        Some(Instant::from_ps(s2 - K + DELIVERY)),
        "control: the overflow 1 k before the write requests"
    );
}
