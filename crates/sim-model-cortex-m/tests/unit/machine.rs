//! The CPU-only machine's description and the core's clock (specs/planned/memory-access/models.md): the description
//! sorted, its ends even, and a core clock whose period isn't whole picoseconds refused.

use sim::Transfers;
use sim::memory::{Bus, Width};
use sim::time::{Freq, Instant, PeriodNotWhole};
use sim_engine::Translator;
use sim_model_bench::cpu_only::machine_on;
use sim_model_bench::cpu_only::{
    CPU_ONLY, CpuOnly, FLASH, FLASH_SIZE, MachineError, SRAM, SRAM_SIZE,
};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMConfig};

fn cpu_only() -> CpuOnly {
    CpuOnly {
        flash: Flash,
        sram: Ram,
    }
}

/// Sorted and apart, checked at compile time, of the CPU-only machine: each base and size a multiple of 4, and its
/// bytes of even lengths.
#[test]
fn the_cpu_only_description_is_sorted_and_its_ends_are_even() {
    let windows: Vec<(u32, u32)> = CPU_ONLY.iter().map(|t| (t.base, t.shape.size())).collect();
    assert_eq!(windows, [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE)]);
    assert!(u64::from(FLASH) + u64::from(FLASH_SIZE) <= u64::from(SRAM));
    for (base, size) in windows {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
    let soc = Bus::<CpuOnly>::new(cpu_only());
    let lengths = [FLASH, SRAM].map(|base| soc.view(base).expect("each memory has a view").len());
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CPU_ONLY);

/// 48 MHz and 120 MHz have periods of 20 833.3 ps and 8 333.3 ps.
#[test]
fn a_core_clock_whose_period_isn_t_whole_picoseconds_is_refused() {
    for hz in [48_000_000, 120_000_000] {
        let clock = Freq::from_hz(hz).expect("the frequency is not 0");
        let config = CortexMConfig {
            clock,
            vtor: FLASH,
            halting_debug: true,
        };
        let soc = Bus::<CpuOnly>::new(cpu_only());
        let core = CortexM::new(
            config,
            soc,
            Translator::new().expect("the translator builds"),
        );
        assert_eq!(core.err(), Some(PeriodNotWhole(clock)), "{hz}");
    }
}

/// Each target of the CPU-only machine through the chip's path: the flash reads its bytes and ignores a write, the
/// SRAM reads what was written, at their first and last words.
#[test]
fn the_cpu_only_flash_and_sram_answer_the_path() {
    let mut soc = Bus::<CpuOnly>::new(cpu_only());
    soc.view_mut(FLASH).expect("the flash has a view")[..4]
        .copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    let at = Instant::from_ps(0);
    let flash_end = FLASH + FLASH_SIZE - 4;
    assert_eq!(
        Transfers::split(FLASH, Width::W32).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
        Ok(0x4433_2211)
    );
    assert_eq!(
        Transfers::split(FLASH, Width::W32).write(0, &mut |t, v| soc.write(t, v, || at)),
        Ok(())
    );
    assert_eq!(
        Transfers::split(flash_end, Width::W32).write(7, &mut |t, v| soc.write(t, v, || at)),
        Ok(())
    );
    assert_eq!(
        Transfers::split(FLASH, Width::W32).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
        Ok(0x4433_2211)
    );
    assert_eq!(
        Transfers::split(flash_end, Width::W32).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
        Ok(0)
    );
    for addr in [SRAM, SRAM + SRAM_SIZE - 4] {
        assert_eq!(
            Transfers::split(addr, Width::W32).write(addr, &mut |t, v| soc.write(t, v, || at)),
            Ok(())
        );
        assert_eq!(
            Transfers::split(addr, Width::W32).read(&mut |t| soc.read(t, || at).map(|(v, _)| v)),
            Ok(addr)
        );
    }
}

/// A host the translator can't run on is the machine's `Host` error, before the ELF file is read.
#[test]
fn a_host_without_the_translator_is_the_host_error() {
    let error = machine_on::<CpuOnly>(&[], Err(std::io::Error::other("no BMI2")));
    assert!(matches!(error, Err(MachineError::Host(e)) if e.to_string() == "no BMI2"));
}
