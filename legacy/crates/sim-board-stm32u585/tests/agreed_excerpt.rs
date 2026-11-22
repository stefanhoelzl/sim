//! The agreed excerpt of the STM32U585 machine description (memory-access.md "Interconnects") with the real handles:
//! the core's and GPDMA1's master ports as the matrix's inputs, FLASH and SRAM1 as its outputs, and APB1 as a bus
//! behind it with a USART behind the RCC's gate, and the core's external PPB as a bus of its own with the DBGMCU.
//! ICACHE and GTZC have no middleware, so the excerpt leaves ICACHE out, and the RCC's gate holds GTZC1's place in
//! front of the USART; USART2, a Default Stub on the board, is USART3, which has a gate of the RCC [RM0456 r7
//! §11.8.34 p.564].
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board::CortexM33;
use sim_cortex_m::{CorePort, IrqLines, PriorityBits, VectorTable};
use sim_machine::{BuildOptions, Bus, BusMatrix, Composite, Machine, Memory, MemoryBlock, ProbeId};
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::gpdma::{Gpdma, GpdmaPort};
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::u585;
use sim_periph_stm32::u585_stubs::dbgmcu::Dbgmcu;
use sim_periph_stm32::usart::Usart;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

/// Main flash and SRAM1 [RM0456 r7 Figure 4 p.142, §2.3.3 Table 7 p.149], and APB1 (memory-map.md §4).
const FLASH: std::ops::Range<u32> = 0x0800_0000..0x0820_0000;
const SRAM1: std::ops::Range<u32> = 0x2000_0000..0x2003_0000;
const APB1: std::ops::Range<u32> = 0x4000_0000..0x4001_2C00;
/// `RCC_APB1ENR1` and its `USART3EN` bit [RM0456 r7 §11.8.34 p.564].
const APB1ENR1: u32 = u585::RCC.base.get() + 0x9C;
const USART3EN: u32 = 1 << 18;
/// `USART_BRR`, a plain register [RM0456 r7 §66.8.5].
const BRR: u32 = u585::USART3.base.get() + 0x0C;
/// `RCC_AHB1ENR` with its reset value and `GPDMA1EN`, bit 0 [RM0456 r7 §11.8.29].
const AHB1ENR: u32 = u585::RCC.base.get() + 0x88;
const GPDMA1_ON: u32 = 0xD000_0100 | 1;
/// The registers of GPDMA1 channel `x` from `CxTR1` [RM0456 r7 §17.8]: `CxTR1`, `CxTR2`, `CxBR1`, `CxSAR`, `CxDAR`,
/// with `CxCR` at `-0x2C`.
const fn channel(x: u32) -> u32 {
    u585::GPDMA1.base.get() + 0x50 + 0x80 * x + 0x40
}

/// The writes that start GPDMA1 channel `x` copying one word from `from` to `to` by software request: word source
/// and destination, both incremented (`CxTR1`), `SWREQ` (`CxTR2`), 4 bytes (`CxBR1`), the addresses, then `EN`.
fn copy(at: u64, x: u32, (from, to): (u32, u32)) -> [(u64, Op); 6] {
    let tr1 = channel(x);
    [
        (at, Op::Write(tr1, (1 << 19) | (2 << 16) | (1 << 3) | 2)),
        (at, Op::Write(tr1 + 4, 1 << 9)),
        (at, Op::Write(tr1 + 8, 4)),
        (at, Op::Write(tr1 + 0xC, from)),
        (at, Op::Write(tr1 + 0x10, to)),
        (at, Op::Write(tr1 - 0x2C, 1)),
    ]
}

/// One bus cycle at the reset clock tree (4 MHz), in ps.
const K: u64 = 250_000;

/// The excerpt's parts.
#[derive(Composite)]
struct Excerpt {
    rcc: Rcc,
    core: CortexM33,
    gpdma: Gpdma,
    usart3: Usart,
    flash: MemoryBlock,
    sram1: MemoryBlock,
    matrix: BusMatrix,
    apb1: Bus,
    dbgmcu: Dbgmcu,
    eppb: Bus,
}

