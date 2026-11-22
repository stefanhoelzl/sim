//! The windows of the full U585 board (`Full`) beyond its first wiring (A-board-debt points 1 and 3): the modeled
//! peripherals answer at their IDAU secure alias as the same model (memory-access.md "Aliases"), and every SVD
//! peripheral without a model is a Default Stub at its nonsecure and secure window, answering with its SVD reset values
//! instead of a bus fault. A probe drives the accesses at exact instants on the board with no firmware, as
//! `full_wiring`.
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
const SEC_RCC: u32 = u585::SEC_RCC.base.get();
const AHB2ENR1: u32 = SEC_RCC + 0x8C;
const AHB3ENR: u32 = SEC_RCC + 0x94;
const APB1ENR1: u32 = SEC_RCC + 0x9C;
/// One step of the probe's script: 8 bus cycles of 250 ns, after the 2-cycle turn-on of an RCC gate (RCC-051-clock-enable-latency).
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
    image.extend(0xE7FE_u16.to_le_bytes());
    assert!(board.machine().write_memory(FLASH, &image));
    let end = SimDuration::from_ps((ops.len() as u64 + 2) * STEP);
    board.machine().run_for(end).unwrap();
    board.machine().probe::<Script>(id).unwrap().reads.clone()
}

/// A register of a modeled peripheral: its nonsecure and secure base, the offset and a value that differs from the
/// reset value and reads back unchanged.
struct Row {
    ns: u32,
    sec: u32,
    offset: u32,
    value: u32,
}

/// The modeled peripherals `Full` adds to `Bench`: GPIOB..GPIOI (`ODR`), USART3 and UART4 (`CR1.RXNEIE`), PWR
/// (`DBPR`), FLASH (`ACR.PRFTEN`), ICACHE (`CR.WAYSEL` cleared) and the EXTI stub (`EXTICR1`).
fn rows() -> Vec<Row> {
    let gpios = [
        (u585::GPIOB, u585::SEC_GPIOB),
        (u585::GPIOC, u585::SEC_GPIOC),
        (u585::GPIOD, u585::SEC_GPIOD),
        (u585::GPIOE, u585::SEC_GPIOE),
        (u585::GPIOF, u585::SEC_GPIOF),
        (u585::GPIOG, u585::SEC_GPIOG),
        (u585::GPIOH, u585::SEC_GPIOH),
        (u585::GPIOI, u585::SEC_GPIOI),
    ];
    let mut rows: Vec<Row> = gpios
        .into_iter()
        .map(|(ns, sec)| Row {
            ns: ns.base.get(),
            sec: sec.base.get(),
            offset: 0x14,
            value: 0xA5,
        })
        .collect();
    for (ns, sec) in [
        (u585::USART3, u585::SEC_USART3),
        (u585::UART4, u585::SEC_UART4),
    ] {
        rows.push(Row {
            ns: ns.base.get(),
            sec: sec.base.get(),
            offset: 0,
            value: 1 << 5,
        });
    }
    for (ns, sec, offset, value) in [
        (u585::PWR, u585::SEC_PWR, 0x28, 1),
        (u585::FLASH, u585::SEC_FLASH, 0, 1 << 8),
        (u585::ICACHE, u585::SEC_ICACHE, 0, 0),
        (u585::EXTI, u585::SEC_EXTI, 0x60, 0x0302_0100),
    ] {
        rows.push(Row {
            ns: ns.base.get(),
            sec: sec.base.get(),
            offset,
            value,
        });
    }
    rows
}

/// Point 3: a write through the secure alias of a model the `Full` board adds is seen at both addresses, behind the
/// same bus-clock gate (the RCC is enabled through its own secure alias, so the gate opens at all).
#[test]
fn the_added_models_answer_at_their_secure_alias_as_the_same_model() {
    let mut ops = vec![
        Op::Write(AHB2ENR1, 0x1FE),
        Op::Write(AHB3ENR, 1 << 2),
        Op::Write(APB1ENR1, 0b11 << 18),
    ];
    for row in rows() {
        ops.push(Op::Write(row.sec + row.offset, row.value));
        ops.push(Op::Read(row.ns + row.offset));
        ops.push(Op::Read(row.sec + row.offset));
    }
    let got = run(&ops);
    let want: Vec<u32> = rows().iter().flat_map(|r| [r.value; 2]).collect();
    assert_eq!(got, want);
}

/// An SVD peripheral without a model: its nonsecure base, its secure base, and one register of its SVD block with
/// that register's reset value, all from `STM32U585.svd` (`sources/manifest.toml` `stm32u585-svd-dfp-3.2.0`; the
/// `svd:` numbers are its lines), not from the generated stub tables.
struct Stub {
    ns: u32,
    sec: u32,
    offset: u32,
    reset: u32,
}

