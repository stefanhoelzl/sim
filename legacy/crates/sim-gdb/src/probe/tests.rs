use std::io;

use super::*;
use crate::tests::Fake;

const CODE: u32 = 0x2000_0100;
const DFSR_BKPT: u32 = 1 << 1;

/// A sink that takes nothing.
#[derive(Debug)]
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("gone"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A core with registers by selection and code at [`CODE`], the stub connected and the core halted.
fn connected() -> (Fake, Gdb<Vec<u8>>) {
    let mut t = Fake::new();
    for sel in 0..=0x21 {
        t.regs.insert(sel, 0x1000 + u32::from(sel));
    }
    t.put(CODE, &[0x00, 0x20, 0x01, 0x30, 0xFD, 0xE7]);
    let mut g = Gdb::new(Vec::new());
    assert_eq!(g.on_event(DebugEvent::Attached, &mut t), ProbeAction::Pass);
    t.dfsr = DFSR_HALTED;
    assert_eq!(
        g.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Continue
    );
    (t, g)
}

/// The output of `g` for the host request `bytes`.
fn request(g: &mut Gdb<Vec<u8>>, t: &mut Fake, bytes: &[u8]) -> (ProbeAction, String) {
    let before = g.sink().len();
    let action = g.on_event(DebugEvent::HostRequest(bytes), t);
    (
        action,
        String::from_utf8_lossy(&g.sink()[before..]).into_owned(),
    )
}

/// The reply payload to the packet `payload` (acknowledged, with a good checksum).
fn ask(g: &mut Gdb<Vec<u8>>, t: &mut Fake, payload: &str) -> String {
    let (action, out) = request(g, t, &packet::frame(payload.as_bytes()));
    assert_eq!(action, ProbeAction::Continue);
    let reply = out
        .strip_prefix("+$")
        .unwrap_or_else(|| panic!("{payload}: {out}"));
    let (body, sum) = reply.rsplit_once('#').unwrap();
    assert_eq!(
        packet::frame(body.as_bytes()),
        format!("${body}#{sum}").as_bytes()
    );
    body.to_owned()
}

/// The core halts with `dfsr`; the stub's output.
fn halt(g: &mut Gdb<Vec<u8>>, t: &mut Fake, dfsr: u32) -> String {
    t.dfsr = dfsr;
    let before = g.sink().len();
    assert_eq!(g.on_event(DebugEvent::Halted, t), ProbeAction::Continue);
    assert_eq!(t.dfsr, 0, "the reason is cleared");
    String::from_utf8_lossy(&g.sink()[before..]).into_owned()
}

#[test]
fn connecting_halts_the_core_and_its_halt_gets_no_reply() {
    let (t, g) = connected();
    assert_eq!(t.dhcsr, 0b11, "C_DEBUGEN | C_HALT");
    assert!(t.fp_enable);
    assert_eq!(t.dfsr, 0);
    assert_eq!(g.sink()[..], [0_u8; 0]);
    assert!(g.error().is_none());
    assert!(format!("{g:?}").starts_with("Gdb { sink: [], rx: Decoder"));
}

#[test]
fn the_stop_reason_and_the_queries_are_answered() {
    let (mut t, mut g) = connected();
    assert_eq!(request(&mut g, &mut t, b"$?#3f").1, "+$S05#b8");
    assert_eq!(
        ask(&mut g, &mut t, "qSupported:multiprocess+;swbreak+"),
        "PacketSize=1000;qXfer:features:read+"
    );
    assert_eq!(ask(&mut g, &mut t, "qAttached"), "1");
    assert_eq!(ask(&mut g, &mut t, "qC"), "");
    assert_eq!(ask(&mut g, &mut t, "vMustReplyEmpty"), "");
    assert_eq!(ask(&mut g, &mut t, ""), "");
}

#[test]
fn the_target_description_reads_in_parts() {
    let (mut t, mut g) = connected();
    let mut xml = String::new();
    loop {
        let part = ask(
            &mut g,
            &mut t,
            &format!("qXfer:features:read:target.xml:{:x},100", xml.len()),
        );
        let (kind, data) = part.split_at(1);
        xml.push_str(data);
        if kind == "l" {
            break;
        }
        assert_eq!((kind, data.len()), ("m", 0x100));
    }
    assert_eq!(xml, target::description());
    assert_eq!(
        ask(&mut g, &mut t, "qXfer:features:read:target.xml:ffff,10"),
        "l"
    );
    assert_eq!(
        ask(&mut g, &mut t, "qXfer:features:read:other.xml:0,10"),
        "E16"
    );
    assert_eq!(ask(&mut g, &mut t, "qXfer:features:read:target.xml"), "E16");
    assert_eq!(
        ask(&mut g, &mut t, "qXfer:features:read:target.xml:0"),
        "E16"
    );
}

#[test]
fn registers_read_and_write_while_halted() {
    let (mut t, mut g) = connected();
    let all = ask(&mut g, &mut t, "g");
    assert_eq!(all.len(), 2 * 220);
    assert!(all.starts_with("00100000011000000"), "{all}");
    assert_eq!(ask(&mut g, &mut t, "pf"), "0f100000", "pc");
    assert_eq!(ask(&mut g, &mut t, "P0=78563412"), "OK");
    assert_eq!(t.reg(0), 0x1234_5678);
    let mut new = ask(&mut g, &mut t, "g");
    new.replace_range(8..16, "efbeadde");
    assert_eq!(ask(&mut g, &mut t, &format!("G{new}")), "OK");
    assert_eq!(t.reg(1), 0xDEAD_BEEF);
    for bad in ["p2a", "pzz", "P0", "P0=zz", "P0=12", "Pzz=00", "G00", "G0"] {
        assert_eq!(ask(&mut g, &mut t, bad), "E16", "{bad}");
    }
}

#[test]
fn memory_reads_and_writes_go_through_the_access_port() {
    let (mut t, mut g) = connected();
    assert_eq!(ask(&mut g, &mut t, &format!("m{CODE:x},6")), "00200130fde7");
    assert_eq!(
        ask(&mut g, &mut t, &format!("M{:x},2:a5", CODE + 1)),
        "E16",
        "length"
    );
    assert_eq!(
        ask(&mut g, &mut t, &format!("M{:x},2:a55a", CODE + 1)),
        "OK"
    );
    assert_eq!(t.get(CODE, 4), [0x00, 0xA5, 0x5A, 0x30]);
    assert_eq!(
        ask(&mut g, &mut t, "m0,1000").len(),
        2 * 0x800,
        "at most half a packet"
    );
    for bad in ["m0", "mx,1", "m0,x", "M0,1", "M0,1:x", "M0:00"] {
        assert_eq!(ask(&mut g, &mut t, bad), "E16", "{bad}");
    }
    t.fail_at = Some(t.accesses);
    assert_eq!(ask(&mut g, &mut t, "m0,4"), "E0e");
    t.fail_at = Some(t.accesses);
    assert_eq!(ask(&mut g, &mut t, "M0,1:00"), "E0e");
}

/// The stub connected to a core with one comparator.
fn one_comparator() -> (Fake, Gdb<Vec<u8>>) {
    let (mut t, mut g) = connected();
    t.num_code = 1;
    g.on_event(DebugEvent::Attached, &mut t);
    (t, g)
}

#[test]
fn breakpoints_use_the_fpb_then_bkpt() {
    let (mut t, mut g) = one_comparator();
    assert_eq!(ask(&mut g, &mut t, &format!("Z1,{CODE:x},2")), "OK");
    assert_eq!(t.comps[0], CODE | 1);
    assert_eq!(
        ask(&mut g, &mut t, &format!("Z1,{:x},2", CODE + 2)),
        "E1c",
        "no comparator left"
    );
    assert_eq!(ask(&mut g, &mut t, &format!("Z0,{:x},2", CODE + 2)), "OK");
    assert_eq!(t.get(CODE + 2, 2), [0x00, 0xBE]);
    assert_eq!(ask(&mut g, &mut t, &format!("z0,{:x},2", CODE + 2)), "OK");
    assert_eq!(t.get(CODE + 2, 2), [0x01, 0x30]);
    assert_eq!(ask(&mut g, &mut t, &format!("z1,{CODE:x},2")), "OK");
    assert_eq!(t.comps[0], 0);
}

#[test]
fn breakpoints_that_cannot_be_set_get_an_error() {
    let (mut t, mut g) = one_comparator();
    t.rom = Some(CODE + 2);
    assert_eq!(ask(&mut g, &mut t, &format!("Z1,{CODE:x},2")), "OK");
    assert_eq!(
        ask(&mut g, &mut t, &format!("Z0,{:x},2", CODE + 2)),
        "E0e",
        "code that a write cannot change"
    );
    assert_eq!(
        ask(&mut g, &mut t, "Z2,0,4"),
        "",
        "watchpoints are not supported"
    );
    assert_eq!(ask(&mut g, &mut t, "Z1,x,2"), "E16");
    assert_eq!(ask(&mut g, &mut t, "Z1,0"), "E16", "no kind");
    assert_eq!(ask(&mut g, &mut t, "Z1"), "E16");
    t.fail_at = Some(t.accesses);
    assert_eq!(ask(&mut g, &mut t, &format!("z1,{CODE:x},2")), "E0e");
}

#[test]
fn a_running_core_takes_no_register_or_resume_packets() {
    let (mut t, mut g) = connected();
    assert_eq!(request(&mut g, &mut t, &packet::frame(b"c")).1, "+");
    assert_eq!(t.dhcsr, 0b001, "running");
    assert_eq!(
        ask(&mut g, &mut t, "g"),
        "E10",
        "registers need a halted core"
    );
    assert_eq!(ask(&mut g, &mut t, "c"), "E10");
    assert_eq!(halt(&mut g, &mut t, DFSR_BKPT), "$S05#b8");
}

#[test]
fn continue_and_step_reply_when_the_core_halts() {
    let (mut t, mut g) = connected();
    request(&mut g, &mut t, &packet::frame(b"c"));
    assert_eq!(halt(&mut g, &mut t, DFSR_BKPT), "$S05#b8");
    assert_eq!(
        request(
            &mut g,
            &mut t,
            &packet::frame(format!("s{:x}", CODE + 2).as_bytes())
        )
        .1,
        "+"
    );
    assert_eq!(t.dhcsr, 0b101, "C_STEP");
    assert_eq!(t.reg(15), CODE + 2);
    assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "$S05#b8");
    assert_eq!(ask(&mut g, &mut t, "?"), "S05");
    assert_eq!(ask(&mut g, &mut t, "cx"), "E16");
    t.fail_at = Some(t.accesses);
    assert_eq!(ask(&mut g, &mut t, "c"), "E0e");
}

