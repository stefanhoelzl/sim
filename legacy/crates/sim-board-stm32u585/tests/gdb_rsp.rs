//! Scripted GDB Remote Serial Protocol sessions with the `Gdb` probe on the real board (`Board::with_probe`,
//! A-machine-1b S2): packets go in as host requests, the replies (with the acknowledgments) come out of the
//! probe's sink. The core runs a counting loop (`movs r0, #0` / `adds r0, #1` / `b`) at [`LOOP`] in flash, or the
//! same loop in SRAM; connecting halts it at the reset handler.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_gdb::Gdb;
use sim_machine::{EngineConfig, Exit, ProbeId};
use sim_periph::{Instant, SimDuration};
use sim_semihost::MemConsole;

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
/// The loop in flash: `movs r0, #0` at `LOOP`, `adds r0, #1` at `LOOP + 2`, `b LOOP + 2` at `LOOP + 4`.
const LOOP: u32 = FLASH + 0x10;
const CODE: [u16; 3] = [0x2000, 0x3001, 0xE7FD];
/// One run step: long enough for many loop rounds at the 4 MHz reset clock.
const SLICE: SimDuration = SimDuration::from_ps(100_000_000);

struct Session {
    board: Board<MemConsole>,
    id: ProbeId,
}

impl Session {
    /// The board with the loop at `entry` (flash or SRAM) and the stub connected.
    fn new(entry: u32) -> Self {
        let (mut board, id) = Board::with_probe(
            Bench::new(),
            MemConsole::new(),
            EngineConfig::default(),
            Gdb::new(Vec::new()),
        );
        let vectors: Vec<u8> = [0x2001_0000, entry | 1, LOOP | 1, LOOP | 1]
            .iter()
            .flat_map(|w: &u32| w.to_le_bytes())
            .collect();
        let code: Vec<u8> = CODE.iter().flat_map(|h| h.to_le_bytes()).collect();
        assert!(board.machine().write_memory(FLASH, &vectors));
        assert!(board.machine().write_memory(LOOP, &code));
        assert!(board.machine().write_memory(SRAM, &code));
        Self { board, id }
    }

    fn output(&mut self) -> &[u8] {
        self.board
            .machine()
            .probe::<Gdb<Vec<u8>>>(self.id)
            .unwrap()
            .sink()
    }

    /// Sends `bytes`, runs one slice: how the run ended and what the stub wrote.
    fn send(&mut self, bytes: &[u8]) -> (Exit, String) {
        let before = self.output().len();
        self.board.machine().host_request(self.id, bytes);
        let exit = self.board.machine().run_for(SLICE).unwrap();
        (
            exit,
            String::from_utf8_lossy(&self.output()[before..]).into_owned(),
        )
    }

    /// The reply payload to `payload` with the core halted afterwards.
    fn ask(&mut self, payload: &str) -> String {
        let (exit, out) = self.send(&frame(payload));
        assert_eq!(exit, Exit::Halted, "{payload}: {out}");
        let body = out
            .strip_prefix("+$")
            .unwrap_or_else(|| panic!("{payload}: {out}"));
        let (body, _) = body.rsplit_once('#').unwrap();
        body.to_owned()
    }

    /// Register `n` as a word.
    fn reg(&mut self, n: u32) -> u32 {
        let hex = self.ask(&format!("p{n:x}"));
        u32::from_str_radix(&hex, 16).unwrap().swap_bytes()
    }

    /// Uses up the eight FPB comparators with breakpoints at code that never runs.
    fn fill_comparators(&mut self) {
        for n in 0..8 {
            assert_eq!(self.ask(&format!("Z1,{:x},2", FLASH + 0x100 + 2 * n)), "OK");
        }
        let full = self.ask(&format!("Z1,{:x},2", FLASH + 0x110));
        assert_eq!(full, "E1c", "eight comparators");
    }

    /// Resumes with `cmd` (`c` or `s`) until the core halts with `SIGTRAP`: the PC and r0 there.
    fn stop(&mut self, cmd: &str) -> (u32, u32) {
        assert_eq!(
            self.send(&frame(cmd)),
            (Exit::Halted, "+$S05#b8".to_owned()),
            "{cmd}"
        );
        (self.reg(15), self.reg(0))
    }
}

/// `$payload#cs`.
fn frame(payload: &str) -> Vec<u8> {
    let sum = payload.bytes().fold(0_u8, u8::wrapping_add);
    format!("${payload}#{sum:02x}").into_bytes()
}

#[test]
fn connecting_halts_the_core_at_the_reset_handler() {
    let mut s = Session::new(LOOP);
    assert_eq!(s.board.machine().run_for(SLICE).unwrap(), Exit::Halted);
    let frozen = s.board.machine().now();
    assert_eq!(s.ask("?"), "S05");
    assert_eq!(s.reg(15), LOOP, "pc");
    assert_eq!(s.reg(13), 0x2001_0000, "sp");
    assert_eq!(
        s.board.machine().now(),
        frozen,
        "time stands still while halted"
    );
}

