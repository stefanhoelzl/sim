//! A restore with the `Gdb` probe on the real board (snapshots.md; A-machine-2 S3): packets go in as
//! host requests, the replies come out of the probe's sink (helpers as in `gdb_rsp.rs`). The core runs a counting
//! loop at [`LOOP`] in flash; connecting halts it at the reset handler.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_gdb::Gdb;
use sim_machine::{EngineConfig, Exit, ProbeId};
use sim_periph::SimDuration;
use sim_semihost::MemConsole;

const FLASH: u32 = 0x0800_0000;
/// The loop: `movs r0, #0` at `LOOP`, `adds r0, #1` at `LOOP + 2`, `b LOOP + 2` at `LOOP + 4`.
const LOOP: u32 = FLASH + 0x10;
const CODE: [u16; 3] = [0x2000, 0x3001, 0xE7FD];
/// One run step: long enough for many loop rounds at the 4 MHz reset clock.
const SLICE: SimDuration = SimDuration::from_ps(100_000_000);

struct Session {
    board: Board<MemConsole>,
    id: ProbeId,
}

impl Session {
    /// The board with the loop in flash and the stub connected.
    fn new() -> Self {
        let (mut board, id) = Board::with_probe(
            Bench::new(),
            MemConsole::new(),
            EngineConfig::default(),
            Gdb::new(Vec::new()),
        );
        let vectors: Vec<u8> = [0x2001_0000, LOOP | 1, LOOP | 1, LOOP | 1]
            .iter()
            .flat_map(|w: &u32| w.to_le_bytes())
            .collect();
        let code: Vec<u8> = CODE.iter().flat_map(|h| h.to_le_bytes()).collect();
        assert!(board.machine().write_memory(FLASH, &vectors));
        assert!(board.machine().write_memory(LOOP, &code));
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

/// A restore attaches the probes again (snapshots.md "Restoring"): the debugger waiting for the stop of its `c` gets
/// the stop reply of the restored, halted target, and goes on from the restored state.
#[test]
fn a_restore_while_the_debugger_waits_for_a_stop_reports_the_halted_target() {
    let mut s = Session::new();
    assert_eq!(s.board.machine().run_for(SLICE).unwrap(), Exit::Halted);
    let snapshot = s.board.machine().snapshot().unwrap();
    assert_eq!(
        s.send(&frame("c")),
        (Exit::TimeReached, "+".to_owned()),
        "running, no stop yet"
    );
    s.board.machine().restore(&snapshot).unwrap();
    let before = s.output().len();
    assert_eq!(s.board.machine().run_for(SLICE).unwrap(), Exit::Halted);
    let out = String::from_utf8_lossy(&s.output()[before..]).into_owned();
    assert_eq!(out, "$S05#b8");
    assert_eq!(s.reg(15), LOOP, "the restored state");
    assert_eq!(s.stop("s"), (LOOP + 2, 0), "and the debugger goes on");
}
