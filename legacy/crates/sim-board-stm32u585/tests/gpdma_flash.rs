//! GPDMA1 reaches the main flash through each of its master ports on the bench board: the bus matrix's FLASH row is
//! reached from C-AHB and both GPDMA1 ports (RM0456 r7 Figure 1 p.131, §2.1.1-2.1.13 p.131-133;
//! `specs/planned/reactive-state/hardware-facts.md` "Bus matrix and interconnects"). A probe enables GPDMA1 in the
//! RCC and programs channel 0 to copy one flash word to SRAM1 by software request, with `SAP` and `DAP` naming the
//! port (RM0456 r7 §17.8.10 p.743-744), one register write every 8 bus cycles (2 µs at the 4 MHz reset clock tree).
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

const FLASH_MEM: u32 = 0x0800_0000;
/// The flash word the channel copies, and its value.
const SOURCE: u32 = FLASH_MEM + 0x100;
const VALUE: u32 = 0xC0FF_EE01;
/// The SRAM1 word the channel writes.
const DEST: u32 = 0x2000_1000;
/// `RCC_AHB1ENR` with its reset value and `GPDMA1EN`, bit 0 [RM0456 r7 §11.8.29].
const AHB1ENR: u32 = u585::RCC.base.get() + 0x88;
const AHB1ENR_RESET: u32 = 0xD000_0100;
const GPDMA1EN: u32 = 1;
/// The registers of channel 0 [RM0456 r7 §17.8]: `C0CR`, `C0TR1`, `C0TR2`, `C0BR1`, `C0SAR`, `C0DAR`.
const C0: u32 = u585::GPDMA1.base.get() + 0x50;
const CR: u32 = C0 + 0x14;
const TR1: u32 = C0 + 0x40;
const TR2: u32 = C0 + 0x44;
const BR1: u32 = C0 + 0x48;
const SAR: u32 = C0 + 0x4C;
const DAR: u32 = C0 + 0x50;
/// `CxTR1`: word source and destination, both incremented; `SAP` and `DAP`, port 1 for the source reads and the
/// destination writes.
const TR1_WORDS: u32 = (1 << 19) | (2 << 16) | (1 << 3) | 2;
const SAP: u32 = 1 << 14;
const DAP: u32 = 1 << 30;
/// `CxTR2.SWREQ` and `CxCR.EN`.
const SWREQ: u32 = 1 << 9;
const EN: u32 = 1;
/// One step of the probe's script: 8 bus cycles of 250 ns.
const STEP: u64 = 2_000_000;

/// The probe: the register writes at `(k + 1) * STEP`.
struct Script {
    writes: Vec<(u32, u32)>,
}

impl Script {
    fn wake_after(&self, t: &mut dyn DebugAccess) {
        let next = t.now().as_ps() / STEP + 1;
        if usize::try_from(next).unwrap() <= self.writes.len() {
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
                let (addr, value) = self.writes[k];
                t.write(Addr::new(addr), &value.to_le_bytes()).unwrap();
                self.wake_after(t);
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

/// The word at [`DEST`] after channel 0 copied [`SOURCE`] with the extra `CxTR1` bits `ports`, on a fresh `Bench`
/// board whose core runs `b .`.
fn copied(ports: u32) -> u32 {
    let writes = vec![
        (AHB1ENR, AHB1ENR_RESET | GPDMA1EN),
        (TR1, TR1_WORDS | ports),
        (TR2, SWREQ),
        (BR1, 4),
        (SAR, SOURCE),
        (DAR, DEST),
        (CR, EN),
    ];
    let steps = writes.len() as u64;
    let (mut board, _) = Board::with_probe(
        Bench::new(),
        MemConsole::new(),
        EngineConfig::default(),
        Script { writes },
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
    let m = board.machine();
    assert!(m.write_memory(FLASH_MEM, &image));
    assert!(m.write_memory(SOURCE, &VALUE.to_le_bytes()));
    m.run_for(SimDuration::from_ps((steps + 4) * STEP)).unwrap();
    let mut word = [0; 4];
    assert!(m.read_memory(DEST, &mut word));
    u32::from_le_bytes(word)
}

/// Channel 0 reads the flash word on port 0 and writes it to SRAM1 on port 0.
#[test]
fn gpdma1_copies_a_flash_word_through_port_0() {
    assert_eq!(copied(0), VALUE);
}

/// Channel 0 reads the flash word on port 1 (`SAP`) and writes it to SRAM1 on port 1 (`DAP`).
#[test]
fn gpdma1_copies_a_flash_word_through_port_1() {
    assert_eq!(copied(SAP | DAP), VALUE);
}