#[test]
fn an_interrupt_halts_a_running_core_with_sigint() {
    let (mut t, mut g) = connected();
    assert_eq!(
        request(&mut g, &mut t, b"\x03").1,
        "",
        "halted: nothing to interrupt"
    );
    request(&mut g, &mut t, &packet::frame(b"c"));
    assert_eq!(request(&mut g, &mut t, b"\x03").1, "");
    assert_eq!(t.dhcsr, 0b011, "C_HALT");
    assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "$S02#b5");
    assert_eq!(ask(&mut g, &mut t, "?"), "S02");
    request(&mut g, &mut t, &packet::frame(b"c"));
    request(&mut g, &mut t, b"\x03");
    assert_eq!(
        halt(&mut g, &mut t, DFSR_HALTED | DFSR_BKPT),
        "$S05#b8",
        "a breakpoint at the same time"
    );
}

#[test]
fn acknowledgments_and_bad_checksums() {
    let (mut t, mut g) = connected();
    assert_eq!(request(&mut g, &mut t, b"$g#00").1, "-");
    assert_eq!(request(&mut g, &mut t, b"$?#3f+").1, "+$S05#b8");
    assert_eq!(request(&mut g, &mut t, b"-").1, "$S05#b8", "retransmitted");
    assert_eq!(request(&mut g, &mut t, b"+").1, "");
    assert_eq!(request(&mut g, &mut t, b"$?").1, "", "a packet in pieces");
    assert_eq!(request(&mut g, &mut t, b"#3").1, "");
    assert_eq!(request(&mut g, &mut t, b"f$qAt").1, "+$S05#b8");
    assert_eq!(request(&mut g, &mut t, b"tached#8f").1, "+$1#31");
}

