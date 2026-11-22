//! The board-independent part of the board crates: the [`Assembly`] a [`Board`] runs, the [`Board`] (a machine with
//! semihosting as the debug probe), the core with its power and reset ([`CortexM33`]), and the command line ([`cli`],
//! [`main_with`]) with its GDB socket. The boards themselves are
//! in `sim-board-stm32u585` (the `STM32U585` chip) and `sim-board-armcm33` (the generic `ARMCM33` reference
//! machine).
#![forbid(unsafe_code)]

mod cli;
mod gdb_front;
#[cfg(test)]
mod tiny;

pub use cli::{Interrupt, Outcome, cli, cli_signaled, cli_until, main_with};
pub use gdb_front::{GdbSocket, Replies};

use std::fmt;
use std::marker::PhantomData;

use sim_cortex_m::{CortexM, CortexMSpec, IrqLines, PriorityBits, VectorTable};
use sim_loader::{Image, LoadError, LoadTarget};
use sim_machine::{
    BuildOptions, Component, Composite, EngineConfig, ImageKind, Machine, ProbeId, Recorder,
};
use sim_periph::{Freq, Power, SimDuration};
use sim_periph_generic::{ResetController, Supply};
use sim_semihost::{Config, Console, Semihosting};
use sim_types::{Addr, Probe};

/// How long the reset controller holds the system reset line after a reset request: the minimum reset pulse that
/// the U585's pulse generator guarantees for an internal reset source [RM0456 r7 §11.3.2 p.484].
const RESET_PULSE: SimDuration = SimDuration::from_ps(20_000_000);

/// A board description that a [`Board`] runs and the command line ([`cli`]) builds once per run; [`Default`] is the
/// description at the reset clocks.
pub trait Assembly: Component + Default + 'static {
    /// The binary that runs it.
    const PROGRAM: &'static str;

    /// What the binary does, the sentence below the usage line of its `--help`.
    const ABOUT: &'static str;

    /// The description, with the fixed clocks `(hclk, systick_ref)` of the command line's `--hclk=` instead of the
    /// reset values if given; `None` if the RCC model clocks it (it has no fixed clocks).
    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self>;
}

/// A Cortex-M33 with its power and reset.
///
/// The parts: the core, the board supply (always on) that powers it, and the system reset controller, which its
/// `SYSRESETREQ` triggers and whose reset line resets it (the other models of the board may join that line,
/// `reset.sys_rst()`).
///
/// The board wires the core's two clocks like any part's, and its interconnect takes the core's master ports
/// `cpu.port(CorePort::CAhb)` and `cpu.port(CorePort::SAhb)` as inputs; a board with parts on the external private
/// peripheral bus (PPB) wires `cpu.port(CorePort::Eppb)` to a bus of its own, and one without leaves it unconnected.
/// The core's private part, the internal PPB with the core's registers, is inside the core, on no port:
///
/// ```
/// use sim_board::CortexM33;
/// use sim_cortex_m::{CorePort, CortexM, IrqLines, PriorityBits, VectorTable};
/// use sim_machine::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
/// use sim_periph::Freq;
/// use sim_periph_generic::FixedClock;
///
/// #[derive(Composite)]
/// struct Chip {
///     clock: FixedClock,
///     core: CortexM33,
///     ram: MemoryBlock,
///     matrix: BusMatrix,
/// }
///
/// let clock = FixedClock::builder().freq(Freq::hz(25_000_000).unwrap()).build();
/// let core = CortexM33::builder()
///     .irq_lines(IrqLines::of::<32>())
///     .priority_bits(PriorityBits::of::<3>())
///     .boot(VectorTable::of::<0x2000_0000>())
///     .build();
/// clock.clock().to(core.cpu.processor_clock());
/// clock.clock().to(core.cpu.reference_clock());
/// let matrix = BusMatrix::new();
/// matrix.input(core.cpu.port(CorePort::CAhb));
/// let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
/// // The core's port rule gives the addresses from 0x2000_0000 on to S-AHB.
/// let ram = MemoryBlock::new(Memory::ram(0x1_0000));
/// matrix.output(0x2000_0000..0x2001_0000).to(&ram).from([s_ahb]);
/// let machine = Machine::build(&Chip { clock, core, ram, matrix }).unwrap();
/// let cpu = machine.parts().find(|p| p.name == "core.cpu").unwrap();
/// assert_eq!(cpu.model, std::any::type_name::<CortexM>());
/// ```
#[derive(Composite, Debug)]
pub struct CortexM33 {
    /// The core.
    pub cpu: CortexM,
    /// The supply of the core, always on.
    pub vdd: Supply,
    /// The system reset controller: a reset request holds its reset line for 20 µs.
    pub reset: ResetController,
}

