//! A probe plugged into the real board at construction (`Board::with_probe`, A-board-probe): it makes MMIO accesses
//! at exact instants through `DebugAccess` and the test reads its log back through `Machine::probe`. The board is
//! the bench assembly with an idle core on the 4 MHz reset clock tree (one bus cycle k = 250 ns); the accesses go
//! over the same bus path and policies as the core's (debug master).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_machine::{EngineConfig, Interest, ProbeId, Tap};
use sim_periph::access::MasterPort;
use sim_periph::{Instant, SimDuration};
use sim_periph_stm32::u585;
use sim_semihost::MemConsole;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

const FLASH: u32 = 0x0800_0000;
const AHB2ENR1: u32 = u585::RCC.base.get() + 0x8C;
const GPIOA_ODR: u32 = u585::GPIOA.base.get() + 0x14;
/// One bus cycle at the reset clock tree, in ps.
const K: u64 = 250_000;
/// `RCC_AHB2ENR1` reset value (SVD) and its `GPIOAEN` bit.
const AHB2ENR1_RESET: u32 = 0xC000_0000;
const GPIOAEN: u32 = 1;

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

/// An idle core (`b .`) in flash, the board's probes: semihosting, then `Script` running `ops`.
fn board(ops: Vec<(u64, Op)>) -> (Board<MemConsole>, ProbeId) {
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
    (board, id)
}

#[test]
fn a_probe_on_the_board_accesses_registers_at_exact_instants() {
    let ops = vec![
        (2 * K, Op::Read(AHB2ENR1)),
        (4 * K, Op::Write(AHB2ENR1, AHB2ENR1_RESET | GPIOAEN)),
        (8 * K, Op::Read(AHB2ENR1)),
        (12 * K, Op::Write(GPIOA_ODR, 0xA5)),
        (16 * K, Op::Read(GPIOA_ODR)),
    ];
    let (mut board, id) = board(ops);
    board
        .machine()
        .run_for(SimDuration::from_ps(20 * K))
        .unwrap();
    let script = board.machine().probe::<Script>(id).unwrap();
    assert_eq!(
        script.reads,
        [
            (2 * K, AHB2ENR1, AHB2ENR1_RESET),
            (8 * K, AHB2ENR1, AHB2ENR1_RESET | GPIOAEN),
            (16 * K, GPIOA_ODR, 0xA5),
        ]
    );
}

/// A word of SRAM1, on S-AHB by the core's port rule, and `CPUID` in the core's private part (the PPB)
/// [RM0456 r7 Table 1 p.129, §2.1.3 p.132] [PM0264 r8 §2.3.1 p.21].
const SRAM: u32 = 0x2000_0100;
const CPUID: u32 = 0xE000_ED00;
/// `CPUID` of the Cortex-M33 r1p0 [100230 r1p0-08 §3.5 p.41].
const CPUID_R1P0: u32 = 0x411F_D210;

/// A debugger's accesses through `Board::with_probe`'s probe take the core's path by its port rule: a write and a read
/// of SRAM reach the memory through S-AHB's list, where a tap sees each issued on the debugger's own port with the
/// debug attribute, and a read of `CPUID` reaches the core's private part.
#[test]
fn a_gdb_read_takes_the_core_path() {
    let ops = vec![
        (2 * K, Op::Write(SRAM, 0x1234_5678)),
        (4 * K, Op::Read(SRAM)),
        (6 * K, Op::Read(CPUID)),
    ];
    let (mut board, id) = board(ops);
    let m = board.machine();
    m.add_tap(Tap {
        range: SRAM..SRAM + 4,
        interest: Interest::Accesses,
        master: None,
    });
    m.run_for(SimDuration::from_ps(8 * K)).unwrap();
    let reads = &m.probe::<Script>(id).unwrap().reads;
    assert_eq!(
        *reads,
        [(4 * K, SRAM, 0x1234_5678), (6 * K, CPUID, CPUID_R1P0)]
    );
    let (debugger, hits) = (m.debugger_port(), m.take_tap_hits());
    let seen: Vec<(bool, bool)> = (hits.iter())
        .map(|hit| {
            let attrs = hit.request.attrs();
            (MasterPort::from(attrs.master) == debugger, attrs.debug)
        })
        .collect();
    assert_eq!(seen, [(true, true); 2], "the write and the read: {hits:?}");
}

#[test]
fn semihosting_stays_reachable_next_to_the_extra_probe() {
    let (mut board, id) = board(Vec::new());
    board.machine().run_for(SimDuration::from_ps(K)).unwrap();
    assert!(board.machine().probe::<Script>(id).is_some());
    assert!(
        board
            .machine()
            .probe::<Script>(id)
            .unwrap()
            .reads
            .is_empty(),
        "no ops, no reads"
    );
    assert!(board.semihosting().exit().is_none());
}
