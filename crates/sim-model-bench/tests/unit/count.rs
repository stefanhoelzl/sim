//! The count of the example `instructions` (`examples/shared/count.rs`), from which `tools/bench/rates.py` writes the
//! rates of the competitors' bench clock: a window that sleeps and takes interrupts, against a count by hand. No other
//! test shows a wrong one, since a kernel's lines are the same at any rate.

use sim::memory::{Bus, Transfer, Width};
use sim::time::Instant;
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{FLASH, SRAM, SRAM_SIZE, TestMachine};
use sim_model_cortex_m::{CortexM, CortexMConfig};

use crate::{BENCH, CLOCK};

#[path = "../../examples/shared/count.rs"]
mod shared;

use shared::{Count, count_to_stop};

/// Where the program and the handler of the interrupt 100, the line of `BenchDma`'s channel 0, lie.
const ENTRY: u32 = FLASH + 0x400;
const HANDLER: u32 = FLASH + 0x800;

/// `CPSID i`, `CPSIE i`, `WFI`, and `BKPT #0`.
const CPSID: u16 = 0xB672;
const CPSIE: u16 = 0xB662;
const WFI: u16 = 0xBF30;
const BKPT: u16 = 0xBE00;
/// `MOVW r2, #0xE10C; MOVT r2, #0xE000; MOVS r3, #16; STR r3, [r2]`: `NVIC_ISER3` turns the interrupt 100 on. Four
/// instructions of 5 cycles.
const ENABLE: [u16; 6] = [0xF24E, 0x120C, 0xF2CE, 0x0200, 0x2310, 0x6013];

/// The count of `program` and `handler` to their `BKPT`, beside a block of 100 words of channel 0, which raises its line
/// at the cycle 400 and leaves it high.
fn count(program: &[u16], handler: &[u16]) -> Count {
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(CLOCK));
    let flash = bus.view_mut(FLASH).expect("the flash has a view");
    let mut put = |addr: u32, bytes: &[u8]| {
        let at = (addr - FLASH) as usize;
        flash[at..at + bytes.len()].copy_from_slice(bytes);
    };
    put(FLASH, &(SRAM + SRAM_SIZE).to_le_bytes());
    put(FLASH + 4, &(ENTRY | 1).to_le_bytes());
    put(FLASH + 4 * (16 + 100), &(HANDLER | 1).to_le_bytes());
    for (addr, code) in [(ENTRY, program), (HANDLER, handler)] {
        let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        put(addr, &bytes);
    }
    // SRC, DST, COUNT, and CTRL of channel 0: EN, DONEIE, SINC, DINC, words, by software.
    for (offset, value) in [(4, SRAM), (8, SRAM + 0x800), (12, 100), (0, 0x583)] {
        let word = Transfer::new(BENCH + 0xB000 + offset, Width::W32).expect("an aligned word");
        bus.write(word, value, || Instant::from_ps(0))
            .expect("the channel takes the word");
    }
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let translator = Translator::new().expect("the translator builds");
    count_to_stop(
        &mut CortexM::new(config, bus, translator),
        Instant::from_ps(0),
    )
}

/// The line stays high over the handler's return, so each return chains into the same handler, IPSR unchanged. The
/// program: `ENABLE`, `MOVS r4, #3`, and `WFI`, 7 cycles, then asleep to 400. The handler, taken three times: `SUBS r4,
/// #1`, `BEQ` to the `BKPT`, `BX lr`, which the last one doesn't reach. So 6 + 3 + 3 + 2 instructions, and 393 cycles
/// asleep, three entries of 12, and two returns of 10.
#[test]
fn a_tail_chain_into_the_same_handler_holds_no_instruction() {
    let program = [&ENABLE[..], &[0x2403, WFI, 0xE7FD]].concat();
    let count = count(&program, &[0x3C01, 0xD000, 0x4770, BKPT]);
    assert_eq!((count.instructions, count.idle), (14, 393 + 36 + 20));
}

/// A masked `WFI` wakes without an entry: `CPSIE`, the first instruction after it, counts, and the entry after that one
/// doesn't. The program sleeps from 8 to 400.
#[test]
fn a_masked_sleep_ends_with_an_instruction() {
    let program = [&[CPSID][..], &ENABLE, &[WFI, CPSIE, 0xE7FD]].concat();
    let count = count(&program, &[BKPT]);
    // To 400, CPSIE's 2, the entry's 12, and the BKPT's 1.
    let want = Count {
        cycles: 415,
        idle: 392 + 12,
        instructions: 7,
    };
    assert_eq!(count, want);
}

/// A masked `WFI` that wakes straight into a second one: the second, which starts and ends asleep, counts. The interrupt
/// pends, so it ends at once, and `CPSIE` follows it.
#[test]
fn a_masked_sleep_that_wakes_into_another_counts_the_second_instruction() {
    let program = [&[CPSID][..], &ENABLE, &[WFI, WFI, CPSIE, 0xE7FD]].concat();
    let count = count(&program, &[BKPT]);
    // As with one `WFI`, and the second one's cycle.
    let want = Count {
        cycles: 416,
        idle: 392 + 12,
        instructions: 8,
    };
    assert_eq!(count, want);
}