/// `payload` gets `E0e` while any of its accesses faults (each in turn, after `setup`) and another reply once
/// none does.
fn faults_each_access(setup: &str, payload: &str) {
    for n in 0.. {
        let (mut t, mut g) = connected();
        if !setup.is_empty() {
            assert_eq!(ask(&mut g, &mut t, setup), "OK");
        }
        let at = t.accesses + n;
        t.fail_at = Some(at);
        let reply = ask(&mut g, &mut t, payload);
        if t.accesses <= at {
            assert!(!reply.starts_with('E'), "{payload}: {reply}");
            return;
        }
        assert_eq!(reply, "E0e", "{payload}, access {n}");
    }
}

#[test]
fn every_fault_of_the_access_port_is_an_error_reply() {
    let (mut t, mut g) = connected();
    let all = ask(&mut g, &mut t, "g");
    for payload in [
        "g",
        &format!("G{all}"),
        "p0",
        "p14",
        "P0=00000000",
        "P14=00",
    ] {
        faults_each_access("", payload);
    }
    faults_each_access(&format!("Z1,{CODE:x},2"), "D");
    faults_each_access("", &format!("M{CODE:x},2:0000"));
    faults_each_access("", &format!("Z0,{CODE:x},2"));
}

#[test]
fn every_fault_of_a_resume_is_an_error_reply() {
    let (mut t, mut g) = connected();
    for n in 0..3 {
        t.fail_at = Some(t.accesses + n);
        assert_eq!(
            ask(&mut g, &mut t, &format!("s{CODE:x}")),
            "E0e",
            "access {n}"
        );
    }
    assert_eq!(
        request(
            &mut g,
            &mut t,
            &packet::frame(format!("s{CODE:x}").as_bytes())
        )
        .1,
        "+"
    );
}