impl Excerpt {
    /// The excerpt's description: the RCC at its window on the matrix, and the RCC's gate in front of the USART.
    fn new() -> Self {
        let rcc = Rcc::default();
        let core = CortexM33::builder()
            .irq_lines(IrqLines::of::<126>())
            .priority_bits(PriorityBits::of::<4>())
            .boot(VectorTable::of::<0x0800_0000>())
            .build();
        rcc.hclk().to(core.cpu.processor_clock());
        rcc.systick_ref_ck().to(core.cpu.reference_clock());
        let (gpdma, usart3) = (Gpdma::default(), Usart::usart().build());
        rcc.gpdma1_hclk().to(gpdma.clock());
        rcc.usart3_ker_ck().to(usart3.kernel_clock());
        let flash = MemoryBlock::new(Memory::flash(FLASH.end - FLASH.start));
        let sram1 = MemoryBlock::new(Memory::ram(SRAM1.end - SRAM1.start));
        let matrix = BusMatrix::new();
        let c_ahb = matrix.input(core.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        let dma0 = matrix.input(gpdma.port(GpdmaPort::P0));
        let dma1 = matrix.input(gpdma.port(GpdmaPort::P1));
        (matrix.output(FLASH).to(&flash).clocked_by(rcc.hclk())).from([c_ahb, dma0, dma1]);
        (matrix.output(SRAM1).to(&sram1).clocked_by(rcc.hclk())).from([c_ahb, s_ahb, dma0, dma1]);
        let apb1 = Bus::new();
        matrix.output(APB1).to(&apb1).from([s_ahb, dma0, dma1]);
        let usart = u585::USART3.base.get()..u585::USART3.base.get() + u585::USART3.size;
        (apb1.output(usart).with(rcc.usart3_bus()).to(&usart3)).clocked_by(rcc.pclk1());
        let window = u585::RCC.base.get()..u585::RCC.base.get() + u585::RCC.size;
        matrix.output(window).to(&rcc).from([s_ahb]);
        let window = u585::GPDMA1.base.get()..u585::GPDMA1.base.get() + u585::GPDMA1.size;
        matrix.output(window).to(&gpdma).from([s_ahb]);
        let (eppb, dbgmcu) = (Bus::new(), Dbgmcu::default());
        eppb.input(core.cpu.port(CorePort::Eppb));
        let window = u585::DBGMCU.base.get()..u585::DBGMCU.base.get() + u585::DBGMCU.size;
        eppb.output(window).to(&dbgmcu);
        Self {
            rcc,
            core,
            gpdma,
            usart3,
            flash,
            sram1,
            matrix,
            apb1,
            dbgmcu,
            eppb,
        }
    }
}

#[derive(Clone, Copy)]
enum Op {
    Write(u32, u32),
    Read(u32),
}

/// Makes its accesses at their instants (ps, ascending) and logs the reads: `(ps, address, value)`.
struct Script {
    ops: Vec<(u64, Op)>,
    reads: Vec<(u64, u32, u32)>,
}

/// The word at `addr`, read through `t`.
fn read_word(t: &mut dyn DebugAccess, addr: u32) -> u32 {
    let mut b = [0; 4];
    t.read(Addr::new(addr), &mut b).unwrap();
    u32::from_le_bytes(b)
}

impl Script {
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
                for &(_, op) in self.ops.iter().filter(|(at, _)| *at == now) {
                    match op {
                        Op::Write(a, v) => t.write(Addr::new(a), &v.to_le_bytes()).unwrap(),
                        Op::Read(a) => self.reads.push((now, a, read_word(t, a))),
                    }
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// The excerpt's machine with an idle core (`b .`) in flash and the probe running `ops`.
fn machine(ops: Vec<(u64, Op)>) -> (Machine, ProbeId) {
    let mut options = BuildOptions::new();
    let id = options.probe(Script {
        ops,
        reads: Vec::new(),
    });
    let mut m = Machine::build_with(&Excerpt::new(), options).unwrap();
    let start = FLASH.start;
    let mut image: Vec<u8> = [
        SRAM1.start + 0x1000,
        start + 0x11,
        start + 0x11,
        start + 0x11,
    ]
    .iter()
    .flat_map(|w: &u32| w.to_le_bytes())
    .collect();
    image.extend(0xE7FE_u16.to_le_bytes());
    assert!(m.write_memory(start, &image));
    (m, id)
}

/// The excerpt builds with the real handles, attaches the core's ports, and its lists route as the page names them:
/// C-AHB to flash, S-AHB to SRAM1, and S-AHB and a GPDMA1 port to the USART behind the RCC's gate, which answers a
/// read with 0 and ignores a write while `USART3EN` = 0 (RCC-119-gated-access-answer) and passes them on once it is
/// set, two cycles later (RCC-051-clock-enable-latency): the debugger's write at 2K, the channel's copy at 3K, and
/// the debugger's write at 5K leave `BRR` at its reset value 0, which reads back at 6K, where a write passes; the
/// channel's copy at 6K and the debugger's write at 8K pass too.
#[test]
fn the_agreed_excerpt_with_real_handles() {
    let mut ops = vec![
        (K, Op::Write(AHB1ENR, GPDMA1_ON)),
        (2 * K, Op::Read(FLASH.start)),
        (2 * K, Op::Write(SRAM1.start, 0x5A5A_0001)),
        (2 * K, Op::Read(SRAM1.start)),
        (2 * K, Op::Write(SRAM1.start + 4, 0x456)),
        (2 * K, Op::Write(BRR, 0x683)),
        (2 * K, Op::Read(BRR)),
    ];
    ops.extend(copy(3 * K, 0, (SRAM1.start + 4, BRR)));
    ops.extend([
        (4 * K, Op::Write(APB1ENR1, USART3EN)),
        (5 * K, Op::Write(BRR, 0x111)),
        (6 * K, Op::Read(BRR)),
        (6 * K, Op::Write(BRR, 0x222)),
        (6 * K, Op::Read(BRR)),
        (6 * K, Op::Write(SRAM1.start + 4, 0x333)),
    ]);
    ops.extend(copy(6 * K, 1, (SRAM1.start + 4, BRR)));
    ops.extend([
        (8 * K, Op::Read(BRR)),
        (8 * K, Op::Write(BRR, 0x683)),
        (8 * K, Op::Read(BRR)),
    ]);
    let (mut m, id) = machine(ops);
    let mut open: Vec<&str> = (m.unconnected().iter())
        .filter(|(part, _)| part == "core.cpu")
        .map(|(_, port)| *port)
        .collect();
    open.sort_unstable();
    assert_eq!(
        open,
        ["irq", "rxev"],
        "the core's ports are attached; no interrupt line is driven"
    );
    m.run_for(SimDuration::from_ps(10 * K)).unwrap();
    let reads = &m.probe::<Script>(id).unwrap().reads;
    assert_eq!(
        *reads,
        [
            (2 * K, FLASH.start, SRAM1.start + 0x1000),
            (2 * K, SRAM1.start, 0x5A5A_0001),
            (2 * K, BRR, 0),
            (6 * K, BRR, 0),
            (6 * K, BRR, 0x222),
            (8 * K, BRR, 0x333),
            (8 * K, BRR, 0x683),
        ]
    );
}
