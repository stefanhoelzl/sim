//! `BenchDma` beside a core that runs a program on the bench machine: the ten interrupts, 100 to 109, taken out of a
//! sleep by `WFI` and by `WFE` at the instants of the lines; a loop that reads `COUNT` and the buffer while a channel
//! runs; code that a beat overwrites; and no allocation. The channels are started at instant 0 by host code. The programs
//! are Thumb (DDI0553 rB.z), and the cycles of an exception entry, 12, and of a `BKPT`, 1, those of
//! `sim_model_cortex_m::costs` at 160 MHz.

use sim::memory::Bus;
use sim::time::Instant;
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMConfig};
use sim_test_support::allocations;

use super::cases::Op::{S, W};
use super::cases::{Op, RAM, counts, register, run_on, start_at};
use super::{DMA, FIFO, FIFO2, PORT, at, half, ldr_imm, movs, str_imm};
use crate::BenchMachine;
use crate::cpu_only::{FLASH, SRAM, SRAM_SIZE};

/// The program, after a vector table of 16 exceptions and 110 interrupts.
const ENTRY: u32 = FLASH + 0x400;
/// The interrupt n's handler is at `ISR` + 0x20 n.
const ISR: u32 = FLASH + 0x1000;
/// `NVIC_ISER3`, the enables of the interrupts 96 to 127, and those of the ten lines, 100 to 109.
const ISER3: u32 = 0xE000_E10C;
const LINES: u32 = 0x3FF << 4;

const BKPT: u16 = 0xBE00;
const BX_LR: u16 = 0x4770;
/// `WFI; B` back to it, and `WFE; B` back to it (T1, §C2.4.304 and §C2.4.303; T2, §C2.4.19).
const WFI: &[u16] = &[0xBF30, 0xE7FD];
const WFE: &[u16] = &[0xBF20, 0xE7FD];

/// `MOVW rd, #low; MOVT rd, #high` of `value` (T3, §C2.4.119; T1, §C2.4.122).
fn mov32(rd: u32, value: u32) -> [u16; 4] {
    let of = |top: u32, imm: u32| {
        [
            half(top | (imm >> 11 & 1) << 10 | imm >> 12),
            half((imm >> 8 & 7) << 12 | rd << 8 | (imm & 0xFF)),
        ]
    };
    let ([a, b], [c, d]) = (of(0xF240, value & 0xFFFF), of(0xF2C0, value >> 16));
    [a, b, c, d]
}

/// The bench machine after the accesses `setup` of host code at instant 0, its core about to run `program`, every
/// interrupt's handler `isr`.
fn machine(setup: &[&[Op]], program: &[u16], isr: &[u16]) -> CortexM<BenchMachine> {
    let mut bus: Bus<BenchMachine> = run_on("the setup", setup);
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    let mut put = |addr: u32, bytes: &[u8]| {
        let at = (addr - FLASH) as usize;
        flash[at..at + bytes.len()].copy_from_slice(bytes);
    };
    let bytes = |code: &[u16]| -> Vec<u8> { code.iter().flat_map(|h| h.to_le_bytes()).collect() };
    put(FLASH, &(SRAM + SRAM_SIZE).to_le_bytes());
    put(FLASH + 4, &(ENTRY | 1).to_le_bytes());
    for n in 0..110 {
        let handler = ISR + 0x20 * n;
        put(FLASH + 4 * (16 + n), &(handler | 1).to_le_bytes());
        put(handler, &bytes(isr));
    }
    put(ENTRY, &bytes(program));
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config, bus, translator)
}

/// The machine of `new` at the cycle `end` or at its stop, in one run, as which the runs of each slicing end.
fn sliced(new: impl Fn() -> CortexM<BenchMachine>, end: u64) -> CortexM<BenchMachine> {
    let mut whole = new();
    whole.run_until(at(end));
    for slice in [6_250, 7_000, 33_333] {
        let (mut cut, mut t) = (new(), 0);
        while cut.stop().is_none() && t < at(end).as_ps() {
            t = (t + slice).min(at(end).as_ps());
            cut.run_until(Instant::from_ps(t));
        }
        assert_eq!(
            (cut.stop(), cut.cycles()),
            (whole.stop(), whole.cycles()),
            "in slices of {slice} ps"
        );
        assert!(cut.bus() == whole.bus(), "the chip in slices of {slice} ps");
    }
    whole
}