#[test]
fn detaching_removes_the_breakpoints_and_lets_the_core_run() {
    let (mut t, mut g) = connected();
    ask(&mut g, &mut t, &format!("Z1,{CODE:x},2"));
    assert_eq!(ask(&mut g, &mut t, "D"), "OK");
    assert_eq!((t.comps[0], t.dhcsr), (0, 0b001));
    t.dfsr = DFSR_BKPT;
    assert_eq!(
        g.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Pass,
        "another probe's halt"
    );
    assert_eq!(t.dfsr, DFSR_BKPT);
    assert_eq!(request(&mut g, &mut t, b"\x03").1, "");
    assert_eq!(t.dhcsr, 0b011, "C_HALT: a debugger connecting again");
    assert_eq!(
        halt(&mut g, &mut t, DFSR_HALTED),
        "",
        "no unsolicited stop reply"
    );
    assert_eq!(ask(&mut g, &mut t, "?"), "S05", "its first request gets it");
    t.fail_at = Some(t.accesses);
    assert_eq!(ask(&mut g, &mut t, "D"), "E0e");
}

/// A stub that does not wait, attached to a core that runs.
fn attached_running() -> (Fake, Gdb<Vec<u8>>) {
    let mut t = Fake::new();
    t.put(CODE, &[0x00, 0x20, 0x01, 0x30, 0xFD, 0xE7]);
    let mut g = Gdb::new(Vec::new()).no_wait();
    assert_eq!(g.on_event(DebugEvent::Attached, &mut t), ProbeAction::Pass);
    (t, g)
}

#[test]
fn without_waiting_the_core_runs_until_a_debugger_connects() {
    let (mut t, mut g) = attached_running();
    assert_eq!(t.dhcsr, 0b001, "C_DEBUGEN only");
    assert!(t.fp_enable);
    t.dfsr = DFSR_BKPT;
    assert_eq!(
        g.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Pass,
        "no debugger yet: another probe's halt"
    );
    assert_eq!(request(&mut g, &mut t, b"\x03").1, "");
    assert_eq!(t.dhcsr, 0b011);
}

#[test]
fn a_debugger_that_connects_halts_the_core_and_gets_the_stop_reply_with_its_query() {
    let (mut t, mut g) = attached_running();
    request(&mut g, &mut t, b"\x03");
    t.dfsr = DFSR_HALTED;
    assert_eq!(
        g.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Continue
    );
    assert_eq!(g.sink()[..], [0_u8; 0], "nothing unsolicited");
    assert_eq!(ask(&mut g, &mut t, "?"), "S05");
    request(&mut g, &mut t, &packet::frame(b"c"));
    request(&mut g, &mut t, b"\x03");
    assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "$S02#b5", "Ctrl-C");
}

#[test]
fn a_core_that_halted_before_the_debugger_connected_is_halted_when_it_does() {
    let mut t = Fake::new();
    let mut g = Gdb::new(Vec::new()).no_wait();
    g.on_event(DebugEvent::Attached, &mut t);
    t.dfsr = DFSR_BKPT;
    t.s_halt = true;
    assert_eq!(g.on_event(DebugEvent::Halted, &mut t), ProbeAction::Pass);
    assert_eq!(request(&mut g, &mut t, b"\x03").1, "");
    assert_eq!(t.dhcsr, 0b001, "no halt request: it is halted");
    assert_eq!(t.dfsr, 0, "the reason is read and cleared");
    assert_eq!(ask(&mut g, &mut t, "?"), "S05");
    assert!(
        !ask(&mut g, &mut t, "g").starts_with('E'),
        "the registers are reachable"
    );
    t.fail_at = Some(t.accesses);
    let mut g = Gdb::new(Vec::new()).no_wait();
    g.on_event(DebugEvent::Attached, &mut Fake::new());
    request(&mut g, &mut t, b"\x03");
    assert!(
        matches!(g.error(), Some(GdbError::Memory(_))),
        "the status read"
    );
}

