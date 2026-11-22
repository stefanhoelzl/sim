//! The wiring of the full U585 board (`Full`): every new peripheral is behind its RCC gate, `PWR.dbp` is
//! `RCC.dbp`, the RCC reset lines reach their peripherals and the interrupts reach their NVIC lines. A probe
//! plugged in with `Board::with_probe` drives register accesses at exact instants (as `rcc_089`) on the board with no
//! firmware; one step every 8 bus cycles (2 µs at the 4 MHz reset clock tree), after the 2-cycle turn-on of an RCC
//! gate (RCC-051-clock-enable-latency) and the 1-cycle reset delay (RCC-077-rstr-assert).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, Full};
use sim_machine::EngineConfig;
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

const FLASH: u32 = 0x0800_0000;
const RCC: u32 = u585::RCC.base.get();
const AHB2ENR1: u32 = RCC + 0x8C;
const AHB3ENR: u32 = RCC + 0x94;
const APB1ENR1: u32 = RCC + 0x9C;
/// `RCC_APB2ENR` and its `USART1EN` bit [RM0456 r7 §11.8.35 p.567].
const APB2ENR: u32 = RCC + 0xA4;
const USART1EN: u32 = 1 << 14;
const AHB2RSTR1: u32 = RCC + 0x64;
const APB1RSTR1: u32 = RCC + 0x74;
const BDCR: u32 = RCC + 0xF0;
/// `NVIC_ISPR0..3` (the pending bits of the interrupts 0..127).
const ISPR: u32 = 0xE000_E200;
/// One step of the probe's script: 8 bus cycles of 250 ns.
const STEP: u64 = 2_000_000;

/// One access of the script.
#[derive(Clone, Copy)]
enum Op {
    Write(u32, u32),
    Read(u32),
}

/// The probe: the accesses at `(k + 1) * STEP` and the values it read, in order.
struct Script {
    ops: Vec<Op>,
    reads: Vec<u32>,
}

impl Script {
    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let next = t.now().as_ps() / STEP + 1;
        if usize::try_from(next).unwrap() <= self.ops.len() {
            t.wake_at(Instant::from_ps(next * STEP));
        }
    }
}

