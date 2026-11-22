//! Deferred writers on the bench machine (machine-description.md "Deferred writers", crates/sim-periph-stm32/spec/gpdma GPDMA-064-instant-timing): GPDMA1 defers its
//! beats into plain memory. The deferral cases (`tests/firmware/deferral.c`: the core reads destinations
//! mid-transfer, writes sources ahead of the copy, reads the channel registers, calls code a channel copies into
//! RAM) run to their exit with the guest output the instant-exact transfers give.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, ImageKind, Interest, Recorder, Tap};
use sim_profile::Counter;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const READ: &[u8] = include_bytes!("firmware/deferral-read.elf");
const CODE: &[u8] = include_bytes!("firmware/deferral-code.elf");
const CODE_FIRST: &[u8] = include_bytes!("firmware/deferral-code-first.elf");

/// The vector table: its device entries are read at every interrupt entry.
const VECTORS: std::ops::Range<u32> = 0x0800_0040..0x0800_0240;

/// The bench board with a tap on the device vectors, `elf` loaded.
fn board(elf: &[u8]) -> Box<Board<MemConsole>> {
    let mut board = Box::new(Board::new(Bench::new(), MemConsole::new()));
    board.machine().add_tap(Tap {
        range: VECTORS,
        interest: Interest::Accesses,
        master: None,
    });
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    board
}

/// The output of a deferral case run to its exit and the interrupt entries it made (vector reads).
fn exit_output(elf: &[u8]) -> (String, usize) {
    let mut board = board(elf);
    let mut entries = 0;
    let mut exited = false;
    for _ in 0..40 {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(250_000_000))
            .unwrap();
        entries += board.machine().take_tap_hits().len();
        if exit != Exit::TimeReached {
            exited = true;
            break;
        }
    }
    assert!(exited, "the case exits");
    assert!(entries > 0, "the case takes completion interrupts");
    let stdout = String::from_utf8(board.semihosting().console().stdout.clone()).unwrap();
    (stdout, entries)
}

/// The value of `key=` in `out`, as a number.
fn value(out: &str, key: &str) -> u32 {
    let field = out
        .split([' ', '\n'])
        .find_map(|f| f.strip_prefix(key))
        .unwrap();
    field.parse().unwrap()
}

#[test]
fn the_core_sees_deferred_beats_at_their_instants() {
    let (out, _) = exit_output(READ);
    assert!(out.ends_with("BENCH-END ok\n"), "{out}");
    assert_eq!(
        value(&out, "halves="),
        3,
        "{out}: channel 2's half transfers"
    );
    assert!(
        value(&out, "loops=") > 20,
        "{out}: the core polled during the copies"
    );
}

#[test]
fn code_from_a_dma_destination_runs_as_the_beats_wrote_it() {
    let (out, _) = exit_output(CODE);
    assert!(
        value(&out, "old=") > 0 && value(&out, "copied=") > 0,
        "{out}: calls of not yet copied and of copied functions"
    );
    let (first, _) = exit_output(CODE_FIRST);
    assert!(first.ends_with("BENCH-END ok\n"), "{first}");
}

/// The output of `elf` run to its exit on the bench board with the register image off for `off`, its kind flips,
/// and the board.
fn kinds_run(elf: &[u8], off: &[ImageKind]) -> (String, u64, Board<MemConsole>) {
    let jit = EngineConfig::default();
    let mut board = Board::with_image_off(
        Bench::new(),
        MemConsole::new(),
        jit,
        Recorder::counting(),
        off,
    );
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let mut exited = false;
    for _ in 0..40 {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(250_000_000))
            .unwrap();
        if exit != Exit::TimeReached {
            exited = true;
            break;
        }
    }
    assert!(exited, "the case exits");
    let flips = board.machine().profiler().counts()[Counter::KindFlips];
    let stdout = String::from_utf8(board.semihosting().console().stdout.clone()).unwrap();
    (stdout, flips, board)
}

/// The `CxBR1` and `CxDAR` words of the channels the read case runs (0, 2 and 12; RM0456 r7 §17.8: channel x at
/// 0x50 + 0x80 x, `CxBR1` at 0x48 and `CxDAR` at 0x50 from there, as `plat.h`'s `GPDMA_CH`).
fn channel_words() -> impl Iterator<Item = u32> {
    let gpdma = sim_periph_stm32::u585::GPDMA1.base.get();
    [0, 2, 12]
        .into_iter()
        .flat_map(move |x| [0x48, 0x50].map(|reg| gpdma + 0x50 + 0x80 * x + reg))
}

/// GPDMA1 is a deferred writer, so its words get no load or store kind: the core's reads of the channels' `BR1`,
/// `DAR`, and `SR` while three channels copy reach the model, which catches its beats up first, so the output is
/// the one with load and store kinds off: a kind on a channel's word would serve its value as of the last catch-up,
/// or store into it past the catch-up. The kinds set are the other models' (`plat_init`'s loads and stores of `RCC`
/// and `FLASH` words). The channel words are mapped all the same.
///
/// Not run with DMA batching off: the machine's bus host always batches (`BusHost::batch`); batching off exists
/// only on the peripheral harness's host, where `sim-periph-stm32`'s `gpdma_batch` property tests compare it with
/// batching on.
#[test]
fn the_gpdma_words_get_no_load_kind_and_reads_mid_transfer_see_every_beat() {
    let (on, flips, mut board) = kinds_run(READ, &[]);
    let (off, none, _) = kinds_run(READ, &[ImageKind::Load, ImageKind::Store]);
    assert!(on.ends_with("BENCH-END ok\n"), "{on}");
    assert_eq!(on, off);
    assert!(flips > 0 && none == 0, "{flips} {none}");
    let m = board.machine();
    for addr in channel_words() {
        assert!(m.image_at(addr).is_some(), "{addr:#x} is mapped");
    }
}
