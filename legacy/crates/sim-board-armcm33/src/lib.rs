//! The generic `ARMCM33` machine of the Arm CMSIS device family ([`Armcm33`]): the Cortex-M33 with the memory map of
//! the CMSIS-6 `CoreValidation` target (FVP layout), for firmware built for the `ARMCM33` device and not for the
//! STM32U585 (corpus/README.md "CMSIS-6 v6.4.0 `CoreValidation`").

#![forbid(unsafe_code)]

use std::ops::Range;

use sim_cortex_m::{CorePort, IrqLines, PriorityBits, VectorTable};
use sim_machine::{BusMatrix, Composite, Memory, MemoryBlock};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

use sim_board::{Assembly, CortexM33};

/// The core clock of the `ARMCM33` device: `SystemCoreClock` = 25 MHz (`system_ARMCM33.c`, `SYSTEM_CLOCK`); the
/// `SysTick` reference clock is the same.
const CORE_CLOCK: Freq = match Freq::hz(25_000_000) {
    Ok(f) => f,
    // compile-time: Rust has no non-zero integer literal, so `Freq::hz` checks the literal when the constant is
    // evaluated
    Err(_) => panic!("25 MHz is a valid frequency"),
};

/// ROM0 at 0 (2 MB) and RAM0 at `0x2000_0000` (128 KB) of the `CoreValidation` FVP target
/// (`CMSIS/CoreValidation/Layer/Target/CM33/regions_ARMCM33.h`).
const ROM0: Range<u32> = 0..2 << 20;
const RAM0: Range<u32> = 0x2000_0000..0x2000_0000 + (128 << 10);

/// The generic `ARMCM33` machine: the core of the device, clocked by a fixed clock, ROM0 and RAM0, no peripherals.
///
/// The core is that of `ARMCM33.h` (`Cortex_DFP`): 32 external interrupts (`Interrupt0..31`), `__NVIC_PRIO_BITS`
/// 3, the vector table at 0 (the FVP boot address), and the rest of the Cortex-M33 as [`CortexM33`] fixes it
/// (Armv8-M Mainline with the Floating-point Extension, 8 MPU regions, the `CPUID` of the r1p0). Both of its master
/// ports are inputs of one bus matrix, whose outputs are the two memories, each reached from the port the core's
/// port rule gives its addresses: ROM0, in the Code region, from C-AHB, and RAM0 from S-AHB.
#[derive(Composite, Debug)]
pub struct Armcm33 {
    clock: FixedClock,
    core: CortexM33,
    rom: MemoryBlock,
    ram: MemoryBlock,
    matrix: BusMatrix,
}

impl Armcm33 {
    /// The description.
    #[must_use]
    pub fn new() -> Self {
        let clock = FixedClock::builder().freq(CORE_CLOCK).build();
        let core = CortexM33::builder()
            .irq_lines(IrqLines::of::<32>())
            .priority_bits(PriorityBits::of::<3>())
            .boot(VectorTable::of::<0>())
            .build();
        clock.clock().to(core.cpu.processor_clock());
        clock.clock().to(core.cpu.reference_clock());
        let matrix = BusMatrix::new();
        let c_ahb = matrix.input(core.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        let rom = MemoryBlock::new(Memory::flash(ROM0.end - ROM0.start));
        let ram = MemoryBlock::new(Memory::ram(RAM0.end - RAM0.start));
        matrix.output(ROM0).to(&rom).from([c_ahb]);
        matrix.output(RAM0).to(&ram).from([s_ahb]);
        Self {
            clock,
            core,
            rom,
            ram,
            matrix,
        }
    }
}

impl Default for Armcm33 {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for Armcm33 {
    const PROGRAM: &'static str = "armcm33";
    const ABOUT: &'static str = "Run firmware for the generic ARMCM33 device until it exits.";

    /// `None` for `--hclk=`: the device's clock is fixed.
    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_board::Board;
    use sim_machine::EngineConfig;
    use sim_machine::Machine;
    use sim_periph::SimDuration;
    use sim_semihost::MemConsole;
    use sim_types::{DebugAccess, DebugEvent, MemFault, Probe, ProbeAction};

    /// `NVIC_ISER0`, `NVIC_ISER1`, `NVIC_IPR0`, `VTOR`, `MVFR0`, and `MPU_TYPE`.
    const ISER0: u32 = 0xE000_E100;
    const ISER1: u32 = 0xE000_E104;
    const IPR0: u32 = 0xE000_E400;
    const VTOR: u32 = 0xE000_ED08;
    const MVFR0: u32 = 0xE000_EF40;
    const MPU_TYPE: u32 = 0xE000_ED90;

