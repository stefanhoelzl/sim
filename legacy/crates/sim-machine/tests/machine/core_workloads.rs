//! The core's unit workloads: the host cost of one interrupt the core takes from its own `SysTick` and from a
//! line, and of one core's build and start.
//!
//! Each workload runs at two sizes, so a callgrind run of each test
//! (`./x profile --test machine:core_workloads::<test>`) gives the cost per iteration as the difference of the two
//! counts over the difference of the iterations: what the sizes share cancels.
//!
//! - `systick_isr`: the core sleeps in `WFI`; its `SysTick` interrupts every 300 cycles, and the handler reads
//!   `ICSR` and `SYST_CSR` and counts in SRAM. An iteration is one interrupt.
//! - `line_isr`: the core sleeps in `WFI`; the test device's alarm raises its level line on IRQ 0 every 3 us, and
//!   the handler acknowledges it, arms the alarm for the next multiple of 3 us, and counts in SRAM. An iteration is
//!   one interrupt.
//! - `core_start`: `n` machines of the core, a fixed clock, flash, and SRAM, each built and run to the end of its
//!   first instant (the reset sequence and its vector fetch). An iteration is one build and start.

use sim_cortex_m::CortexM;
use sim_machine::{Machine, Memory};
use sim_periph::SimDuration;
use sim_periph_generic::FixedClock;

use crate::desc::{Held, TestBoard};
use crate::models::device::Device;

/// The processor clock: 10 ns per cycle.
const HZ: u64 = 100_000_000;
const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const MEMORY_SIZE: u32 = 0x1000;
/// The test device (`models.rs`), its line on IRQ 0.
const DEV: u32 = 0x4000_0000;

/// The interval of both interrupt sources: 300 cycles, 3 us.
const PERIOD_PS: u64 = 3_000_000;

/// SRAM words the handlers write: the interrupts taken, and the last `ICSR` and `SYST_CSR` the `SysTick`
/// handler read.
const TAKEN: u32 = 0;
const ICSR_SEEN: u32 = 4;
const CSR_SEEN: u32 = 8;

/// Where the program starts in flash, after the vector table.
const CODE: u32 = 0x80;
/// The entry points, offsets of [`PROGRAM`] (Thumb addresses have bit 0 set in the vector table).
const SYSTICK_MAIN: u32 = 0x00;
const LINE_MAIN: u32 = 0x10;
const SYSTICK_HANDLER: u32 = 0x22;
const LINE_HANDLER: u32 = 0x3A;
const FAULT: u32 = 0x5E;

/// The program, hand-assembled (`arm-none-eabi-as -mcpu=cortex-m33`), at [`CODE`].
const PROGRAM: [u16; 54] = [
    // systick_main: SYST_RVR = 299, SYST_CSR = ENABLE | TICKINT | CLKSOURCE.
    0x4817, // ldr r0, [pc, #92]: SYST_CSR
    0xF240, 0x112B, // movw r1, #299
    0x6041, // str r1, [r0, #4]: SYST_RVR
    0x2107, // movs r1, #7
    0x6001, // str r1, [r0]: SYST_CSR
    // sleep:
    0xBF30, // wfi
    0xE7FD, // b sleep
    // line_main: ISER0 = 1, the device's alarm in 3000 ns.
    0x4814, // ldr r0, [pc, #80]: ISER0
    0x2101, // movs r1, #1
    0x6001, // str r1, [r0]
    0xF04F, 0x4080, // mov.w r0, #0x4000_0000: DEV
    0xF640, 0x31B8, // movw r1, #3000
    0x6041, // str r1, [r0, #4]: ALARM
    0xE7F4, // b sleep
    // systick_handler: reads ICSR and SYST_CSR, counts, keeps what it read.
    0x4811, // ldr r0, [pc, #68]: ICSR
    0x6801, // ldr r1, [r0]
    0x480E, // ldr r0, [pc, #56]: SYST_CSR
    0x6802, // ldr r2, [r0]
    0xF04F, 0x5000, // mov.w r0, #0x2000_0000: SRAM
    0x6803, // ldr r3, [r0]
    0x3301, // adds r3, #1
    0x6003, // str r3, [r0]: TAKEN
    0x6041, // str r1, [r0, #4]: ICSR_SEEN
    0x6082, // str r2, [r0, #8]: CSR_SEEN
    0x4770, // bx lr
    // line_handler: acknowledges, arms the alarm for the next multiple of 3000 ns, counts.
    0xF04F, 0x4080, // mov.w r0, #0x4000_0000: DEV
    0x6080, // str r0, [r0, #8]: ACK
    0x6981, // ldr r1, [r0, #24]: STAMP (ns)
    0xF640, 0x32B8, // movw r2, #3000
    0xFBB1, 0xF3F2, // udiv r3, r1, r2
    0xFB03, 0x1312, // mls r3, r3, r2, r1: STAMP % 3000
    0x1AD1, // subs r1, r2, r3
    0x6041, // str r1, [r0, #4]: ALARM
    0xF04F, 0x5000, // mov.w r0, #0x2000_0000: SRAM
    0x6803, // ldr r3, [r0]
    0x3301, // adds r3, #1
    0x6003, // str r3, [r0]: TAKEN
    0x4770, // bx lr
    // fault:
    0xE7FE, // b fault
    // The literal pool.
    0xE010, 0xE000, // SYST_CSR
    0xE100, 0xE000, // ISER0
    0xED04, 0xE000, // ICSR
];