/// A program that enables the ten interrupts and sleeps by `sleep`, over and over.
fn sleeper(sleep: &[u16]) -> Vec<u16> {
    [
        &mov32(2, ISER3)[..],
        &mov32(3, LINES),
        &[str_imm(3, 2, 0)],
        sleep,
    ]
    .concat()
}

/// The accesses at 0 after which the line `n` rises at 400: a channel's 100 beats; 200 pixels of a fill; or an item
/// that arrives at 100 and two `PERIOD`s of 150.
fn rises_at_400(n: u32) -> Vec<Op> {
    match n {
        0..8 => start_at(0, DMA + 0x20 * n, 0x583, (RAM, RAM + 0x800, 100)).to_vec(),
        8 => vec![
            W(0, DMA + 0x11C, RAM),
            W(0, DMA + 0x108, 200 << 16 | 1),
            W(0, DMA + 0x100, 3),
        ],
        _ => vec![
            W(0, FIFO + 0x04, 100),
            W(0, FIFO2 + 0x04, 150),
            W(0, FIFO2, 0xA),
            W(0, FIFO + 0x10, 7),
        ],
    }
}

/// The line `n` wakes the core at its own cycle, 400, into the handler of the interrupt 100 + n, whose `BKPT` halts it
/// after the entry's 12 cycles: out of `WFI` and out of `WFE`, in every slicing.
fn wakes_the_core(n: u32) {
    for sleep in [WFI, WFE] {
        let new = || machine(&[&rises_at_400(n)], &sleeper(sleep), &[BKPT]);
        let core = sliced(new, 1_000);
        let stop = core.stop().expect("the handler halts the core");
        assert_eq!((stop.pc, stop.at), (ISR + 0x20 * (100 + n), at(413)));
    }
}

sim_test_support::test_each!(wakes_the_core; [
    line_0_is_interrupt_100 = 0,
    line_1_is_interrupt_101 = 1,
    line_2_is_interrupt_102 = 2,
    line_3_is_interrupt_103 = 3,
    line_4_is_interrupt_104 = 4,
    line_5_is_interrupt_105 = 5,
    line_6_is_interrupt_106 = 6,
    line_7_is_interrupt_107 = 7,
    line_8_is_interrupt_108 = 8,
    line_9_is_interrupt_109 = 9,
]);

/// A beat into `BenchDma`'s own registers is an error, whose line wakes the core at the beat's cycle: paced by the
/// counter's wrap at 396.
#[test]
fn a_beat_into_the_dma_s_own_registers_wakes_the_core_with_its_error() {
    let setup = [
        W(0, 0x1004, 395),
        W(0, 0x1000, 1),
        W(0, DMA + 0x04, RAM),
        W(0, DMA + 0x08, register(DMA + 0x28)),
        W(0, DMA + 0x0C, 1),
        W(0, DMA, 0x5409),
    ];
    let core = sliced(|| machine(&[&setup], &sleeper(WFI), &[BKPT]), 1_000);
    let stop = core.stop().expect("the handler halts the core");
    assert_eq!((stop.pc, stop.at), (ISR + 0x20 * 100, at(413)));
}

/// A core that reads `COUNT` and then the word that every beat writes, in a loop, while 200 beats store 1, 2, 3, ...
/// there: each read sees the beats up to its own cycle, in every slicing.
#[test]
fn a_loop_reads_the_progress_and_the_buffer() {
    const LOG: u32 = 0x2000;
    let words: Vec<Op> = (0..200).map(|k| S(0, 4 * k, k + 1)).collect();
    let setup = [
        &words[..],
        &start_at(0, DMA, 0x481, (RAM, RAM + 0x1000, 200)),
    ]
    .concat();
    // LDR r0, `COUNT`; LDR r1, the word; STMIA r6!, {r0, r1} (T1, §C2.4.181); B back to the first.
    let program = [
        &mov32(4, register(DMA))[..],
        &mov32(5, RAM + 0x1000),
        &mov32(6, RAM + LOG),
        &[ldr_imm(0, 4, 0x0C), ldr_imm(1, 5, 0), 0xC603, 0xE7FB],
    ]
    .concat();
    let core = sliced(|| machine(&[&setup], &program, &[BKPT]), 900);
    let word = |a| core.bus().fetch(RAM + LOG + a, sim::memory::Width::W32);
    let log: Vec<_> = (0..50)
        .map(|k| (word(8 * k).expect("RAM"), word(8 * k + 4).expect("RAM")))
        .collect();
    for (k, &(count, value)) in log.iter().enumerate() {
        // The second read is 2 cycles after the first, so at most one beat after it.
        assert!([200 - count, 201 - count].contains(&value), "{k}: {log:?}");
    }
    assert!(log[0].0 > log[49].0 && log[49].0 > 0, "{log:?}");
}

