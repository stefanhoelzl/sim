//! RCC-089-reset-wiring (crates/sim-periph-stm32/spec/rcc/spec.md, item A-rcc-periph-reset, human 2026-10-31 "exact probe test on the real board
//! wiring"): on the real U585 board every RCC peripheral reset output reaches the `reset` input of its own
//! peripheral. A probe plugged in with `Board::with_probe` writes a non-reset value into one register of each of
//! the six peripherals, forces the reset of exactly one of them through its RSTR bit and reads all six back at
//! exact instants. Only the forced peripheral shows its reset value (a crossed or missing wire fails), and it
//! works again after the release. One bus cycle k = 250 ns at the 4 MHz reset clock tree (= one `hclk` cycle).
//! Instants follow RCC-077-rstr-assert / RCC-087-rstr-release: a write at `t_w` asserts the reset at `t_w + 1 hc`, a clearing write at
//! `t_x` releases it at `t_x + 1 hc`. The reads sit well inside the asserted and released intervals.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_machine::EngineConfig;
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

const FLASH: u32 = 0x0800_0000;
const RCC: u32 = u585::RCC.base.get();
/// One bus cycle (= one `hclk` cycle) at the reset clock tree, in ps.
const K: u64 = 250_000;

#[derive(Clone, Copy)]
enum Op {
    Write(u32, u32),
    /// Read-modify-write: set the bits of the mask.
    SetBits(u32, u32),
    Read(u32),
}

struct Script {
    ops: Vec<(u64, Op)>,
    reads: Vec<(u64, u32, u32)>,
}

fn read_word(t: &mut dyn DebugAccess, addr: u32) -> u32 {
    let mut b = [0; 4];
    t.read(Addr::new(addr), &mut b).unwrap();
    u32::from_le_bytes(b)
}

