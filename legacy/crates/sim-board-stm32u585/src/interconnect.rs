//! The U585's interconnect (`specs/planned/reactive-state/hardware-facts.md` "Bus matrix and interconnects"): the bus
//! matrix with the masters' ports as inputs, the SRD matrix behind it, the memories, and the peripheral buses, as far
//! as the boards place targets.
//!
//! ```text
//!  core C-AHB ─┐                ┌─► FLASH ─────────────────────────────► flash
//!  core S-AHB ─┤                ├─► SRAM1-3 ───────────────────────────► sram1_3
//!  GPDMA1 P0 ──┼─► BusMatrix ───┼─► AHB1 ─► Bus ahb1 ─┬─► [APB1 bridge] ─► Bus apb1 ─► windows
//!  GPDMA1 P1 ──┘                │                     ├─► [APB2 bridge] ─► Bus apb2 ─► windows
//!                               │                     └─► windows
//!                               ├─► AHB2 ─► Bus ahb2 ───► windows
//!                               └─► SRD ──► BusMatrix srd ─┬─► SRAM4 ──► sram4
//!                                                          └─► Bus ahb3 ─┬─► [APB3 bridge] ─► Bus apb3 ─► windows
//!                                                                        └─► windows
//! ```
//!
//! The matrix rows and who reaches them follow RM0456 r7 Figure 1 p.131 and §2.1.1-2.1.13 p.131-133: the core's
//! C-AHB and the two GPDMA1 ports reach FLASH, S-AHB never does; S-AHB and the GPDMA1 ports reach SRAM1-3, AHB1,
//! AHB2, and SRD (the core's port rule never issues an address at or above `0x2000_0000` on C-AHB, and the code
//! alias of SRAM1-3 at `0x0A00_0000` isn't placed). The SRD matrix is a second interconnect with the main matrix as
//! one of its masters (§2.1.13 p.133, Figure 2 p.134); LPDMA1, its other master, is a Default Stub without master
//! ports. Every APB bus sits behind its AHB-to-APB bridge (`ApbBridge`, §2.1.12 p.133), the middleware of its input
//! from its AHB bus. Each bus holds its nonsecure and its secure range (IDAU secure aliases at `+0x1000_0000`).

use std::iter;
use std::ops::Range;

use sim_board::CortexM33;
use sim_cortex_m::CorePort;
use sim_machine::{Bus, BusInput, BusMatrix, BusOutput, Composite, Memory, MemoryBlock};
use sim_periph_stm32::bus::ApbBridge;
use sim_periph_stm32::gpdma::{Gpdma, GpdmaPort};
use sim_types::Window;

use crate::{AHB, APB};

/// Main flash, 2 Mbytes in the nonsecure code alias (crates/sim-board-stm32u585/spec/ref/memory-map.md §1).
const FLASH: Range<u32> = 0x0800_0000..0x0820_0000;

/// SRAM1-3, one contiguous block of 768 Kbytes on the system bus (memory-map.md §1).
const SRAM1_3: Range<u32> = 0x2000_0000..0x200C_0000;

/// SRAM4, 16 Kbytes in the SRD domain, reachable through the system bus only (memory-map.md §1).
const SRAM4: Range<u32> = 0x2800_0000..0x2800_4000;

/// The indexes of the buses in [`APB`] and [`AHB`]: the first of each bus, its secure range three behind it.
const BUS1: usize = 0;
const BUS2: usize = 1;
const BUS3: usize = 2;
const SECURE: usize = 3;

/// The size of `range`.
const fn size(range: &Range<u32>) -> u32 {
    range.end - range.start
}

/// The addresses of `first` up to the end of `last`.
const fn span(first: &Range<u32>, last: &Range<u32>) -> Range<u32> {
    first.start..last.end
}

/// The bus matrix and the SRD matrix behind it, with the masters' ports as the matrix's inputs.
#[derive(Composite, Debug)]
pub(crate) struct Matrices {
    matrix: BusMatrix,
    srd: BusMatrix,
}

/// The memories of every board: main flash, SRAM1-3, and SRAM4.
pub(crate) type Memories = [MemoryBlock; 3];