#[test]
fn a_hardware_breakpoint_stops_every_round_and_steps_go_one_instruction() {
    let mut s = Session::new(LOOP);
    assert_eq!(s.ask(&format!("Z1,{:x},2", LOOP + 2)), "OK");
    assert_eq!(s.stop("c"), (LOOP + 2, 0));
    assert_eq!(
        s.stop("c"),
        (LOOP + 2, 1),
        "the breakpoint instruction ran once"
    );
    assert_eq!(s.stop("s"), (LOOP + 4, 2));
    assert_eq!(s.stop("s"), (LOOP + 2, 2), "the branch");
    assert_eq!(s.ask(&format!("z1,{:x},2", LOOP + 2)), "OK");
    assert_eq!(
        s.send(&frame("c")),
        (Exit::TimeReached, "+".to_owned()),
        "runs on"
    );
}

#[test]
fn without_a_free_comparator_a_software_breakpoint_is_written_into_ram() {
    let mut s = Session::new(SRAM);
    s.fill_comparators();
    assert_eq!(s.ask(&format!("Z0,{:x},2", SRAM + 2)), "OK");
    assert_eq!(
        s.ask(&format!("m{SRAM:x},6")),
        "002000befde7",
        "BKPT #0 over adds"
    );
    assert_eq!(s.stop("c"), (SRAM + 2, 0));
    assert_eq!(s.ask(&format!("z0,{:x},2", SRAM + 2)), "OK");
    assert_eq!(s.ask(&format!("m{SRAM:x},6")), "00200130fde7", "restored");
    assert_eq!(s.stop("s"), (SRAM + 4, 1), "the restored instruction runs");
}

#[test]
fn a_software_breakpoint_in_code_that_already_ran_is_hit() {
    let mut s = Session::new(SRAM);
    assert_eq!(s.send(&frame("c")).0, Exit::TimeReached);
    assert_eq!(s.send(b"\x03").1, "$S02#b5");
    s.fill_comparators();
    assert_eq!(s.ask(&format!("Z0,{:x},2", SRAM + 2)), "OK");
    let (pc, r0) = s.stop("c");
    assert_eq!(
        (pc, r0 > 0),
        (SRAM + 2, true),
        "the translated loop saw the BKPT write"
    );
    assert_eq!(s.ask(&format!("z0,{:x},2", SRAM + 2)), "OK");
    assert_eq!(s.stop("s"), (SRAM + 4, r0 + 1));
}

#[test]
fn registers_and_memory_read_and_write_through_the_debug_port() {
    let mut s = Session::new(LOOP);
    assert_eq!(s.ask("g").len(), 2 * 220);
    assert_eq!(s.ask("P0=efbeadde"), "OK");
    assert_eq!(s.reg(0), 0xDEAD_BEEF);
    assert_eq!(s.ask("P19=000000000000f03f"), "OK", "d0 = 1.0");
    assert_eq!(s.ask("p19"), "000000000000f03f");
    assert_eq!(s.ask("p29"), "00000000", "fpscr");
    assert_eq!(s.ask(&format!("M{:x},4:11223344", SRAM + 0x100)), "OK");
    assert_eq!(s.ask(&format!("m{:x},4", SRAM + 0x100)), "11223344");
    assert_eq!(s.ask("ma0000000,4"), "E0e", "nothing answers");
}

#[test]
fn an_interrupt_stops_the_running_core_with_sigint() {
    let mut s = Session::new(LOOP);
    assert_eq!(s.send(&frame("c")), (Exit::TimeReached, "+".to_owned()));
    let (exit, out) = s.send(b"\x03");
    assert_eq!((exit, out.as_str()), (Exit::Halted, "$S02#b5"));
    assert!(
        s.board.machine().now() < Instant::from_ps(2 * SLICE.as_ps()),
        "halted in the second slice"
    );
    assert_eq!(s.ask("?"), "S02");
    assert!(s.reg(0) > 0, "the loop ran");
}

#[test]
fn bad_checksums_retransmissions_and_split_packets() {
    let mut s = Session::new(LOOP);
    assert_eq!(s.send(b"$g#00"), (Exit::Halted, "-".to_owned()));
    assert_eq!(s.send(b"$?#3f").1, "+$S05#b8");
    assert_eq!(s.send(b"-").1, "$S05#b8");
    assert_eq!(s.send(b"$qAtt").1, "");
    assert_eq!(s.send(b"ached#8").1, "");
    assert_eq!(s.send(b"f").1, "+$1#31");
}

#[test]
fn the_target_description_and_the_features_are_offered() {
    let mut s = Session::new(LOOP);
    assert_eq!(
        s.ask("qSupported:swbreak+"),
        "PacketSize=1000;qXfer:features:read+"
    );
    let xml = s.ask("qXfer:features:read:target.xml:0,ffff");
    assert!(xml.starts_with("l<?xml version=\"1.0\"?>"), "{xml}");
    for feature in ["arm.m-profile", "arm.m-system", "arm.vfp"] {
        assert!(
            xml.contains(&format!("<feature name=\"org.gnu.gdb.{feature}\">")),
            "{feature}"
        );
    }
    assert_eq!(s.ask("vMustReplyEmpty"), "");
}

#[test]
fn detach_lets_the_core_run_and_kill_ends_the_run() {
    let mut s = Session::new(LOOP);
    s.ask(&format!("Z1,{:x},2", LOOP + 2));
    assert_eq!(
        s.send(&frame("D")),
        (Exit::TimeReached, "+$OK#9a".to_owned()),
        "no breakpoint left"
    );
    let mut s = Session::new(LOOP);
    assert_eq!(s.send(&frame("k")), (Exit::ProbeExit(0), "+".to_owned()));
}