/// The tested stubs, on each bus. Each register's fields are `read-write` or `read-only` in the SVD, so a read gives
/// its reset value at either window. `OCTOSPI1` has no register with a nonzero reset value (each `resetValue` of its
/// block is 0).
const STUBS: [Stub; 8] = [
    // I2C1 0x40005400 (svd:39845), SEC_I2C1 0x50005400 (svd:40519); ISR @ 0x18 reset 0x1 (svd:40232-40234).
    Stub {
        ns: 0x4000_5400,
        sec: 0x5000_5400,
        offset: 0x18,
        reset: 0x1,
    },
    // TIM1 0x40012C00 (svd:156574), SEC_TIM1 0x50012C00 (svd:161062); TIM1_ARR @ 0x2C reset 0xFFFF
    // (svd:159299-159305).
    Stub {
        ns: 0x4001_2C00,
        sec: 0x5001_2C00,
        offset: 0x2C,
        reset: 0xFFFF,
    },
    // LPUART1 0x46002400 (svd:167236), SEC_LPUART1 0x56002400 (svd:167890); ISR @ 0x1C reset 0x008000C0
    // (svd:167601-167604).
    Stub {
        ns: 0x4600_2400,
        sec: 0x5600_2400,
        offset: 0x1C,
        reset: 0x0080_00C0,
    },
    // DCACHE 0x40031400 (svd:40961), SEC_DCACHE 0x50031400 (svd:41280); DCACHE_SR @ 0x4 reset 0x1
    // (svd:41075-41081).
    Stub {
        ns: 0x4003_1400,
        sec: 0x5003_1400,
        offset: 0x4,
        reset: 0x1,
    },
    // OCTOSPI1 0x420D1400 (svd:166314), SEC_OCTOSPI1 0x520D1400 (svd:167216); CR @ 0x0 reset 0x0.
    Stub {
        ns: 0x420D_1400,
        sec: 0x520D_1400,
        offset: 0,
        reset: 0,
    },
    // ADC4 0x46021000 (svd:188173), SEC_ADC4 0x56021000 (svd:189270); ADC_AWD1TR @ 0x20 reset 0x0FFF0000
    // (svd:188689-188695).
    Stub {
        ns: 0x4602_1000,
        sec: 0x5602_1000,
        offset: 0x20,
        reset: 0x0FFF_0000,
    },
    // SYSCFG 0x46000400 (svd:164500), SEC_SYSCFG 0x56000400 (svd:165509); SYSCFG_CFGR1 @ 0x4 reset 0x10000000
    // (svd:164577-164583).
    Stub {
        ns: 0x4600_0400,
        sec: 0x5600_0400,
        offset: 0x4,
        reset: 0x1000_0000,
    },
    // RNG 0x420C0800 (svd:190600), SEC_RNG 0x520C0800 (svd:190773); HTCR @ 0x10 reset 0x6274 (svd:190755-190758).
    Stub {
        ns: 0x420C_0800,
        sec: 0x520C_0800,
        offset: 0x10,
        reset: 0x6274,
    },
];

/// The IDAU alias rule: a peripheral's secure alias is its nonsecure window at `+0x1000_0000`
/// (crates/sim-board-stm32u585/spec/ref/memory-map.md, RM0456 r7 §2.3.2 Table 6 pp.145-148).
const SECURE_ALIAS: u32 = 0x1000_0000;

/// Point 1: SVD peripherals without a model, on each bus, answer at both windows with the reset value of their SVD
/// register, where they were a bus fault.
#[test]
fn an_unmodeled_peripheral_is_a_default_stub_at_both_windows() {
    let mut ops = Vec::new();
    let mut want = Vec::new();
    for Stub {
        ns,
        sec,
        offset,
        reset,
    } in STUBS
    {
        assert_eq!(sec, ns + SECURE_ALIAS, "the IDAU alias of {ns:#x}");
        ops.extend([Op::Read(ns + offset), Op::Read(sec + offset)]);
        want.extend([reset; 2]);
    }
    assert_eq!(run(&ops), want);
}

/// One stub serves both windows: a write through one is seen through the other.
#[test]
fn a_stub_holds_what_is_written_through_either_window() {
    let (ns, sec) = (u585::TIM1.base.get(), u585::SEC_TIM1.base.get());
    // TIM1_ARR (offset 0x2C) is plain storage.
    let got = run(&[
        Op::Write(ns + 0x2C, 0x1234),
        Op::Read(sec + 0x2C),
        Op::Write(sec + 0x2C, 0x4321),
        Op::Read(ns + 0x2C),
    ]);
    assert_eq!(got, [0x1234, 0x4321]);
}