/// Code in RAM that beats write anew, the same words 99 times and a `BKPT` at 400: the core runs into the `BKPT` within
/// one turn of its loop, 4 cycles, in every slicing.
#[test]
fn a_beat_overwrites_the_code_that_runs() {
    const CODE: u32 = 0x1000;
    // MOVS r0, #1; B back to it.
    let turn = u32::from(movs(0, 1)) | 0xE7FD << 16;
    let mut setup: Vec<Op> = (0..99).map(|k| S(0, 4 * k, turn)).collect();
    setup.push(S(0, 4 * 99, u32::from(BKPT) << 16 | u32::from(BKPT)));
    setup.push(S(0, CODE, turn));
    setup.extend(start_at(0, DMA, 0x481, (RAM, RAM + CODE, 100)));
    // BX r1 (T1, §C2.4.29).
    let program = [&mov32(1, RAM + CODE + 1)[..], &[0x4708]].concat();
    let core = sliced(|| machine(&[&setup], &program, &[BKPT]), 1_000);
    let stop = core.stop().expect("the core runs into the BKPT");
    assert!([RAM + CODE, RAM + CODE + 2].contains(&stop.pc), "{stop:x?}");
    assert!((at(401)..=at(405)).contains(&stop.at), "{stop:?}");
}

/// Two circles over the wire, from memory by `BenchFifo` 0 into memory by `BenchFifo` 1, with their interrupts at each
/// half and each end, the 2D unit once, and a burst per wrap into `BenchPort`: a warmed run allocates nothing.
#[test]
fn a_warmed_run_of_channels_with_their_interrupts_allocates_nothing() {
    let circle = |n: u32, ctrl, src, dst| start_at(0, DMA + 0x20 * n, ctrl, (src, dst, 8));
    let setup = [
        &[W(0, FIFO + 0x04, 20), W(0, FIFO, 4)][..],
        &[W(0, FIFO2 + 0x04, 20), W(0, FIFO2, 0xE)],
        &[W(0, 0x1004, 99), W(0, 0x1000, 1)],
        &circle(0, 0x34A7, RAM, register(FIFO + 0x10)),
        &circle(1, 0x2527, register(FIFO2 + 0x08), RAM + 0x100),
        &circle(2, 0x3_54A1, RAM, register(PORT + 0x40)),
        &rises_at_400(8),
    ]
    .concat();
    // The handler clears both channels' flags, and the unit's: LDR r0, STATUS; STR r0, STATUS, of each.
    let clear = |rn, offset| [ldr_imm(0, rn, offset), str_imm(0, rn, offset)];
    let isr = [
        &clear(4, 0x10)[..],
        &clear(4, 0x30),
        &clear(5, 0x04),
        &[BX_LR],
    ]
    .concat();
    let program = [
        &mov32(4, register(DMA))[..],
        &mov32(5, register(DMA + 0x100)),
        &sleeper(WFI),
    ]
    .concat();
    let mut core = machine(&[&setup], &program, &isr);
    core.run_until(at(10_000));
    let warmed = counts(core.bus(), 10_000);
    assert!(
        warmed.beats[..3].iter().all(|&n| n > 100) && warmed.pixels == 200,
        "{warmed:?}"
    );
    let mut end = 10_000;
    let counted = allocations(|| {
        for _ in 0..50 {
            end += 300;
            core.run_until(at(end));
        }
    });
    assert_eq!(core.stop(), None);
    assert!(counts(core.bus(), end).blocks > warmed.blocks + 100);
    assert_eq!(counted, 0);
}