/// The image with the reset handler at `entry` (an offset of [`PROGRAM`]): the initial SP at the end of SRAM,
/// every exception on `fault` but `SysTick` and IRQ 0.
fn image(entry: u32) -> Vec<u8> {
    let thumb = |offset: u32| FLASH + CODE + offset + 1;
    let mut vectors = [thumb(FAULT); 17];
    vectors[0] = SRAM + MEMORY_SIZE;
    vectors[1] = thumb(entry);
    vectors[15] = thumb(SYSTICK_HANDLER);
    vectors[16] = thumb(LINE_HANDLER);
    let mut image: Vec<u8> = vectors.iter().flat_map(|w| w.to_le_bytes()).collect();
    image.resize(CODE as usize, 0);
    image.extend(PROGRAM.iter().flat_map(|h| h.to_le_bytes()));
    image
}

/// The core clocked at [`HZ`] with flash and SRAM, `extra` adding parts; built, the program at `entry`.
fn machine(entry: u32, extra: impl FnOnce(&mut TestBoard, &Held<FixedClock>)) -> Machine {
    let (mut d, hclk) = TestBoard::clocked(HZ);
    d.memory("flash", FLASH, MEMORY_SIZE, Memory::flash);
    d.memory("sram", SRAM, MEMORY_SIZE, Memory::ram);
    extra(&mut d, &hclk);
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &image(entry)));
    m
}

/// The SRAM word at `offset`.
fn word(m: &Machine, offset: u32) -> u32 {
    let mut b = [0; 4];
    assert!(m.read_memory(SRAM + offset, &mut b));
    u32::from_le_bytes(b)
}

/// Runs `m` for `ticks` periods and half of one more, so the boot's few cycles and a handler's latency stay
/// inside the half period.
fn run_periods(m: &mut Machine, ticks: u32) {
    let ps = u64::from(ticks) * PERIOD_PS + PERIOD_PS / 2;
    m.run_for(SimDuration::from_ps(ps)).unwrap();
}

/// The `SysTick` workload for `ticks` periods: one interrupt per period, each handler seeing `SysTick` active
/// and the counter's wrap.
fn systick_isr(ticks: u32) {
    let mut m = machine(SYSTICK_MAIN, |_, _| {});
    run_periods(&mut m, ticks);
    assert_eq!(word(&m, TAKEN), ticks, "one SysTick interrupt per period");
    assert_eq!(word(&m, ICSR_SEEN) & 0x1FF, 15, "ICSR.VECTACTIVE: SysTick");
    assert_eq!(
        word(&m, CSR_SEEN),
        1 << 16 | 7,
        "SYST_CSR: COUNTFLAG, CLKSOURCE, TICKINT, ENABLE"
    );
}

/// The line workload for `ticks` periods: one interrupt per period, each alarm taken.
fn line_isr(ticks: u32) {
    let mut dev = None;
    let mut m = machine(LINE_MAIN, |d, _| {
        let placed = d.mapped("dev", Device::default(), DEV, 0x400);
        d.bus.input(placed.port(()));
        placed.irq().to(d.cpu.irq(0));
        dev = Some(placed);
    });
    let dev = dev.unwrap().handle(&m);
    run_periods(&mut m, ticks);
    assert_eq!(word(&m, TAKEN), ticks, "one line interrupt per period");
    assert_eq!(m.model(dev).alarms(), ticks, "every alarm taken");
}

/// `n` machines built and run to the end of their first instant: each core at its reset handler.
fn core_start(n: usize) {
    let machines: Vec<Machine> = (0..n)
        .map(|_| {
            let mut m = machine(SYSTICK_MAIN, |_, _| {});
            m.run_for(SimDuration::ZERO).unwrap();
            m
        })
        .collect();
    for m in &machines {
        assert_eq!(
            m.core::<CortexM>().unwrap().registers().r[15],
            FLASH + CODE + SYSTICK_MAIN,
            "the reset sequence ran"
        );
    }
}

#[test]
fn systick_isr_at_200_ticks() {
    systick_isr(200);
}

#[test]
fn systick_isr_at_400_ticks() {
    systick_isr(400);
}

#[test]
fn line_isr_at_200_ticks() {
    line_isr(200);
}

#[test]
fn line_isr_at_400_ticks() {
    line_isr(400);
}

#[test]
fn core_start_of_10_cores() {
    core_start(10);
}

#[test]
fn core_start_of_20_cores() {
    core_start(20);
}
