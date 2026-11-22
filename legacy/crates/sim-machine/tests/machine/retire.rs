//! `DHCSR.S_RETIRE_ST` of an instruction that does not retire (DDI0553 rB.z §E2.1.407 p.2082-2083: the
//! instruction advances only if it completed): a halting step onto `UDF` takes the exception instead, so a
//! `DHCSR` read after it sees no retired instruction, while a step onto an ordinary instruction does.

use sim_cortex_m::CortexM;
use sim_machine::{EngineConfig, Exit, Machine, MachineError, Memory, ProbeId};
use sim_periph::Power;
use sim_periph_generic::Supply;
use sim_types::{CoreModel, Instant, RunMode};

use crate::desc::TestBoard;
use crate::models::{Access, DEBUG, DHCSR, FP_COMP0, FP_CTRL, POWEROFF, Script, Scripted, device};
use crate::support::{DEV, FLASH, SRAM, ns, us};

/// `DHCSR.S_RETIRE_ST` [DDI0553 rB.z §D1.2.39 p.1532].
const S_RETIRE_ST: u32 = 1 << 24;

/// The vector table (SP at the top of the first 4 KiB of SRAM, reset handler at 0x40, `HardFault` at 0x60) and
/// the code: reset handler (at `entry`, 0x40 or 0x50) `nop; udf #0; b .` or `movs r0, #0; mvns r0, r0; bx r0`,
/// `HardFault` handler `b .`.
fn image(entry: u32) -> Vec<u8> {
    let mut code = vec![0u8; 0x68];
    code[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    code[4..8].copy_from_slice(&(FLASH + entry + 1).to_le_bytes());
    code[12..16].copy_from_slice(&(FLASH + 0x60 + 1).to_le_bytes());
    for (at, half) in [
        (0x40, 0xBF00_u16),
        (0x42, 0xDE00),
        (0x44, 0xE7FE),
        (0x50, 0x2000),
        (0x52, 0x43C0),
        (0x54, 0x4700),
        (0x60, 0xE7FE),
    ] {
        code[at..at + 2].copy_from_slice(&half.to_le_bytes());
    }
    code
}

/// The `S_RETIRE_ST` bits of the two `DHCSR` reads at each halt: at the breakpoint at `bp`, then after one
/// halting step from it.
fn retired_at_breakpoint_and_after_a_step(entry: u32, bp: u32) -> Vec<bool> {
    let script = Script {
        writes: vec![(DHCSR, DEBUG), (FP_COMP0, bp | 1), (FP_CTRL, 0b11)],
        halted: vec![Access::Read(DHCSR), Access::Read(DHCSR)],
        steps: 1,
        resume: true,
        ..Script::default()
    };
    let (mut d, _hclk) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    let vdd = d.part("vdd", Supply::builder().initial(Power::On).build());
    vdd.power().to(d.cpu.power());
    let id: ProbeId = d.probe(Scripted::new(script));
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &image(entry)));
    assert_eq!(m.run_for(us(5)).unwrap(), Exit::TimeReached);
    m.probe::<Scripted>(id)
        .unwrap()
        .events()
        .iter()
        .filter_map(|e| e.strip_prefix("read Ok(")?.strip_suffix(')'))
        .map(|v| u32::from_str_radix(v, 16).unwrap() & S_RETIRE_ST != 0)
        .collect()
}

/// The first read at each halt sees whether instructions retired since the last read.
#[test]
fn a_step_onto_undefined_retires_nothing_and_a_step_onto_a_nop_does() {
    let nop = FLASH + 0x40;
    let udf = FLASH + 0x42;
    assert_eq!(
        retired_at_breakpoint_and_after_a_step(0x40, udf),
        [true, false, false, false],
        "the run to the UDF retired the nop; the step onto the UDF took the exception instead"
    );
    // The NOP is the reset handler's first instruction: the halt at it has run nothing but the reset sequence.
    assert_eq!(
        retired_at_breakpoint_and_after_a_step(0x40, nop)[2..],
        [true, false],
        "the step onto the nop retired it"
    );
}