impl CortexM33 {
    /// The builder: [`CortexM33Builder::build`] exists once the interrupt lines, the priority bits, and the boot
    /// address are set, since no value of them is right for every chip.
    #[must_use]
    pub const fn builder() -> CortexM33Builder {
        CortexM33Builder {
            irq_lines: (),
            priority_bits: (),
            boot: (),
        }
    }
}

/// The builder of a [`CortexM33`]; `I`, `P`, and `B` are `()` until [`CortexM33Builder::irq_lines`],
/// [`CortexM33Builder::priority_bits`], and [`CortexM33Builder::boot`] set them.
#[derive(Clone, Copy, Debug)]
pub struct CortexM33Builder<I = (), P = (), B = ()> {
    irq_lines: I,
    priority_bits: P,
    boot: B,
}

impl<P, B> CortexM33Builder<(), P, B> {
    /// The number of external interrupt lines.
    #[must_use]
    pub fn irq_lines(self, irq_lines: IrqLines) -> CortexM33Builder<IrqLines, P, B> {
        CortexM33Builder {
            irq_lines,
            priority_bits: self.priority_bits,
            boot: self.boot,
        }
    }
}

impl<I, B> CortexM33Builder<I, (), B> {
    /// The implemented bits of a priority field.
    #[must_use]
    pub fn priority_bits(
        self,
        priority_bits: PriorityBits,
    ) -> CortexM33Builder<I, PriorityBits, B> {
        CortexM33Builder {
            irq_lines: self.irq_lines,
            priority_bits,
            boot: self.boot,
        }
    }
}

impl<I, P> CortexM33Builder<I, P, ()> {
    /// The boot address of the vector table (the reset value of `VTOR`).
    #[must_use]
    pub fn boot(self, boot: VectorTable) -> CortexM33Builder<I, P, VectorTable> {
        CortexM33Builder {
            irq_lines: self.irq_lines,
            priority_bits: self.priority_bits,
            boot,
        }
    }
}

impl CortexM33Builder<IrqLines, PriorityBits, VectorTable> {
    /// The core ([`CortexMSpec::m33`] of the three values), its supply, and its reset controller, wired.
    #[must_use]
    pub fn build(self) -> CortexM33 {
        let spec = CortexMSpec::m33(self.irq_lines, self.priority_bits, self.boot);
        let cpu = CortexM::builder().spec(spec).build();
        let vdd = Supply::builder().initial(Power::On).build();
        let reset = ResetController::builder().hold(RESET_PULSE).build();
        vdd.power().to(cpu.power());
        cpu.sysresetreq().to(reset.request());
        reset.sys_rst().to(cpu.reset());
        CortexM33 { cpu, vdd, reset }
    }
}

/// A machine of an [`Assembly`], with semihosting on console `C` as the debug probe.
///
/// The core leaves
/// reset at the first run and boots from the vector table at the board's `VTOR` (the U585's `0x0800_0000`, as with
/// the default boot option bytes). A system reset request of the core (`AIRCR.SYSRESETREQ`) asserts the system reset
/// line for 20 µs (the minimum internal reset pulse, RM0456 r7 §11.3.2 p.484); the core and every peripheral model
/// are on that line.
pub struct Board<C> {
    machine: Machine,
    semihosting: ProbeId,
    console: PhantomData<fn() -> C>,
}

