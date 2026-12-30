//! The CPU-only machine's description and the core's clock (specs/architecture/memory.md, "A chip as a type"): the
//! description sorted, its ends even, and a core at 48 MHz and 120 MHz run to the edge of its cycles
//! (specs/architecture/signals.md, "The core's clock").

use sim::Transfers;
use sim::memory::{Bus, Width};
use sim::signal::{Digital, Input};
use sim::time::{Clock, Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::cpu_only::machine_on;
use sim_model_bench::cpu_only::{
    CPU_ONLY, CpuOnly, FLASH, FLASH_SIZE, MachineError, SRAM, SRAM_SIZE,
};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMConfig};

fn cpu_only(clock: Freq) -> CpuOnly {
    CpuOnly {
        flash: Flash,
        sram: Ram,
        clock: Input::new(Digital::clock(Clock::new(clock, Instant::from_ps(0)))),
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
    let soc = Bus::<CpuOnly>::new(cpu_only(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
    ));
    let lengths = [FLASH, SRAM].map(|base| soc.view(base).expect("each memory has a view").len());
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CPU_ONLY);

/// 48 MHz and 120 MHz have periods of 20 833 + 1/3 ps and 8 333 + 1/3 ps. A core at each, running `B .` (T2,
/// §C2.4.19), runs until each instant to the edge of its cycles, the cycle count's exact instant rounded up to a
/// picosecond, at or after the instant; its cycles reach the first edge whose instant is at or after it.
#[test]
fn a_core_at_48_mhz_and_120_mhz_runs_to_the_edge_of_its_cycles() {
    const TICKS: u128 = 1_000_000_000_000;
    for hz in [48_000_000, 120_000_000] {
        let config = CortexMConfig {
            vtor: FLASH,
            halting_debug: true,
        };
        let mut soc =
            Bus::<CpuOnly>::new(cpu_only(Freq::from_hz(hz).expect("the frequency is not 0")));
        // The vector table: the stack in the SRAM, the reset handler at 8, Thumb; `B .` there.
        let flash = soc.view_mut(FLASH).expect("the flash has a view");
        flash[..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
        flash[4..8].copy_from_slice(&(FLASH + 9).to_le_bytes());
        flash[8..10].copy_from_slice(&0xE7FE_u16.to_le_bytes());
        let translator = Translator::new().expect("the translator builds");
        let mut core = CortexM::new(config, soc, translator);
        for t in [1, 20_834, 41_667, 1_000_000, 123_456_789, 1_000_000_000] {
            let reached = core.run_until(Instant::from_ps(t));
            let cycles = core.cycles().get();
            let edge = (u128::from(cycles) * TICKS).div_ceil(u128::from(hz));
            let edge = u64::try_from(edge).expect("an instant of the line");
            assert_eq!(reached, Instant::from_ps(edge), "{hz} Hz until {t} ps");
            let first = u128::from(t - 1) * u128::from(hz) / TICKS + 1;
            assert!(
                u128::from(cycles) >= first && edge >= t,
                "{hz} Hz until {t} ps"
            );
        }
        assert_eq!(core.stop(), None, "{hz} Hz");
    }
}

/// Each target of the CPU-only machine through the chip's path: the flash reads its bytes and ignores a write, the
/// SRAM reads what was written, at their first and last words.
#[test]
fn the_cpu_only_flash_and_sram_answer_the_path() {
    let mut soc = Bus::<CpuOnly>::new(cpu_only(
        Freq::from_hz(160_000_000).expect("160 MHz is a frequency"),
    ));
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
