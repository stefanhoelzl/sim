//! Default Stub windows cover the whole RM0456 slot, not only the SVD register span (A-board-spec-debt part 2). A probe
//! drives the accesses on the board with no firmware, as `full_aliases_stubs`.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Board, Full};
use sim_machine::EngineConfig;
use sim_periph::{Instant, SimDuration};
use sim_semihost::MemConsole;
use sim_types::{Addr, DebugAccess, DebugEvent, Probe, ProbeAction};

const FLASH: u32 = 0x0800_0000;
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

/// A stubbed peripheral whose SVD block is only its register span: its nonsecure and secure base and the size of its
/// SVD `addressBlock` (`STM32U585.svd`, `sources/manifest.toml` `stm32u585-svd-dfp-3.2.0`; the `svd:` numbers are
/// its lines), and the size of its slot in the memory map (RM0456 r7 §2.3.2 Table 6 pp.145-149). Written here, not
/// taken from the generated stub tables.
struct Slot {
    ns: u32,
    sec: u32,
    svd_block: u32,
    size: u32,
}

const SLOTS: [Slot; 4] = [
    // RNG 0x420C0800 (svd:190600), SEC_RNG 0x520C0800 (svd:190773), block 0x14 (svd:190603); a 1-Kbyte slot.
    Slot {
        ns: 0x420C_0800,
        sec: 0x520C_0800,
        svd_block: 0x14,
        size: 0x400,
    },
    // PKA 0x420C2000 (svd:165515), SEC_PKA 0x520C2000 (svd:165667), block 0xC (svd:165518); an 8-Kbyte slot.
    Slot {
        ns: 0x420C_2000,
        sec: 0x520C_2000,
        svd_block: 0xC,
        size: 0x2000,
    },
    // OTG_FS 0x42040000 (svd:194978), SEC_OTG_FS 0x52040000 (svd:202390), block 0xE04 (svd:194981); a 512-Kbyte slot.
    Slot {
        ns: 0x4204_0000,
        sec: 0x5204_0000,
        svd_block: 0xE04,
        size: 0x8_0000,
    },
    // ADC12 0x42028300 (svd:189276), SEC_ADC12 0x52028300 (svd:189425), block 0xC (svd:189279); the rest of the
    // 1-Kbyte ADC1 slot at 0x4202_8000, which ADC12's common registers share from +0x300.
    Slot {
        ns: 0x4202_8300,
        sec: 0x5202_8300,
        svd_block: 0xC,
        size: 0x100,
    },
];

/// A stub covers its whole RM0456 slot (Table 6): an access inside the slot but beyond the SVD registers (the SVD
/// block of the RNG is 0x14 bytes of a 1-Kbyte slot) reads 0 and is ignored, at both windows, instead of a bus fault.
#[test]
fn a_stub_window_covers_the_whole_slot_beyond_its_registers() {
    let mut ops = Vec::new();
    for Slot {
        ns,
        sec,
        svd_block,
        size,
    } in SLOTS
    {
        // The slot's last word.
        let offset = size - 4;
        assert!(
            svd_block <= offset && offset < size,
            "past the SVD block, inside the slot"
        );
        for base in [ns, sec] {
            ops.extend([
                Op::Write(base + offset, 0xFFFF_FFFF),
                Op::Read(base + offset),
            ]);
        }
    }
    // One read per window, all 0 (the writes are ignored).
    assert_eq!(run(&ops), vec![0; 2 * SLOTS.len()]);
}