fn set_bits(t: &mut dyn DebugAccess, addr: u32, mask: u32) {
    let v = read_word(t, addr) | mask;
    t.write(Addr::new(addr), &v.to_le_bytes()).unwrap();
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
                        Op::SetBits(a, m) => set_bits(t, a, m),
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

/// One RCC-077-rstr-assert output: its enable register and bit, its RSTR register and bit, and one writable register of the
/// peripheral with its reset value (SVD) and a non-reset test value.
struct Row {
    name: &'static str,
    enr: u32,
    en_bit: u32,
    rstr: u32,
    rst_bit: u32,
    reg: u32,
    reset: u32,
    value: u32,
}

/// RSTR bits [RM0456 r7 §11.8.21 p.541 (AHB1RSTR, AHB2RSTR1), §11.8.25 p.548 (APB1RSTR1), §11.8.27 p.551
/// (APB2RSTR)]; enable bits in the matching ENR; registers GPIOA.ODR, GPDMA1.C0LBAR, TIMx.ARR, USART1.BRR.
fn rows() -> [Row; 6] {
    let row = |name, (enr, en_bit), (rstr, rst_bit), (reg, reset, value)| Row {
        name,
        enr: RCC + enr,
        en_bit,
        rstr: RCC + rstr,
        rst_bit,
        reg,
        reset,
        value,
    };
    let (gpioa, gpdma1) = (u585::GPIOA.base.get(), u585::GPDMA1.base.get());
    let (tim2, tim3) = (u585::TIM2.base.get(), u585::TIM3.base.get());
    let (tim4, usart1) = (u585::TIM4.base.get(), u585::USART1.base.get());
    [
        row("gpioa_rst", (0x8C, 0), (0x64, 0), (gpioa + 0x14, 0, 0xA5)),
        row(
            "gpdma1_rst",
            (0x88, 0),
            (0x60, 0),
            (gpdma1 + 0x50, 0, 0x1234_0000),
        ),
        row(
            "tim2_rst",
            (0x9C, 0),
            (0x74, 0),
            (tim2 + 0x2C, 0xFFFF_FFFF, 0x1234),
        ),
        row(
            "tim3_rst",
            (0x9C, 1),
            (0x74, 1),
            (tim3 + 0x2C, 0xFFFF_FFFF, 0x1235),
        ),
        row(
            "tim4_rst",
            (0x9C, 2),
            (0x74, 2),
            (tim4 + 0x2C, 0xFFFF_FFFF, 0x1236),
        ),
        row(
            "usart1_rst",
            (0xA4, 14),
            (0x7C, 14),
            (usart1 + 0x0C, 0, 0x0A0),
        ),
    ]
}

const T_EN: u64 = 4 * K;
const T_RESET_READ: u64 = 8 * K;
const T_WRITE: u64 = 12 * K;
const T_BEFORE: u64 = 16 * K;
const T_FORCE: u64 = 20 * K;
const T_HELD: u64 = 24 * K;
const T_RELEASE: u64 = 30 * K;
const T_REWRITE: u64 = 34 * K;
const T_AFTER: u64 = 38 * K;
const T_END: u64 = 42 * K;
/// The value written after the release: 0x42 for most rows; GPDMA1 C0LBAR holds only bits 31:16
/// (bits 15:0 reserved, `crates/sim-periph-stm32/spec/gpdma/tests.md` `gpdma_005`/`gpdma_020`).
fn rewrite(r: &Row) -> u32 {
    if r.name == "gpdma1_rst" {
        0x5678_0000
    } else {
        0x0000_0042
    }
}

/// Force the reset of row `target` and return the log of all reads.
fn scenario(target: usize) -> Vec<(u64, u32, u32)> {
    let rows = rows();
    let mut ops = Vec::new();
    for r in &rows {
        ops.push((T_EN, Op::SetBits(r.enr, 1 << r.en_bit)));
        ops.push((T_RESET_READ, Op::Read(r.reg)));
        ops.push((T_WRITE, Op::Write(r.reg, r.value)));
        ops.push((T_BEFORE, Op::Read(r.reg)));
        ops.push((T_HELD, Op::Read(r.reg)));
        ops.push((T_AFTER, Op::Read(r.reg)));
    }
    let t = &rows[target];
    ops.push((T_FORCE, Op::Write(t.rstr, 1 << t.rst_bit)));
    ops.push((T_RELEASE, Op::Write(t.rstr, 0)));
    ops.push((T_REWRITE, Op::Write(t.reg, rewrite(t))));
    ops.sort_by_key(|(at, _)| *at);
    let script = Script {
        ops,
        reads: Vec::new(),
    };
    let (mut board, id) = Board::with_probe(
        Bench::new(),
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
    board
        .machine()
        .run_for(SimDuration::from_ps(T_END))
        .unwrap();
    board.machine().probe::<Script>(id).unwrap().reads.clone()
}

fn check(target: usize) {
    let rows = rows();
    let mut want = Vec::new();
    for r in &rows {
        want.push((T_RESET_READ, r.reg, r.reset));
    }
    for r in &rows {
        want.push((T_BEFORE, r.reg, r.value));
    }
    for (i, r) in rows.iter().enumerate() {
        want.push((T_HELD, r.reg, if i == target { r.reset } else { r.value }));
    }
    for (i, r) in rows.iter().enumerate() {
        want.push((
            T_AFTER,
            r.reg,
            if i == target { rewrite(r) } else { r.value },
        ));
    }
    want.sort_by_key(|(at, _, _)| *at);
    let mut got = scenario(target);
    got.sort_by_key(|(at, _, _)| *at);
    assert_eq!(
        got, want,
        "RCC-089-reset-wiring: forcing {} must reset only its own peripheral (forced at {T_FORCE} ps, held read at {T_HELD} ps, \
         released at {T_RELEASE} ps; (ps, addr, value))",
        rows[target].name
    );
}

#[test]
fn rcc_089_gpioa_rst_reaches_gpioa_only() {
    check(0);
}

#[test]
fn rcc_089_gpdma1_rst_reaches_gpdma1_only() {
    check(1);
}

#[test]
fn rcc_089_tim2_rst_reaches_tim2_only() {
    check(2);
}

#[test]
fn rcc_089_tim3_rst_reaches_tim3_only() {
    check(3);
}

#[test]
fn rcc_089_tim4_rst_reaches_tim4_only() {
    check(4);
}

#[test]
fn rcc_089_usart1_rst_reaches_usart1_only() {
    check(5);
}