impl<C> fmt::Debug for Board<C> {
    /// The machine and the semihosting probe's id; the console is held by the probe.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Board")
            .field("machine", &self.machine)
            .field("semihosting", &self.semihosting)
            .finish()
    }
}

impl<C: Console + Send + 'static> Board<C> {
    /// The machine `assembly` describes, before any firmware is loaded (flash reads as zero).
    #[must_use]
    pub fn new(assembly: impl Assembly, console: C) -> Self {
        Self::with_jit(assembly, console, EngineConfig::default())
    }

    /// The machine `assembly` describes with JIT options `jit` (e.g. the execution mode), before any firmware is
    /// loaded.
    ///
    /// # Panics
    /// Never: both descriptions are fixed and pass the build's checks (tested).
    #[must_use]
    pub fn with_jit(assembly: impl Assembly, console: C, jit: EngineConfig) -> Self {
        Self::build(assembly, console, jit, |_| ()).0
    }

    /// [`Board::with_jit`] with the recorder `recorder` ([`BuildOptions::profiler`]): what the machine counts and
    /// profiles from build on, read through [`Machine::profiler`].
    ///
    /// # Panics
    /// Never: both descriptions are fixed and pass the build's checks (tested).
    #[must_use]
    pub fn with_recorder(
        assembly: impl Assembly,
        console: C,
        jit: EngineConfig,
        recorder: Recorder,
    ) -> Self {
        Self::build(assembly, console, jit, |o| o.profiler(recorder)).0
    }

    /// [`Board::with_recorder`] with the register image off for each of `kinds` ([`BuildOptions::image_off`]): an
    /// inspection seam of the differential tests, which compare it with the image on.
    ///
    /// # Panics
    /// Never: both descriptions are fixed and pass the build's checks (tested).
    #[doc(hidden)]
    #[must_use]
    pub fn with_image_off(
        assembly: impl Assembly,
        console: C,
        jit: EngineConfig,
        recorder: Recorder,
        kinds: &[ImageKind],
    ) -> Self {
        let off = |o: &mut BuildOptions| {
            o.profiler(recorder);
            for &kind in kinds {
                o.image_off(kind);
            }
        };
        Self::build(assembly, console, jit, off).0
    }

    /// [`Board::with_jit`] with one more probe, plugged in after semihosting (probes are asked in attach order),
    /// e.g. a test probe or a GDB server that makes exact-instant accesses through `DebugAccess`. Returns the
    /// probe's id for [`Machine::probe`].
    ///
    /// # Panics
    /// Never: both descriptions are fixed and pass the build's checks (tested).
    #[must_use]
    pub fn with_probe(
        assembly: impl Assembly,
        console: C,
        jit: EngineConfig,
        probe: impl Probe,
    ) -> (Self, ProbeId) {
        Self::build(assembly, console, jit, |o| o.probe(probe))
    }

    /// The machine `assembly` describes with JIT options `jit` and semihosting on `console`; `extra` adds the
    /// caller's probes to the options after semihosting, its result (their ids) is returned with the board. The
    /// description is dropped once built (machine-description.md "Concepts").
    pub(crate) fn build<T>(
        assembly: impl Component,
        console: C,
        jit: EngineConfig,
        extra: impl FnOnce(&mut BuildOptions) -> T,
    ) -> (Self, T) {
        let mut options = BuildOptions::new();
        options.jit(jit);
        let semihosting = options.probe(Semihosting::new(Config::default(), console));
        let extra = extra(&mut options);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: board-description-builds (a fixed description without overlaps or \
                      fan-in always builds)"
        )]
        let machine = Machine::build_with(&assembly, options).expect("the U585 machine builds");
        drop(assembly);
        let board = Self {
            machine,
            semihosting,
            console: PhantomData,
        };
        (board, extra)
    }

    /// Writes `image` into flash and SRAM as a flash programmer would: each segment's file bytes at its
    /// physical address, zeros up to its memory size where it runs from (startup code copies `.data`).
    /// The ELF entry point is not used: the core starts from the reset vector.
    ///
    /// # Errors
    /// [`LoadError::OutOfRange`] for the first write that reaches beyond flash and SRAM (the segments before
    /// it are loaded).
    pub fn load(&mut self, image: &Image) -> Result<(), LoadError> {
        image.load_into(&mut Loader(&mut self.machine))
    }

    /// The machine, to run and inspect it.
    pub const fn machine(&mut self) -> &mut Machine {
        &mut self.machine
    }

    /// The semihosting probe (console output, exit request, host-side error).
    ///
    /// # Panics
    /// Never: every constructor of the board plugged it in with this console type.
    #[must_use]
    pub fn semihosting(&self) -> &Semihosting<C> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: probe-typed-id (`build` plugs in a `Semihosting<C>` as this probe id)"
        )]
        self.machine
            .probe(self.semihosting)
            .expect("Board::build plugs in a Semihosting<C> probe")
    }
}