impl Matrices {
    /// The matrices with the core's ports and, on a board with GPDMA1, its two ports as the matrix's inputs, the
    /// memories ([`FLASH`], [`SRAM1_3`], [`SRAM4`]) as their outputs, and the peripheral buses `buses` behind them,
    /// if the board has peripherals.
    pub(crate) fn new(
        core: &CortexM33,
        gpdma1: Option<&Gpdma>,
        buses: Option<&Peripherals>,
    ) -> (Self, Memories) {
        let (matrix, srd) = (BusMatrix::new(), BusMatrix::new());
        let c_ahb = matrix.input(core.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        let dma: Vec<BusInput<'_>> = (gpdma1.into_iter())
            .flat_map(|g| [GpdmaPort::P0, GpdmaPort::P1].map(|p| matrix.input(g.port(p))))
            .collect();
        let code_reach = || iter::once(c_ahb).chain(dma.iter().copied());
        let system_reach = || iter::once(s_ahb).chain(dma.iter().copied());
        let flash = MemoryBlock::new(Memory::flash(size(&FLASH)));
        let sram1_3 = MemoryBlock::new(Memory::ram(size(&SRAM1_3)));
        let sram4 = MemoryBlock::new(Memory::ram(size(&SRAM4)));
        matrix.output(FLASH).to(&flash).from(code_reach());
        matrix.output(SRAM1_3).to(&sram1_3).from(system_reach());
        matrix.output(SRAM4).to(&srd).from(system_reach());
        srd.output(SRAM4).to(&sram4);
        if let Some(buses) = buses {
            for (range, bus) in buses.rows() {
                matrix.output(range).to(bus).from(system_reach());
            }
            for range in Peripherals::srd() {
                matrix.output(range.clone()).to(&srd).from(system_reach());
                srd.output(range).to(&buses.ahb3);
            }
        }
        drop((c_ahb, s_ahb, dma));
        (Self { matrix, srd }, [flash, sram1_3, sram4])
    }
}

/// The peripheral buses: AHB1 with APB1 and APB2 behind it, AHB2, and AHB3 with APB3 behind it, each APB bus behind
/// its bridge.
#[derive(Composite, Debug)]
pub(crate) struct Peripherals {
    ahb1: Bus,
    ahb2: Bus,
    ahb3: Bus,
    apb1: Bus,
    apb2: Bus,
    apb3: Bus,
    apb1_bridge: ApbBridge,
    apb2_bridge: ApbBridge,
    apb3_bridge: ApbBridge,
}

impl Peripherals {
    /// The buses, each APB bus with its bridge on its input from its AHB bus and its ranges as that bus's outputs.
    pub(crate) fn new() -> Self {
        let buses = Self {
            ahb1: Bus::new(),
            ahb2: Bus::new(),
            ahb3: Bus::new(),
            apb1: Bus::new(),
            apb2: Bus::new(),
            apb3: Bus::new(),
            apb1_bridge: ApbBridge::default(),
            apb2_bridge: ApbBridge::default(),
            apb3_bridge: ApbBridge::default(),
        };
        let behind = [
            (&buses.apb1, &buses.ahb1, &buses.apb1_bridge, BUS1),
            (&buses.apb2, &buses.ahb1, &buses.apb2_bridge, BUS2),
            (&buses.apb3, &buses.ahb3, &buses.apb3_bridge, BUS3),
        ];
        for (apb, ahb, bridge, at) in behind {
            apb.input(ahb).with(bridge.middleware());
            for range in [&APB[at], &APB[at + SECURE]] {
                ahb.output(range.clone()).to(apb);
            }
        }
        buses
    }

    /// The matrix's rows to AHB1 (with APB1 and APB2) and AHB2, nonsecure and secure, each with its bus.
    fn rows(&self) -> [(Range<u32>, &Bus); 4] {
        let ahb1 = |at: usize| span(&APB[BUS1 + at], &AHB[BUS1 + at]);
        [
            (ahb1(0), &self.ahb1),
            (AHB[BUS2].clone(), &self.ahb2),
            (ahb1(SECURE), &self.ahb1),
            (AHB[BUS2 + SECURE].clone(), &self.ahb2),
        ]
    }

    /// The matrix's row to the SRD matrix in the peripheral region, AHB3 with APB3, nonsecure and secure.
    fn srd() -> [Range<u32>; 2] {
        [
            span(&APB[BUS3], &AHB[BUS3]),
            span(&APB[BUS3 + SECURE], &AHB[BUS3 + SECURE]),
        ]
    }

