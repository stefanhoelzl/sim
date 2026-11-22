//! The IDAU secure aliases with TZEN = 0 (memory-access.md "Aliases"): the RCC, GPIOA and USART1 answer at their
//! secure address as the same model (and the same bus-clock gate) as at the nonsecure one, a probe reaching both
//! through the debug master.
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
/// One bus cycle at the reset clock tree, in ps.
const K: u64 = 250_000;
const AHB2ENR1: u32 = 0x8C;
const APB2ENR: u32 = 0xA4;
const GPIOA_ODR: u32 = 0x14;
const USART1_CR1: u32 = 0;
const GPIOAEN: u32 = 1;
const USART1EN: u32 = 1 << 14;
const RXNEIE: u32 = 1 << 5;

/// Writes through the secure addresses at `K`, reads both addresses of each window at `10 K`.
struct Script {
    reads: Vec<(u32, u32)>,
}

fn word(t: &mut dyn DebugAccess, addr: u32) -> u32 {
    let mut b = [0; 4];
    t.read(Addr::new(addr), &mut b).unwrap();
    u32::from_le_bytes(b)
}

fn store(t: &mut dyn DebugAccess, addr: u32, v: u32) {
    t.write(Addr::new(addr), &v.to_le_bytes()).unwrap();
}

impl Probe for Script {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match (ev, t.now().as_ps()) {
            (DebugEvent::Attached, _) => t.wake_at(Instant::from_ps(K)),
            (DebugEvent::Wake, K) => {
                let rcc = u585::SEC_RCC.base.get();
                store(t, rcc + AHB2ENR1, 0xC000_0000 | GPIOAEN);
                store(t, rcc + APB2ENR, USART1EN);
                t.wake_at(Instant::from_ps(5 * K));
            }
            (DebugEvent::Wake, a) if a == 5 * K => {
                store(t, u585::SEC_GPIOA.base.get() + GPIOA_ODR, 0xA5);
                store(t, u585::SEC_USART1.base.get() + USART1_CR1, RXNEIE);
                t.wake_at(Instant::from_ps(10 * K));
            }
            (DebugEvent::Wake, _) => {
                for (ns, sec, off) in [
                    (u585::RCC.base, u585::SEC_RCC.base, AHB2ENR1),
                    (u585::GPIOA.base, u585::SEC_GPIOA.base, GPIOA_ODR),
                    (u585::USART1.base, u585::SEC_USART1.base, USART1_CR1),
                ] {
                    self.reads
                        .push((word(t, ns.get() + off), word(t, sec.get() + off)));
                }
            }
            _ => {}
        }
        ProbeAction::Continue
    }
}

#[test]
fn a_secure_alias_window_access_reaches_the_same_model() {
    let (mut board, id) = Board::with_probe(
        Bench::new(),
        MemConsole::new(),
        EngineConfig::default(),
        Script { reads: Vec::new() },
    );
    let mut image: Vec<u8> = [0x2001_0000, FLASH + 0x11, FLASH + 0x11, FLASH + 0x11]
        .iter()
        .flat_map(|w: &u32| w.to_le_bytes())
        .collect();
    image.extend(0xE7FE_u16.to_le_bytes());
    assert!(board.machine().write_memory(FLASH, &image));
    board
        .machine()
        .run_for(SimDuration::from_ps(20 * K))
        .unwrap();
    let reads = &board.machine().probe::<Script>(id).unwrap().reads;
    // Writes through the secure addresses are seen at both, and the reset-state RCC answers alike.
    assert_eq!(
        reads[..],
        [(0xC000_0001, 0xC000_0001), (0xA5, 0xA5), (RXNEIE, RXNEIE)]
    );
}