/// `bx` to `0xFFFFFFFF` in Thread mode is a plain branch (no exception to return from): it retires, so a read
/// after the halting step onto it sees an instruction retired. The core retires it, not the run, which leaves out
/// an indirect branch's cycles.
#[test]
fn a_thread_mode_branch_to_an_exc_return_value_retires() {
    let bx = FLASH + 0x54;
    assert_eq!(
        retired_at_breakpoint_and_after_a_step(0x50, bx)[2..],
        [true, false],
        "the step onto the bx retired it"
    );
}

/// `ICSR` and its `PENDSVSET` [DDI0553 rB.z §D1.2.13 p.1480].
const ICSR: u32 = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;

/// A vector table (SP at the top of the first 4 KiB of SRAM, the reset handler at 0x40, `HardFault` and `PendSV`
/// at 0x60) and the halfwords of `code` from 0x40; the handler at 0x60 is `b .`.
fn image_with(code: &[u16]) -> Vec<u8> {
    let mut image = vec![0u8; 0x62];
    image[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    image[4..8].copy_from_slice(&(FLASH + 0x41).to_le_bytes());
    for vector in [12, 0x38] {
        image[vector..vector + 4].copy_from_slice(&(FLASH + 0x61).to_le_bytes());
    }
    for (k, half) in code.iter().enumerate() {
        image[0x40 + 2 * k..0x42 + 2 * k].copy_from_slice(&half.to_le_bytes());
    }
    image[0x60..0x62].copy_from_slice(&0xE7FE_u16.to_le_bytes());
    image
}

/// A core at 100 MHz with 4 KiB of flash holding `image`, 4 KiB of SRAM, and power on; `extra` adds parts and
/// probes. The built machine.
fn board(image: &[u8], extra: impl FnOnce(&mut TestBoard)) -> Machine {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    extra(&mut d);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, image));
    m
}

/// A supply that powers the core, switched by the device's `POWEROFF` register (as the testbed wires it).
fn powered_by_a_device(d: &mut TestBoard) {
    let dev = d.mapped("dev", device::Device::default(), DEV, 0x400);
    d.bus.input(dev.port(()));
    let vdd = d.part("vdd", Supply::builder().initial(Power::On).build());
    dev.power_enable().to(vdd.enable());
    vdd.power().to(d.cpu.power());
}

/// The reset handler: `movs r0, #0x60`; `lsls r0, r0, #24`; `ldr r1, [r0]` (at 0x44, a load of the unmapped
/// `0x6000_0000`: a precise bus fault, 2 cycles, `sim-isa-thumb` `costs.rs` Load); `b .`.
const FAULTING_LDR: [u16; 4] = [0x2060, 0x0600, 0x6801, 0xE7FE];

/// The probe's log with times (ps) of a run of 5 us of [`FAULTING_LDR`] with a breakpoint on the `ldr`: a halted
/// `DHCSR` read there, a resume, and, if `wake`, a `DHCSR` read at that time.
fn faulting_ldr_log(wake: Option<Instant>) -> Vec<(u64, String)> {
    let script = Script {
        writes: vec![
            (DHCSR, DEBUG),
            (FP_COMP0, (FLASH + 0x44) | 1),
            (FP_CTRL, 0b11),
        ],
        halted: vec![Access::Read(DHCSR)],
        resume: true,
        wake,
        wake_reads: vec![DHCSR],
        ..Script::default()
    };
    let mut id = None;
    let mut m = board(&image_with(&FAULTING_LDR), |d| {
        id = Some(d.probe(Scripted::new(script)));
    });
    assert_eq!(m.run_for(us(5)).unwrap(), Exit::TimeReached);
    m.probe::<Scripted>(id.unwrap()).unwrap().log.clone()
}

/// The `S_RETIRE_ST` bit of a logged `read Ok(..)` of `DHCSR`.
fn retire_st(event: &str) -> bool {
    let value = event
        .strip_prefix("read Ok(")
        .and_then(|v| v.strip_suffix(')'));
    u32::from_str_radix(value.unwrap(), 16).unwrap() & S_RETIRE_ST != 0
}