    /// The bus that holds `addr`: an APB bus, else an AHB bus.
    fn bus(&self, addr: u32) -> Option<&Bus> {
        let apb = [&self.apb1, &self.apb2, &self.apb3];
        let ahb = [&self.ahb1, &self.ahb2, &self.ahb3];
        let buses = (APB.iter().zip(apb.iter().cycle())).chain(AHB.iter().zip(ahb.iter().cycle()));
        let mut holding = buses.filter(|(range, _)| range.contains(&addr));
        holding.next().map(|(_, bus)| *bus)
    }

    /// Where a board places a peripheral window: the output over `window` on the peripheral bus that holds its base.
    /// Every window a board places lies in the peripheral region, which the buses tile
    /// (`the_buses_tile_the_peripheral_region`).
    ///
    /// # Panics
    /// For a window whose base no bus holds: a board's fixed description that can't build.
    pub(crate) fn output(&self, window: Window) -> BusOutput<'_> {
        let range = window.base.get()..window.base.get() + window.size;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: board-description-builds (every window a board places lies in the \
                      peripheral region the buses tile)"
        )]
        let bus = self
            .bus(range.start)
            .expect("a board's window lies on a peripheral bus");
        bus.output(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_machine::Machine;
    use sim_periph_stm32::u585_stubs::crc::Crc;

    /// A core with the memories and the peripheral buses, and a stub at a window of `window`.
    #[derive(Composite, Debug)]
    struct Placed {
        core: CortexM33,
        flash: MemoryBlock,
        sram1_3: MemoryBlock,
        sram4: MemoryBlock,
        matrices: Matrices,
        buses: Peripherals,
        crc: Crc,
    }

    /// The windows the core's ports reach of a stub [`Peripherals::output`] places at `window`.
    fn placed(window: Window) -> Vec<(u32, u32)> {
        let core = crate::core();
        let buses = Peripherals::new();
        let (matrices, [flash, sram1_3, sram4]) = Matrices::new(&core, None, Some(&buses));
        let crc = Crc::default();
        buses.output(window).to(&crc);
        let placed = Placed {
            core,
            flash,
            sram1_3,
            sram4,
            matrices,
            buses,
            crc,
        };
        let m = Machine::build(&placed).unwrap();
        let crc = m.parts().find(|p| p.name == "crc").unwrap();
        crc.windows().map(|w| (w.base, w.size)).collect()
    }

    /// A window of `0x400` bytes at `base`.
    fn at(base: u32) -> Window {
        Window {
            base: sim_types::Addr::new(base),
            size: 0x400,
        }
    }

    /// A window on a peripheral bus is reached through it: on AHB1, and on APB2 behind its bridge.
    #[test]
    fn a_window_goes_on_the_bus_that_holds_it() {
        assert_eq!(placed(at(0x4002_3000)), [(0x4002_3000, 0x400)], "AHB1");
        assert_eq!(placed(at(0x4001_3800)), [(0x4001_3800, 0x400)], "APB2");
        let buses = Peripherals::new();
        assert!(
            buses
                .bus(0x4002_3000)
                .is_some_and(|b| std::ptr::eq(b, &raw const buses.ahb1))
        );
        assert!(
            buses
                .bus(0x4001_3800)
                .is_some_and(|b| std::ptr::eq(b, &raw const buses.apb2))
        );
        assert!(buses.bus(0x6000_0000).is_none());
    }

    /// A window outside the peripheral region is on no bus: a board that places one is a description that can't
    /// build (`board-description-builds`).
    #[test]
    #[should_panic(expected = "a board's window lies on a peripheral bus")]
    fn a_window_off_the_buses_is_a_board_that_cant_build() {
        placed(at(0x6000_0000));
    }

    /// The buses tile the peripheral region `0x4000_0000-0x5FFF_FFFF` without a gap, and the matrix's rows to them
    /// cover it whole (memory-map.md §4).
    #[test]
    fn the_buses_tile_the_peripheral_region() {
        let tiled = |mut ranges: Vec<Range<u32>>| {
            ranges.sort_by_key(|r| r.start);
            let joined = ranges.windows(2).all(|w| w[0].end == w[1].start);
            (ranges[0].start, ranges[ranges.len() - 1].end, joined)
        };
        let region = (0x4000_0000, 0x6000_0000, true);
        assert_eq!(tiled(APB.iter().chain(&AHB).cloned().collect()), region);
        let buses = Peripherals::new();
        let rows = (buses.rows().into_iter().map(|(r, _)| r)).chain(Peripherals::srd());
        assert_eq!(tiled(rows.collect()), region);
    }
}