    /// A debugger that sets every enable bit of the first 64 lines and every bit of the first priority word, then
    /// reads them back with the configuration registers, at its host request.
    #[derive(Debug, Default)]
    struct Config(Vec<Result<u32, MemFault>>);

    impl Probe for Config {
        fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
            let DebugEvent::HostRequest(_) = ev else {
                return ProbeAction::Pass;
            };
            for a in [ISER0, ISER1, IPR0] {
                t.write_word(a, u32::MAX).unwrap();
            }
            let words = [ISER0, ISER1, IPR0, VTOR, MVFR0, MPU_TYPE];
            self.0 = words.iter().map(|&a| t.read_word(a)).collect();
            ProbeAction::Continue
        }
    }

    #[test]
    fn the_device_core_has_the_arm_cm33_configuration() {
        let (mut board, id) = Board::with_probe(
            Armcm33::new(),
            MemConsole::new(),
            EngineConfig::default(),
            Config::default(),
        );
        let m = board.machine();
        m.host_request(id, b"config");
        let _ended = m.run_for(SimDuration::from_ps(1_000_000));
        let words: Vec<u32> = m
            .probe::<Config>(id)
            .unwrap()
            .0
            .iter()
            .map(|w| *w.as_ref().unwrap())
            .collect();
        let [iser0, iser1, ipr0, vtor, mvfr0, mpu_type]: [u32; 6] = words.try_into().unwrap();
        assert_eq!((iser0, iser1), (u32::MAX, 0), "32 interrupt lines");
        assert_eq!(ipr0, 0xE0E0_E0E0, "3 priority bits");
        assert_eq!(vtor, 0, "the vector table at 0");
        assert_ne!(mvfr0, 0, "the FPU");
        assert_eq!((mpu_type >> 8) & 0xFF, 8, "8 MPU regions");
    }

    #[test]
    fn the_clock_is_fixed() {
        assert!(Armcm33::describe(None).is_some());
        assert!(Machine::build(&Armcm33::default()).is_ok());
        assert!(Armcm33::describe(Some((CORE_CLOCK, CORE_CLOCK))).is_none());
    }

    /// The signed-off help text of `armcm33`.
    const HELP: &str = "\
Usage: armcm33 [options] <firmware.elf>

Run firmware for the generic ARMCM33 device until it exits.

Options:
  --stats                  Print counters and the core end state to stderr.
  --for=<n>us|ms|s         End with status 0 after this simulated time.
  --gpio=<paths>           Print each level change of the pins of the named pin arrays (gpioh.pin).
  --gdb=<port>             Serve GDB on 127.0.0.1:<port>; halt at reset.
  --gdb-no-wait            With --gdb, run until a debugger connects.
  --profile=<file>         Write a pprof profile of the run to <file>.
                           View it with: sim profile show <file>
  --profile-views=<views>  Also print views to stderr: summary, mmio, models, irq, memory.
  --workers=<n>            Background compile threads (default 1; 0: main).
  --interpreter=on|off     Interpret blocks before compiling (default on).
  --threshold=<k>|never    Runs before a block is compiled (default 1).
  --lockstep=<l>           Compile deterministically, l dispatches per job
                           (default off).
  --regions=on|off         Loop regions (default on).

Exit status: the guest's (0 to 255), 2 for a bad command line or a run
that stops without an exit request, 130 after Ctrl-C with --profile.
";

    /// A reader that finds no file: a run that reads the firmware fails with this message, `--help` reads none.
    fn no_file(path: &str) -> Result<Vec<u8>, String> {
        Err(format!("no file {path}"))
    }

    #[test]
    fn d89a_the_help_of_armcm33_is_the_signed_off_text() {
        let args = ["fw.elf".to_owned(), "--help".to_owned()];
        let out = sim_board::cli::<Armcm33, String>(&args, no_file);
        let got = (out.code, String::from_utf8(out.stdout).unwrap(), out.stderr);
        assert_eq!(got, (0, HELP.to_owned(), Vec::new()));
        let read = sim_board::cli::<Armcm33, String>(&args[..1], no_file);
        let stderr = String::from_utf8(read.stderr).unwrap();
        assert_eq!(
            (read.code, stderr.as_str()),
            (2, "armcm33: fw.elf: no file fw.elf\n")
        );
    }

    #[test]
    fn rom_at_zero_and_ram_load_and_nothing_else() {
        let mut board = Board::new(Armcm33::new(), MemConsole::new());
        let m = board.machine();
        assert!(m.write_memory(0x0, &[1, 2, 3, 4]));
        assert!(m.write_memory(0x2001_FFFC, &[1, 2, 3, 4]));
        assert!(!m.write_memory(0x2002_0000, &[1]));
        assert!(!m.write_memory(0x0800_0000, &[1]));
    }
}