impl Probe for Script {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => self.wake_after(t),
            DebugEvent::Wake => {
                let k = usize::try_from(t.now().as_ps() / STEP).unwrap() - 1;
                match self.ops[k] {
                    Op::Write(a, v) => t.write(Addr::new(a), &v.to_le_bytes()).unwrap(),
                    Op::Read(a) => {
                        let mut b = [0; 4];
                        t.read(Addr::new(a), &mut b).unwrap();
                        self.reads.push(u32::from_le_bytes(b));
                    }
                }
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// Runs `ops` on a fresh `Full` board (a firmware of one `b .`) and returns the values its reads gave.
fn run(ops: &[Op]) -> Vec<u32> {
    run_program(&[0xE7FE], ops)
}

/// [`run`] with the firmware `program` (Thumb halfwords from `FLASH + 0x10`, the reset vector's target).
fn run_program(program: &[u16], ops: &[Op]) -> Vec<u32> {
    let script = Script {
        ops: ops.to_vec(),
        reads: Vec::new(),
    };
    let (mut board, id) = Board::with_probe(
        Full::new(),
        MemConsole::new(),
        EngineConfig::default(),
        script,
    );
    let mut image: Vec<u8> = [0x2001_0000, FLASH + 0x11, FLASH + 0x11, FLASH + 0x11]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    image.extend(program.iter().flat_map(|h| h.to_le_bytes()));
    assert!(board.machine().write_memory(FLASH, &image));
    let end = SimDuration::from_ps((ops.len() as u64 + 2) * STEP);
    board.machine().run_for(end).unwrap();
    board.machine().probe::<Script>(id).unwrap().reads.clone()
}

/// A peripheral with an RCC enable bit and `RSTR` bit (the same bit number in `ENR` and `RSTR`) and one writable
/// register of its window that resets to 0.
struct Row {
    enr: u32,
    rstr: u32,
    bit: u32,
    reg: u32,
}

/// GPIOB..GPIOI (`AHB2ENR1`, `AHB2RSTR1` bit = 1..8; `ODR`), USART3 and UART4 (`APB1ENR1`, `APB1RSTR1` bits 18, 19;
/// `BRR`).
fn rows() -> Vec<Row> {
    let gpios = [
        u585::GPIOB,
        u585::GPIOC,
        u585::GPIOD,
        u585::GPIOE,
        u585::GPIOF,
        u585::GPIOG,
        u585::GPIOH,
        u585::GPIOI,
    ];
    let mut rows: Vec<Row> = (1..)
        .zip(gpios)
        .map(|(bit, w)| Row {
            enr: AHB2ENR1,
            rstr: AHB2RSTR1,
            bit,
            reg: w.base.get() + 0x14,
        })
        .collect();
    for (bit, w) in [(18, u585::USART3), (19, u585::UART4)] {
        rows.push(Row {
            enr: APB1ENR1,
            rstr: APB1RSTR1,
            bit,
            reg: w.base.get() + 0x0C,
        });
    }
    rows
}

/// Every open input of `Full` is documented: the GPIO pins float, the supply stays on, nothing drives the core's
/// RXEV, PWR's backup domain reset, or a USART's receive line (as on `Bench`), and the DBGMCU stub's reset input
/// stays unwired: a system reset does not reset its registers, only a power-on reset does (RM0456 r7 §75.12.4
/// p.3616). `RCC.dbp` is driven by the PWR, and `RCC.lse` by the board's crystal.
#[test]
fn the_open_inputs_of_the_full_board_are_the_documented_stubs() {
    let mut board = Board::new(Full::new(), MemConsole::new());
    let mut open: Vec<(&str, &str)> = board
        .machine()
        .unconnected()
        .iter()
        .map(|(m, p)| (m.as_str(), *p))
        .collect();
    open.sort_unstable();
    let mut want = vec![
        ("core.cpu", "rxev"),
        ("core.vdd", "enable"),
        ("dbgmcu", "reset"),
        ("pwr", "backup_reset"),
        ("uart4", "rx"),
        ("usart1", "rx"),
        ("usart3", "rx"),
    ];
    for gpio in [
        "gpioa", "gpiob", "gpioc", "gpiod", "gpioe", "gpiof", "gpiog", "gpioh", "gpioi",
    ] {
        // One entry for the input `pin`: no `--gpio=` trace, so no net.
        want.push((gpio, "pin"));
    }
    want.sort_unstable();
    assert_eq!(open, want);
}

/// Each new peripheral is behind the RCC's gate of its enable bit: a register of the window ignores a write and reads
/// 0 until the enable bit turns the gate's line on, then holds what is written (RCC-111-extra-clock-gating,
/// RCC-119-gated-access-answer).
#[test]
fn each_new_peripheral_is_behind_its_rcc_gate() {
    let pwr = Row {
        enr: AHB3ENR,
        rstr: 0,
        bit: 2,
        reg: u585::PWR.base.get() + 0x28, // DBPR
    };
    for Row { enr, bit, reg, .. } in rows().into_iter().chain([pwr]) {
        let got = run(&[
            Op::Write(reg, 1),
            Op::Write(enr, 1 << bit),
            Op::Read(reg),
            Op::Write(reg, 1),
            Op::Read(reg),
        ]);
        assert_eq!(got, [0, 1], "{reg:#x}");
    }
}

/// Each new RCC reset line resets its own peripheral (RCC-077-rstr-assert, RCC-089-reset-wiring): a register written before the pulse of the
/// `RSTR` bit reads its reset value after it.
#[test]
fn the_new_rcc_reset_lines_reach_their_peripherals() {
    for Row {
        enr,
        rstr,
        bit,
        reg,
    } in rows()
    {
        let got = run(&[
            Op::Write(enr, 1 << bit),
            Op::Write(reg, 0xA5),
            Op::Read(reg),
            Op::Write(rstr, 1 << bit),
            Op::Write(rstr, 0),
            Op::Read(reg),
        ]);
        assert_eq!(got, [0xA5, 0], "{reg:#x}");
    }
}

/// `PWR.dbp` is `RCC.dbp`: a `BDCR` write is ignored until `PWR_DBPR.DBP` is set (RCC-090-bdcr-dbp-gate, PWR-026-dbp-output).
#[test]
fn pwr_dbp_enables_the_rcc_bdcr_writes() {
    let dbpr = u585::PWR.base.get() + 0x28;
    let got = run(&[
        Op::Write(AHB3ENR, 1 << 2),
        Op::Write(BDCR, 1),
        Op::Read(BDCR),
        Op::Write(dbpr, 1),
        Op::Write(BDCR, 1),
        Op::Read(BDCR),
        Op::Read(dbpr),
    ]);
    assert_eq!(got[0] & 1, 0, "BDCR.LSEON ignored while DBP = 0");
    assert_eq!(got[1] & 1, 1, "BDCR.LSEON stored with DBP = 1");
    assert_eq!(got[2], 1);
}

/// The interrupts reach their NVIC lines: ICACHE 107 (`BSYENDF` after the post-reset invalidate with `BSYENDIE`),
/// USART3 63 and UART4 64 (`TXE` with `TXEIE`) (ICACHE-019-bsyend-interrupt, USART-002-interrupt-lines).
#[test]
fn the_new_interrupts_reach_the_nvic() {
    let icache_ier = 0x4003_0408;
    let cr1 = 0x89; // UE | TE | TXEIE
    let got = run(&[
        Op::Write(APB1ENR1, 0b11 << 18),
        Op::Read(ISPR + 12),
        Op::Write(icache_ier, 1 << 1),
        Op::Write(u585::USART3.base.get(), cr1),
        Op::Write(u585::UART4.base.get(), cr1),
        Op::Read(ISPR + 4),
        Op::Read(ISPR + 8),
        Op::Read(ISPR + 12),
    ]);
    assert_eq!(got[0], 0, "no ICACHE interrupt before BSYENDIE");
    assert_eq!(got[1], 1 << 31, "USART3 on line 63");
    assert_eq!(got[2], 1, "UART4 on line 64");
    assert_eq!(got[3], 1 << (107 - 96), "ICACHE on line 107");
}

const AHB1ENR: u32 = RCC + 0x88;
const GPDMA1: u32 = u585::GPDMA1.base.get();

/// The registers of GPDMA1 channel `x` (`0x50 + 0x80 * x + offset`, GPDMA-010-clock-off).
const fn chan(x: u32, offset: u32) -> u32 {
    GPDMA1 + 0x50 + 0x80 * x + offset
}

/// The DMA requests of USART3 and UART4 reach the GPDMA1 request inputs of Table 137 (USART-003-dma-request-inputs): the transmit request
/// (`TXE` with `CR3.DMAT`) of USART3 on 29 and of UART4 on 31, and on no other line. Channels 0..3 wait for hardware
/// requests REQSEL = 29, 28, 31 and 30 for one 4-byte memory-to-memory block each; only the channels on the transmit
/// lines complete (`SR.TCF`), so a swapped or shifted line leaves the wrong channels done.
#[test]
fn the_usart_dma_requests_reach_their_gpdma1_request_lines() {
    const SRAM: u32 = 0x2000_0000;
    const TCF: u32 = 1 << 8;
    let mut ops = vec![Op::Write(AHB1ENR, 1), Op::Write(APB1ENR1, 0b11 << 18)];
    for (x, reqsel) in [(0, 29), (1, 28), (2, 31), (3, 30)] {
        ops.extend([
            Op::Write(chan(x, 0x44), reqsel), // TR2: hardware request REQSEL, SWREQ = 0
            Op::Write(chan(x, 0x48), 4),      // BR1: 4 bytes
            Op::Write(chan(x, 0x4C), SRAM + 0x100),
            Op::Write(chan(x, 0x50), SRAM + 0x200),
            Op::Write(chan(x, 0x14), 1), // CR: EN
        ]);
    }
    for w in [u585::USART3, u585::UART4] {
        ops.push(Op::Write(w.base.get() + 0x08, 1 << 7)); // CR3.DMAT
        ops.push(Op::Write(w.base.get(), 0x09)); // UE | TE
    }
    ops.extend([Op::Read(ISPR); 8]); // time for the four-byte blocks
    ops.extend((0..4).map(|x| Op::Read(chan(x, 0x10))));
    let got = run(&ops);
    let sr: Vec<bool> = got[8..].iter().map(|v| v & TCF != 0).collect();
    assert_eq!(
        sr,
        [true, false, true, false],
        "TCF of the channels on REQSEL 29, 28, 31, 30"
    );
}

/// The EXTI is a Default Stub at its nonsecure window: `HAL_GPIO_Init` writes
/// `EXTI_EXTICR` and reads it back, which the unmapped window answered with a bus fault. `EXTICR1` (offset 0x60)
/// resets to 0 and holds what is written; the window needs no bus clock.
#[test]
fn the_exti_stub_holds_the_exticr_written_by_hal_gpio_init() {
    let exticr1 = u585::EXTI.base.get() + 0x60;
    let got = run(&[
        Op::Read(exticr1),
        Op::Write(exticr1, 0x0302_0100),
        Op::Read(exticr1),
    ]);
    assert_eq!(got, [0, 0x0302_0100]);
}

/// USART1 sits behind the RCC's gate of `USART1EN` (`rcc.usart1_bus()`): while the bit is 0, a read of `BRR` (a
/// plain register, RM0456 r7 §66.8.5) gives 0 and a write is ignored; once the bit's line is on, the register holds
/// what is written (RCC-119-gated-access-answer, RCC-051-clock-enable-latency: on 2 bus cycles after the set).
#[test]
fn usart1_gated_by_usart1en() {
    let brr = u585::USART1.base.get() + 0x0C;
    let got = run(&[
        Op::Write(brr, 0x45),
        Op::Read(brr),
        Op::Write(APB2ENR, USART1EN),
        Op::Read(brr),
        Op::Write(brr, 0x45),
        Op::Read(brr),
    ]);
    assert_eq!(
        got,
        [0, 0, 0x45],
        "off: reads 0, the write ignored; on: the register"
    );
}

/// The DBGMCU answers on the core's external PPB interface (`CorePort::Eppb`), which the board wires to a bus of its
/// own (memory-access.md "Interconnects"; DBGMCU at 0xE0044000, RM0456 r7 §75.5 Table 797 p.3520): the firmware's
/// store of 6 into `DBGMCU_CR` (offset 0x04, whose bits 1 and 2 store) reaches the stub, and the debugger reads it
/// back and reads `DBGMCU_IDCODE` (offset 0x00) at its SVD reset value `0x3007_6482` (the stub's
/// `the_registers_have_their_svd_reset_values`), then writes and reads `DBGMCU_CR` itself.
#[test]
fn the_dbgmcu_answers_through_the_core_s_external_ppb_output() {
    let (idcode, cr) = (u585::DBGMCU.base.get(), u585::DBGMCU.base.get() + 4);
    // `movw r0, #0x4004`; `movt r0, #0xE004`; `movs r1, #6`; `str r1, [r0]`; `b .`.
    let program = [0xF244, 0x0004, 0xF2CE, 0x0004, 0x2106, 0x6001, 0xE7FE];
    let got = run_program(
        &program,
        &[
            Op::Read(cr),
            Op::Read(idcode),
            Op::Write(cr, 2),
            Op::Read(cr),
        ],
    );
    assert_eq!(got, [6, 0x3007_6482, 2]);
}