#[test]
fn kill_ends_the_run_without_a_reply() {
    let (mut t, mut g) = connected();
    assert_eq!(
        request(&mut g, &mut t, b"$k#6b"),
        (ProbeAction::Exit(0), "+".to_owned())
    );
    assert_eq!(g.on_event(DebugEvent::Wake, &mut t), ProbeAction::Pass);
}

#[test]
fn failures_outside_a_reply_are_kept() {
    let mut t = Fake::new();
    t.fail_at = Some(0);
    let mut g = Gdb::new(Vec::new());
    g.on_event(DebugEvent::Attached, &mut t);
    assert!(matches!(g.error(), Some(GdbError::Memory(_))));
    let mut t = Fake::new();
    t.fail_at = Some(1);
    let mut g = Gdb::new(Vec::new());
    g.on_event(DebugEvent::Attached, &mut t);
    assert!(matches!(g.error(), Some(GdbError::Memory(_))), "the FPB");
    let (mut t, mut g) = connected();
    request(&mut g, &mut t, &packet::frame(b"c"));
    t.fail_at = Some(t.accesses);
    request(&mut g, &mut t, b"\x03");
    assert_eq!(
        g.error().unwrap().to_string(),
        "guest memory fault at 0xe000edf0"
    );
    let (mut t, mut g) = connected();
    request(&mut g, &mut t, &packet::frame(b"c"));
    t.fail_at = Some(t.accesses);
    t.dfsr = DFSR_BKPT;
    g.on_event(DebugEvent::Halted, &mut t);
    assert!(g.sink().ends_with(b"$S05#b8"), "the stop is still reported");
    assert!(matches!(g.error(), Some(GdbError::Memory(_))));
}

#[test]
fn a_sink_that_fails_is_kept_as_the_error() {
    let mut t = Fake::new();
    let mut g = Gdb::new(Broken);
    g.on_event(DebugEvent::Attached, &mut t);
    g.on_event(DebugEvent::HostRequest(b"$?#3f"), &mut t);
    assert_eq!(
        g.error().unwrap().to_string(),
        "GDB reply not delivered: gone"
    );
    assert!(format!("{:?}", g.sink()).contains("Broken"));
}

/// A restore attaches the probe again (snapshots.md "Restoring"). The debugger that waits for the stop of its `c`, `s`
/// or Ctrl-C gets it: the halt of the attach is the stop, and it is a trap whatever the request was.
#[test]
fn a_restore_while_the_debugger_waits_for_a_stop_reports_the_halt_as_that_stop() {
    for interrupted in [false, true] {
        let (mut t, mut g) = connected();
        request(&mut g, &mut t, &packet::frame(b"c"));
        if interrupted {
            request(&mut g, &mut t, b"\x03");
        }
        t.dhcsr = 0;
        assert_eq!(g.on_event(DebugEvent::Attached, &mut t), ProbeAction::Pass);
        assert_eq!(t.dhcsr & 0b11, 0b11, "halting debug, halted");
        assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "$S05#b8");
        assert_eq!(ask(&mut g, &mut t, "?"), "S05", "the debugger asks on");
    }
    // A stub that waits for no connect: the debugger is connected once it asked to continue.
    let (mut t, mut g) = attached_running();
    request(&mut g, &mut t, b"\x03");
    halt(&mut g, &mut t, DFSR_HALTED);
    request(&mut g, &mut t, &packet::frame(b"c"));
    g.on_event(DebugEvent::Attached, &mut t);
    assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "$S05#b8");
}

#[test]
fn a_restore_while_the_debugger_issues_commands_reports_no_stop() {
    let (mut t, mut g) = connected();
    let before = g.sink().len();
    g.on_event(DebugEvent::Attached, &mut t);
    assert_eq!(halt(&mut g, &mut t, DFSR_HALTED), "");
    assert_eq!(g.sink().len(), before, "nothing unsolicited");
}

/// DOCS-42: the surface the example `gdb_surface` prints is what the stub answers to `qSupported` and to reading
/// `target.xml`, byte for byte.
#[test]
fn docs_42_gdb_dump_matches_stub() {
    let (mut t, mut g) = connected();
    let mut xml = String::new();
    loop {
        let part = ask(
            &mut g,
            &mut t,
            &format!("qXfer:features:read:target.xml:{:x},100", xml.len()),
        );
        let (kind, data) = part.split_at(1);
        xml.push_str(data);
        if kind == "l" {
            break;
        }
    }
    let supported = ask(&mut g, &mut t, "qSupported:swbreak+");
    assert_eq!(crate::surface(), format!("{supported}\n{xml}"));
    assert!(supported.starts_with(&format!("PacketSize={PACKET_SIZE:x};")));
}