/// A run that stops at an instruction that doesn't retire (a bus-faulting `ldr`, 2 cycles) has retired nothing
/// once it ended: a read between the run's end and its `on_event`, in the `ldr`'s second cycle (the processor
/// clock's count one past where the run resumed, before the CPU position), sees no instruction retired since the
/// halted read at the `ldr` [DDI0553 rB.z §D1.2.39 p.1532, §E2.1.407 p.2082-2083].
#[test]
fn a_dhcsr_read_between_a_stopped_runs_end_and_its_on_event_sees_its_retired_cycles() {
    let halted = faulting_ldr_log(None);
    let at = halted.iter().find(|(_, e)| e == "Halted").unwrap().0;
    // The resume at the halt's instant, an edge of the 100 MHz clock: the `ldr`'s second cycle starts 10 ns later.
    let wake = Instant::from_ps(at + 15_000);
    let log = faulting_ldr_log(Some(wake));
    let reads: Vec<(u64, bool)> = (log.iter())
        .filter(|(_, e)| e.starts_with("read "))
        .map(|(t, e)| (*t, retire_st(e)))
        .collect();
    assert_eq!(reads, [(at, true), (wake.as_ps(), false)]);
}

/// A run the JIT refuses ran nothing, so the run that tries again counts from where the `on_event` before it left
/// the core's instructions: `adds` retires before the `ldr` of `DHCSR` [DDI0553 rB.z §D1.2.39 p.1532].
#[test]
fn a_run_after_a_failed_run_counts_from_its_on_event() {
    // 20 000 `adds r0, #1` in one block, then `b .`: more value indices than the JIT's 16-bit slots hold.
    let mut refused = vec![0x3001_u16; 20_000];
    refused.push(0xE7FE);
    let mut image = image_with(&[]);
    image.truncate(0x40);
    image.extend(refused.iter().flat_map(|h| h.to_le_bytes()));
    let (mut d, _hclk) = TestBoard::clocked(100_000_000);
    d.memory("flash", FLASH, 0x1_0000, Memory::flash);
    d.memory("sram", SRAM, 0x1000, Memory::ram);
    d.jit(EngineConfig::default().with_max_block_instrs(20_000));
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &image));
    assert!(matches!(m.run_for(us(1)), Err(MachineError::Jit(_))));
    // `adds r0, #1`; `ldr r2, [pc, #4]` (`DHCSR`); `ldr r1, [r2]`; `b .`; the literal.
    let retry = [0x3001_u16, 0x4A01, 0x6811, 0xE7FE];
    let code: Vec<u8> = (retry.iter().flat_map(|h| h.to_le_bytes()))
        .chain(DHCSR.to_le_bytes())
        .collect();
    assert!(m.write_memory(FLASH + 0x40, &code));
    assert_eq!(m.run_for(us(1)).unwrap(), Exit::TimeReached);
    let r1 = m.core::<CortexM>().unwrap().registers().r[1];
    assert_eq!(r1 & S_RETIRE_ST, S_RETIRE_ST, "the adds retired");
}

/// Power that goes off inside an exception entry's cycles, after the `on_event` that returned them and before any
/// instruction ran, leaves no run going: a read while off, past where the instructions would have resumed, sees no
/// instruction retired since the cold reset (none retired, none seen) [DDI0553 rB.z §D1.2.39 p.1532].
#[test]
fn a_dhcsr_read_while_powered_off_reads_clear() {
    // `PendSV` pended before the reset sequence: the `on_event` at 0 takes it (its entry's cycles, 10 ns each).
    let off = Script {
        writes: vec![(ICSR, PENDSVSET)],
        wake: Some(Instant::from_ps(20_000)),
        wake_writes: vec![(DEV + POWEROFF, 1_000)],
        ..Script::default()
    };
    let read = Script {
        wake: Some(Instant::from_ps(500_000)),
        wake_reads: vec![DHCSR],
        ..Script::default()
    };
    let mut ids = Vec::new();
    let mut m = board(&image_with(&[0xE7FE]), |d| {
        powered_by_a_device(d);
        ids.push(d.probe(Scripted::new(off)));
        ids.push(d.probe(Scripted::new(read)));
    });
    assert_eq!(m.run_for(ns(600)).unwrap(), Exit::TimeReached);
    let core = m.core::<CortexM>().unwrap();
    assert_eq!(core.model().run_mode(), RunMode::Off, "still off");
    let reads = m.probe::<Scripted>(ids[1]).unwrap().events();
    assert_eq!(
        reads
            .iter()
            .filter(|e| e.starts_with("read "))
            .map(|e| retire_st(e))
            .collect::<Vec<_>>(),
        [false]
    );
}