/// The machine's memory as an image loader's target.
struct Loader<'a>(&'a mut Machine);

impl LoadTarget for Loader<'_> {
    type Error = LoadError;

    fn write(&mut self, addr: Addr, bytes: &[u8]) -> Result<(), LoadError> {
        if self.0.write_memory(addr.get(), bytes) {
            Ok(())
        } else {
            Err(LoadError::OutOfRange {
                paddr: addr,
                size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tiny::Tiny;
    use sim_machine::{Exit, Interest, Tap};
    use sim_periph::access::MasterPort;
    use sim_semihost::MemConsole;

    #[test]
    fn the_reset_pulse_is_20_microseconds() {
        assert_eq!(RESET_PULSE.as_ps(), 20 * 1_000_000, "20 µs");
    }

    #[test]
    fn debug_shows_the_machine_and_the_probe() {
        let board = Board::new(Tiny::default(), MemConsole::new());
        let text = format!("{board:?}");
        assert!(text.starts_with("Board { machine: Machine {"), "{text}");
        assert!(text.ends_with("semihosting: ProbeId(0) }"), "{text}");
    }

    /// Thumb code at `0x0800_0008`, after the vector table: `SYS_WRITE0` of the string at [`TEXT`], then `SYS_EXIT`
    /// with `ADP_Stopped_ApplicationExit` (`movs r0, #4; ldr r1, [pc, #8]; bkpt 0xAB; movs r0, #0x18;
    /// ldr r1, [pc, #4]; bkpt 0xAB`, the two literals behind it).
    const SEMIHOSTING: [u16; 6] = [0x2004, 0x4902, 0xBEAB, 0x2018, 0x4901, 0xBEAB];
    /// Where the string is, in flash.
    const TEXT: u32 = 0x0800_0020;

    /// The semihosting probe of a board built by `Board::new` reads the guest's string through the debugger's port:
    /// a tap sees each of its reads issued on that port, with the debug attribute.
    #[test]
    fn semihosting_through_the_debugger_port() {
        let mut board = Board::new(Tiny::default(), MemConsole::new());
        let m = board.machine();
        let vectors = [0x2000_1000_u32, 0x0800_0009];
        let mut image: Vec<u8> = vectors.iter().flat_map(|w| w.to_le_bytes()).collect();
        image.extend(SEMIHOSTING.iter().flat_map(|h| h.to_le_bytes()));
        image.extend([TEXT, 0x2_0026].iter().flat_map(|w| w.to_le_bytes()));
        assert!(m.write_memory(0x0800_0000, &image));
        assert!(m.write_memory(TEXT, b"hi\n\0"));
        let tap = Tap {
            range: TEXT..TEXT + 4,
            interest: Interest::Accesses,
            master: None,
        };
        m.add_tap(tap);
        let exit = m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
        assert_eq!(exit, Exit::ProbeExit(0));
        let hits = m.take_tap_hits();
        let debugger = m.debugger_port();
        assert!(hits.len() >= 4, "the probe read the string: {hits:?}");
        for hit in &hits {
            let attrs = hit.request.attrs();
            assert_eq!(MasterPort::from(attrs.master), debugger, "{hit:?}");
            assert!(attrs.debug, "{hit:?}");
        }
        assert_eq!(board.semihosting().console().stdout, b"hi\n");
    }
}
