//! The FLASH registers follow `RCC_AHB1ENR.FLASHEN` on the full board (RCC-054-board-clock-wiring, RCC-111-extra-clock-gating):
//! accessible at reset (FLASHEN resets to 1, no latency), reading 0 and ignoring writes while the line is off, accessible
//! again after the set. A probe plugged in with `Board::with_probe` drives the accesses at exact instants, one step every
//! 8 bus cycles (2 µs at the 4 MHz reset clock tree), longer than the 2-cycle turn-on and the 1-cycle turn-off of the
//! gate (RCC-051-clock-enable-latency, RCC-052-clock-disable-latency, RCC-112-extra-enable-latency,
//! RCC-113-extra-disable-latency).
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

const FLASH_MEM: u32 = 0x0800_0000;
const RCC: u32 = u585::RCC.base.get();
const AHB1ENR: u32 = RCC + 0x88;
/// `FLASHEN`, bit 8 of `RCC_AHB1ENR`.
const FLASHEN: u32 = 1 << 8;
/// `FLASH_ACR`: `LATENCY` (bits 3:0) is writable and resets to 0.
const ACR: u32 = u585::FLASH.base.get();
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
    let mut image: Vec<u8> = [
        0x2001_0000,
        FLASH_MEM + 0x11,
        FLASH_MEM + 0x11,
        FLASH_MEM + 0x11,
    ]
    .iter()
    .flat_map(|w: &u32| w.to_le_bytes())
    .collect();
    image.extend(0xE7FE_u16.to_le_bytes());
    assert!(board.machine().write_memory(FLASH_MEM, &image));
    let end = SimDuration::from_ps((ops.len() as u64 + 2) * STEP);
    board.machine().run_for(end).unwrap();
    board.machine().probe::<Script>(id).unwrap().reads.clone()
}

/// `FLASH_ACR` works at reset, reads 0 and drops writes with `FLASHEN` cleared (RCC-054-board-clock-wiring) and keeps
/// its stored value, which reads back after the set.
#[test]
fn the_flash_registers_follow_flashen() {
    let got = run(&[
        Op::Write(ACR, 3),
        Op::Read(ACR),
        Op::Write(AHB1ENR, 0),
        Op::Read(ACR),
        Op::Write(ACR, 5),
        Op::Write(AHB1ENR, FLASHEN),
        Op::Read(ACR),
    ]);
    assert_eq!(got, [3, 0, 3]);
}
