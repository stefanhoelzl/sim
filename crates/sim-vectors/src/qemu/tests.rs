use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixListener;
use std::rc::Rc;

use super::*;
use crate::format::{SPSEL, from_hex, to_hex};
use crate::rsp::fake::{Stub, frame};

#[test]
fn the_default_config_is_qemu_from_path_with_bounded_waits() {
    let c = QemuConfig::default();
    assert_eq!(c.binary, PathBuf::from("qemu-system-arm"));
    assert_eq!(
        (c.connect_attempts, c.timeout),
        (500, Duration::from_secs(30))
    );
}

/// The oracle connects to its process's socket, steps, and ends the process: the scripted target's socket and `sleep`
/// here.
#[test]
fn the_oracle_connects_steps_and_ends_its_process() {
    let name = format!("sim-vectors-test-serve-{}", std::process::id());
    let listener =
        UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap()).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| serve(&listener));
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let process = PathBuf::from(format!("/proc/{}", child.id()));
        let mut qemu = Qemu::of(child, &name, &QemuConfig::default()).unwrap();
        assert_eq!(qemu.name(), "qemu");
        let outcome = qemu.step(&initial(), Insn::Narrow(0xbf00));
        assert!(matches!(outcome, Ok(Outcome::Final(_))), "{outcome:?}");
        assert!(process.exists());
        drop(qemu);
        assert!(!process.exists());
    });
}

#[test]
fn a_qemu_that_doesnt_start_exits_early_or_opens_no_socket_is_an_error() {
    let config = |binary: &str, connect_attempts| QemuConfig {
        binary: binary.into(),
        connect_attempts,
        timeout: Duration::from_secs(1),
    };
    let missing = Qemu::spawn(&config("/nonexistent/qemu", 5)).unwrap_err();
    assert!(
        missing.to_string().contains("/nonexistent/qemu"),
        "{missing}"
    );
    let early = Qemu::spawn(&config("false", 500)).unwrap_err();
    assert!(early.to_string().contains("exited early"), "{early}");
    // A process that runs on and opens no socket.
    let mut sleeper = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .unwrap();
    let silent = connect(&mut sleeper, "sim-vectors-nobody", &config("sleep", 3)).unwrap_err();
    stop(&mut sleeper);
    assert!(silent.to_string().contains("did not open"), "{silent}");
}

#[test]
fn the_kinds_of_exceptions_come_from_the_number_and_the_fault_status() {
    // (IPSR, CFSR, HFSR, SFSR): the UFSR bits [DDI0553 rB.z §D1.2.86], BFSR and MMFSR, SFSR, and HFSR.DEBUGEVT.
    let cases = [
        ((11, 0, 0, 0), Exception::Svc),
        ((12, 0, 0, 0), Exception::Bkpt),
        ((3, 1 << 16, 1 << 30, 0), Exception::UndefInstr),
        ((6, 1 << 17, 0, 0), Exception::InvState),
        ((3, 1 << 18, 0, 0), Exception::InvPc),
        ((3, 1 << 19, 0, 0), Exception::NoCp),
        ((3, 1 << 20, 0, 0), Exception::StackOverflow),
        ((3, 1 << 24, 0, 0), Exception::Unaligned),
        ((3, 1 << 25, 0, 0), Exception::DivByZero),
        ((3, 0x8200, 0, 0), Exception::BusFault),
        ((3, 0x82, 0, 0), Exception::MemManage),
        ((3, 0, 0, 0x8), Exception::SecureFault),
        ((7, 0, 0, 0), Exception::SecureFault),
        ((3, 0, 1 << 31, 0), Exception::Bkpt),
    ];
    for ((ipsr, cfsr, hfsr, sfsr), want) in cases {
        assert_eq!(
            classify(ipsr, cfsr, hfsr, sfsr),
            want,
            "ipsr {ipsr} cfsr {cfsr:#x}"
        );
    }
    assert_eq!(
        classify(3, 0, 0, 0),
        Exception::Other("ipsr=3 cfsr=0x0 hfsr=0x0 sfsr=0x0".into())
    );
}

#[test]
fn the_socket_gets_read_and_write_timeouts() {
    let (a, _b) = UnixStream::pair().unwrap();
    let t = Duration::from_millis(1234);
    set_timeouts(&a, t).unwrap();
    assert_eq!(
        (a.read_timeout().unwrap(), a.write_timeout().unwrap()),
        (Some(t), Some(t))
    );
    assert!(
        set_timeouts(&a, Duration::ZERO).is_err(),
        "a zero timeout is no timeout"
    );
}

#[test]
fn a_socket_name_too_long_or_a_connection_without_its_timeout_is_an_error() {
    let config = |timeout| QemuConfig {
        binary: "sleep".into(),
        connect_attempts: 3,
        timeout,
    };
    let mut sleeper = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .unwrap();
    let long = "x".repeat(200);
    assert!(connect(&mut sleeper, &long, &config(Duration::from_secs(1))).is_err());
    let name = format!("sim-vectors-test-{}", std::process::id());
    let _listener =
        UnixListener::bind_addr(&SocketAddr::from_abstract_name(name.as_bytes()).unwrap()).unwrap();
    let zero = connect(&mut sleeper, &name, &config(Duration::ZERO)).unwrap_err();
    stop(&mut sleeper);
    assert!(matches!(zero, OracleError::Io(_)), "{zero}");
}

/// How the scripted target of [`target`] behaves.
#[derive(Clone, Copy)]
struct Script {
    /// The xPSR after the step of the instruction under test.
    after: u32,
    /// Where a step of the prelude goes: `None`, on by the instruction's length (2 for the SEV at `PRELUDE`, else 4).
    prelude_to: Option<u32>,
    /// The number of the packet the target doesn't answer (the connection closes), 0 for none.
    cut: usize,
    /// Register reads after `system_reset` that still show the old state.
    reset_lag: usize,
    /// The first steps of the prelude answered before they ran.
    skips: usize,
    /// CONTROL after the step.
    control: u32,
    /// A special register the target description leaves out.
    without: &'static str,
    /// Where the Secure part's BXNS goes: `None`, to the Non-secure part.
    secure_to: Option<u32>,
}

const SCRIPT: Script = Script {
    after: XPSR_T,
    prelude_to: None,
    cut: 0,
    reset_lag: 0,
    skips: 0,
    control: 0,
    without: "",
    secure_to: None,
};

/// The target description: the core registers and the special ones at 26 to 31.
fn description(without: &str) -> String {
    let core = (0..16)
        .map(|n| format!(r#"<reg name="r{n}" bitsize="32"/>"#))
        .collect::<Vec<String>>()
        .concat();
    let special = SPECIAL
        .iter()
        .zip(26..)
        .filter(|(name, _)| **name != without)
        .map(|(name, n)| format!(r#"<reg name="{name}" bitsize="32" regnum="{n}"/>"#))
        .collect::<Vec<String>>()
        .concat();
    format!(
        r#"l<target><feature name="core">{core}<reg name="xpsr" bitsize="32" regnum="25"/></feature><xi:include href="m.xml"/>{special}</target>"#
    )
}

/// A little-endian word in hex.
fn le_word(hex: &str) -> u32 {
    let b = from_hex(hex).unwrap();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// The `g` reply: R0 to R12 7, R13 `sp`, LR 7, the pc, and the xPSR.
fn regs_reply(sp: u32, pc: u32, xpsr: u32) -> String {
    let mut regs = vec![7u32; 15];
    regs[13] = sp;
    regs.extend([pc, xpsr]);
    to_hex(
        &regs
            .iter()
            .flat_map(|r| r.to_le_bytes())
            .collect::<Vec<_>>(),
    )
}

/// Where a step of the prelude's Secure part at `pc` goes: MOVW and MOVT on by 4, the BXNS to the Non-secure part, or
/// where `script` sends it.
fn secure_step(pc: u32, script: &Script) -> u32 {
    match pc - layout::PRELUDE_SECURE {
        8 => script.secure_to.unwrap_or(layout::PRELUDE),
        _ => pc + 4,
    }
}

/// A scripted QEMU: it keeps the pc and the xPSR; a step of the prelude goes on by 4 (or as the script says), one of
/// the instruction under test by 2 to the script's xPSR; CFSR reads UNDEFINSTR, other memory 0x11, the special
/// register n reads n, CONTROL the script's. After `system_reset` the reset state shows at the `reset_lag + 1`-th
/// register read.
#[expect(
    clippy::cognitive_complexity,
    reason = "the scripted target answers each kind of packet: one match"
)]
fn target(script: Script) -> impl FnMut(&str) -> String {
    let (mut pc, mut xpsr, mut packets, mut skips) = (0, XPSR_T, 0, script.skips);
    let mut stale: Option<usize> = None;
    move |p: &str| {
        packets += 1;
        let reply = match p.as_bytes()[0] {
            b'P' if p.starts_with("Pf=") => {
                pc = le_word(&p[3..]);
                "OK".to_owned()
            }
            b'P' if p.starts_with("P19=") => {
                xpsr = le_word(&p[4..]);
                "OK".to_owned()
            }
            b's' => {
                let secure = (layout::PRELUDE_SECURE..layout::PRELUDE_SECURE + 10).contains(&pc);
                let prelude = (layout::PRELUDE..layout::PRELUDE + 38).contains(&pc);
                if (secure || prelude) && skips > 0 {
                    skips -= 1;
                } else if secure {
                    pc = secure_step(pc, &script);
                } else if prelude {
                    let length = 2 + 2 * u32::from(pc != layout::PRELUDE);
                    pc = script.prelude_to.unwrap_or(pc + length);
                } else {
                    pc += 2;
                    xpsr = script.after;
                }
                "T05".to_owned()
            }
            b'q' if p.starts_with("qXfer:features:read:target.xml") => description(script.without),
            b'q' if p.starts_with("qXfer:features:read:m.xml") => "l".to_owned(),
            b'q' => {
                stale = Some(script.reset_lag);
                "OK".to_owned()
            }
            b'g' => match stale {
                Some(0) => {
                    stale = None;
                    (pc, xpsr) = ((layout::HANDLERS + 4) | 1, XPSR_T);
                    regs_reply(layout::STACK_TOP, pc, xpsr)
                }
                Some(n) => {
                    stale = Some(n - 1);
                    regs_reply(0x1030_0800, pc, xpsr)
                }
                None => regs_reply(0x1030_0800, pc, xpsr),
            },
            b'p' if p == "p1f" => to_hex(&script.control.to_le_bytes()),
            b'p' => to_hex(&u32::from_str_radix(&p[1..], 16).unwrap().to_le_bytes()),
            b'm' if p.starts_with("me000ed28") => "00000100".to_owned(),
            b'm' => "11".repeat(usize::from_str_radix(p.split(',').nth(1).unwrap(), 16).unwrap()),
            b'?' => "S05".to_owned(),
            _ => "OK".to_owned(),
        };
        if packets == script.cut {
            String::new()
        } else {
            frame(&reply)
        }
    }
}

/// Answers one connection to `listener`, within 5 s, as the scripted target does, until it ends.
fn serve(listener: &UnixListener) {
    listener.set_nonblocking(true).unwrap();
    let accepted = (0..500).find_map(|_| {
        let socket = listener.accept().ok();
        if socket.is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        socket
    });
    let (mut socket, _) = accepted.expect("a connection within 5 s");
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut stub = Stub::new(target(SCRIPT));
    let mut buffer = [0; 4096];
    loop {
        let n = socket.read(&mut buffer).unwrap();
        if n == 0 {
            return;
        }
        stub.write_all(&buffer[..n]).unwrap();
        let reply: Vec<u8> = stub.state.borrow_mut().pending.drain(..).collect();
        socket.write_all(&reply).unwrap();
    }
}

fn initial() -> State {
    let mut regs = [0; 16];
    regs[13] = 0x1030_0800;
    regs[15] = layout::CODE;
    State {
        regs,
        xpsr: XPSR_T,
        msp: 0x1030_0800,
        psp: 0x1030_0400,
        primask: 1,
        faultmask: 0,
        basepri: 0x20,
        control: 0,
        mem: vec![Block {
            addr: layout::DATA,
            data: vec![0, 0x11],
        }],
        exclusive: None,
    }
}

/// Two steps of NOP on the scripted target.
fn two_steps(script: Script) -> Result<Vec<Outcome>, OracleError> {
    let mut s = Session::new(Stub::new(target(script)))?;
    let first = s.step(&initial(), Insn::Narrow(0xbf00))?;
    let second = s.step(&initial(), Insn::Narrow(0xbf00))?;
    Ok(vec![first, second])
}

#[test]
fn a_completed_step_gives_the_registers_the_special_registers_and_the_writes() {
    let mut regs = [7; 16];
    regs[13] = 0x1030_0800;
    regs[15] = layout::CODE + 2;
    let done = Outcome::Final(Box::new(Final {
        regs,
        xpsr: XPSR_T,
        msp: 26,
        psp: 27,
        primask: 28,
        faultmask: 29,
        basepri: 30,
        control: 0,
        writes: vec![Block {
            addr: layout::DATA,
            data: vec![0x11],
        }],
    }));
    assert_eq!(two_steps(SCRIPT), Ok(vec![done.clone(), done]));
}

#[test]
fn a_step_that_entered_an_exception_is_classified_and_resets() {
    let undef = Outcome::Exception(Exception::UndefInstr);
    let script = Script {
        after: XPSR_T | 3,
        ..SCRIPT
    };
    assert_eq!(two_steps(script), Ok(vec![undef.clone(), undef]));
}

#[test]
fn a_step_that_dropped_the_privilege_resets_before_the_next() {
    let script = Script {
        control: 1,
        ..SCRIPT
    };
    let stub = Stub::new(target(script));
    let log = Rc::clone(&stub.state);
    let mut s = Session::new(stub).unwrap();
    let mut unprivileged = initial();
    unprivileged.control = 1;
    s.step(&unprivileged, Insn::Narrow(0xbf00)).unwrap();
    let resets = |log: &Rc<RefCell<crate::rsp::fake::State>>| {
        log.borrow()
            .log
            .iter()
            .filter(|p| p.starts_with("qRcmd"))
            .count()
    };
    assert_eq!(resets(&log), 1);
    s.step(&initial(), Insn::Narrow(0xbf00)).unwrap();
    assert_eq!(resets(&log), 2);
}

#[test]
fn the_prelude_runs_with_its_registers_and_ends_where_its_code_ends() {
    let stub = Stub::new(target(SCRIPT));
    let log = Rc::clone(&stub.state);
    Session::new(stub)
        .unwrap()
        .step(&initial(), Insn::Narrow(0xbf00))
        .unwrap();
    let log = &log.borrow().log;
    let prelude = crate::oracle::Prelude::of(&initial());
    assert!(log.contains(&format!(
        "M{:x},26:{}",
        layout::PRELUDE,
        to_hex(&prelude.code)
    )));
    assert!(log.contains(&format!("P3={}", to_hex(&1u32.to_le_bytes()))));
    // R7, the limits' value: no MSPLIM or PSPLIM of an earlier case holds.
    assert!(log.contains(&format!("P7={}", to_hex(&0u32.to_le_bytes()))));
    // The Secure part's three instructions after the reset, the Non-secure part's ten, and the case's.
    assert_eq!(log.iter().filter(|p| *p == "s").count(), 14, "{log:?}");
}

#[test]
fn a_prelude_step_answered_before_it_ran_is_stepped_again() {
    let script = Script {
        skips: STEP_POLLS - 1,
        ..SCRIPT
    };
    assert!(two_steps(script).is_ok());
    let never = Script {
        skips: STEP_POLLS,
        ..SCRIPT
    };
    let err = two_steps(never).unwrap_err().to_string();
    assert!(err.contains("prelude stopped at 0x10000800"), "{err}");
}

#[test]
fn a_prelude_that_goes_elsewhere_is_an_error() {
    let script = Script {
        prelude_to: Some(0x1234),
        ..SCRIPT
    };
    assert_eq!(
        two_steps(script).unwrap_err(),
        OracleError::Protocol("prelude stopped at 0x00001234 (stop reply \"T05\")".into())
    );
}

/// A Secure part whose BXNS lands just past its own code, not at the Non-secure part, is an error too.
#[test]
fn a_secure_part_that_steps_past_its_end_is_an_error() {
    let len = u32::try_from(prelude_secure().len()).unwrap();
    let past = layout::PRELUDE_SECURE + len;
    let script = Script {
        secure_to: Some(past),
        ..SCRIPT
    };
    assert_eq!(
        two_steps(script).unwrap_err(),
        OracleError::Protocol(format!(
            "prelude stopped at {past:#010x} (stop reply \"T05\")"
        ))
    );
}

/// Every entry of a vector table but the stack's top is its handler's address with the Thumb bit: entry i at
/// `handlers + 4 * i`.
#[test]
fn every_vector_table_entry_is_its_handler() {
    for handlers in [layout::HANDLERS, layout::HANDLERS_NS] {
        let table = vector_table(handlers);
        let words: Vec<u32> = table
            .chunks(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        assert_eq!(words.len(), 64);
        assert_eq!(words[0], layout::STACK_TOP);
        for (i, &word) in (0u32..).zip(&words).skip(1) {
            assert_eq!(word, (handlers + 4 * i) | 1, "{handlers:#x} {i}");
        }
    }
}

#[test]
fn the_reset_waits_for_a_late_reset_and_gives_up_after_its_bound() {
    let late = Script {
        after: XPSR_T | 3,
        reset_lag: RESET_POLLS - 1,
        ..SCRIPT
    };
    assert!(two_steps(late).is_ok());
    let lost = Script {
        reset_lag: RESET_POLLS,
        ..SCRIPT
    };
    assert_eq!(
        two_steps(lost).unwrap_err(),
        OracleError::Protocol("system_reset not observable after 1000 register reads".into())
    );
}

#[test]
fn a_target_without_a_special_register_is_an_error() {
    for missing in SPECIAL {
        let script = Script {
            without: missing,
            ..SCRIPT
        };
        assert_eq!(
            two_steps(script).unwrap_err(),
            OracleError::Protocol(format!("target has no register {missing}"))
        );
    }
}

fn every_lost_reply_surfaces(script: Script) {
    let closed = OracleError::Io("connection closed".into());
    let mut cut = 1;
    while two_steps(Script { cut, ..script }).err().as_ref() == Some(&closed) {
        cut += 1;
    }
    assert!(cut > 20, "{cut}");
}

mod every_lost_reply_surfaces {
    use super::{SCRIPT, Script, XPSR_T, every_lost_reply_surfaces as check};

    sim_test_support::test_each!(check; [
        of_completed_steps = SCRIPT,
        of_an_exception = Script { after: XPSR_T | 3, ..SCRIPT },
        of_a_dropped_privilege = Script { control: 1, ..SCRIPT },
        of_a_prelude_elsewhere = Script { prelude_to: Some(0), ..SCRIPT },
    ]);
}

#[test]
fn the_process_stack_is_read_back_as_r13() {
    let mut s = Session::new(Stub::new(target(SCRIPT))).unwrap();
    let mut process = initial();
    process.control = SPSEL;
    process.regs[13] = process.psp;
    assert!(matches!(
        s.step(&process, Insn::Narrow(0xbf00)),
        Ok(Outcome::Final(_))
    ));
}

#[test]
fn a_stopped_process_has_ended() {
    let mut sleeper = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    stop(&mut sleeper);
    let ended = sleeper.try_wait().unwrap();
    // Ends a process `stop` didn't, before the verdict.
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert!(ended.is_some());
}

#[test]
fn a_step_that_kept_the_privilege_needs_no_reset() {
    let stub = Stub::new(target(SCRIPT));
    let log = Rc::clone(&stub.state);
    let mut s = Session::new(stub).unwrap();
    for _ in 0..2 {
        s.step(&initial(), Insn::Narrow(0xbf00)).unwrap();
    }
    let log = &log.borrow().log;
    // The new connection's.
    let resets = log.iter().filter(|p| p.starts_with("qRcmd")).count();
    assert_eq!(resets, 1);
}

/// The packets the stub of `session` received, by `step`'s calls: the session's start, then each step's.
fn steps_logged(script: Script, states: &[State]) -> Vec<Vec<String>> {
    let stub = Stub::new(target(script));
    let log = Rc::clone(&stub.state);
    let mut s = Session::new(stub).unwrap();
    let mut parts = vec![log.borrow().log.clone()];
    for state in states {
        s.step(state, Insn::Narrow(0xbf00)).unwrap();
        let all = log.borrow().log.clone();
        let before: usize = parts.iter().map(Vec::len).sum();
        parts.push(all[before..].to_vec());
    }
    parts
}

/// The `M` packet that writes the word `value` at `addr`.
fn word_written(addr: u32, value: u32) -> String {
    format!("M{addr:x},4:{}", to_hex(&value.to_le_bytes()))
}

/// The setup: `SAU_CTRL.ALLNS`, `VTOR_NS` at the Non-secure vector table, the LUTs of the SRAM's banks all
/// Non-secure, SSRAM1's blocks of the data and stack windows with a bus error past them, and SSRAM0's blocks of the
/// oracles' Non-secure area.
#[test]
fn the_setup_makes_the_windows_and_the_oracles_non_secure_area_non_secure() {
    assert_eq!(SETUP[0], (0xE000_EDD0, 0b10));
    assert_eq!(SETUP[1], (0xE002_ED08, layout::VECTOR_TABLE_NS));
    for bank in 0..4 {
        assert!(SETUP.contains(&(0x5008_301C + 0x1000 * bank, u32::MAX)));
    }
    // 1 KiB blocks from SSRAM1's start: the data and stack windows' sixteen, then CTRL.SEC_RESP.
    let lut = |start: u32, end: u32| (start / 0x400..end / 0x400).fold(0, |lut, b| lut | 1 << b);
    let ssram1 = layout::DATA;
    let windows = lut(layout::DATA - ssram1, layout::STACK_TOP - ssram1);
    assert_eq!(layout::SSRAM1_LUT, windows);
    assert!(SETUP.contains(&(0x5800_801C, layout::SSRAM1_LUT)));
    assert!(SETUP.contains(&(0x5800_8000, 1 << 4)));
    // The Non-secure area's four.
    let area = lut(
        layout::NON_SECURE,
        layout::NON_SECURE + layout::NON_SECURE_SIZE,
    );
    assert_eq!(layout::SSRAM0_LUT, area);
    assert!(SETUP.contains(&(0x5800_701C, layout::SSRAM0_LUT)));
}

/// Every reset, the session's own and the one after a fault, writes the setup before the next step.
#[test]
fn each_reset_writes_the_setup_before_the_next_step() {
    let faults = Script {
        after: XPSR_T | 3,
        ..SCRIPT
    };
    let log: Vec<String> = steps_logged(faults, &[initial()]).concat();
    let resets: Vec<usize> = (0..log.len())
        .filter(|&i| log[i].starts_with("qRcmd"))
        .collect();
    assert_eq!(resets.len(), 2, "{log:?}");
    for at in resets {
        let after = &log[at..];
        let next_step = after.iter().position(|p| p == "s").unwrap_or(after.len());
        for (addr, value) in SETUP {
            let written = word_written(addr, value);
            assert!(after[..next_step].contains(&written), "{written}");
        }
    }
}

/// The session writes both vector tables, both handlers, and the Secure part once, at its start.
#[test]
fn the_session_writes_both_vector_tables_and_the_secure_part() {
    let start = &steps_logged(SCRIPT, &[])[0];
    let secure = format!(
        "M{:x},a:{}",
        layout::PRELUDE_SECURE,
        to_hex(&prelude_secure())
    );
    assert!(start.contains(&secure), "{start:?}");
    for (table, handlers) in [
        (layout::VECTOR_TABLE, layout::HANDLERS),
        (layout::VECTOR_TABLE_NS, layout::HANDLERS_NS),
    ] {
        let reset = (handlers + 4) | 1;
        let entry = to_hex(&[layout::STACK_TOP, reset].map(u32::to_le_bytes).concat());
        let prefix = format!("M{table:x},100:{entry}");
        assert!(start.iter().any(|p| p.starts_with(&prefix)), "{prefix}");
        let loops = format!("M{handlers:x},100:{}", "fee7".repeat(128));
        assert!(start.contains(&loops), "{handlers:#x}");
    }
}

/// After a reset the prelude runs its Secure part, then its Non-secure part; after a case that completed privileged,
/// the core is still Non-secure, and only the Non-secure part runs; after one that dropped the privilege, both again.
#[test]
fn the_secure_part_runs_after_a_reset_and_the_non_secure_part_before_every_case() {
    let mut unprivileged = initial();
    unprivileged.control = 1;
    let script = Script {
        control: 1,
        ..SCRIPT
    };
    let privileged = steps_logged(SCRIPT, &[initial(), initial()]);
    let dropped = steps_logged(script, &[unprivileged.clone(), unprivileged]);
    let steps = |log: &[String]| log.iter().filter(|p| *p == "s").count();
    let secure_pc = format!("Pf={}", to_hex(&layout::PRELUDE_SECURE.to_le_bytes()));
    let enters = |log: &[String]| log.contains(&secure_pc);
    // The Secure part's three, the Non-secure part's ten, and the case's.
    assert_eq!((steps(&privileged[1]), enters(&privileged[1])), (14, true));
    assert_eq!((steps(&privileged[2]), enters(&privileged[2])), (11, false));
    assert_eq!((steps(&dropped[2]), enters(&dropped[2])), (14, true));
    let non_secure = format!("Pf={}", to_hex(&layout::PRELUDE.to_le_bytes()));
    assert!(privileged[2].contains(&non_secure));
}

/// A case's blocks in each window are written before the step and read back after it.
#[test]
fn a_case_in_each_window_writes_and_reads_its_blocks() {
    let mut state = initial();
    state.regs[15] = layout::CODE + 0x1_0000;
    state.mem = [
        layout::CODE + 0x1_0100,
        layout::DATA + layout::DATA_SIZE - 4,
        layout::STACK + 0x20,
    ]
    .map(|addr| Block {
        addr,
        data: vec![0; 4],
    })
    .to_vec();
    let mut s = Session::new(Stub::new(target(SCRIPT))).unwrap();
    let Ok(Outcome::Final(done)) = s.step(&state, Insn::Narrow(0xbf00)) else {
        panic!("a completion")
    };
    // The scripted target reads 0x11 everywhere: each block is a write.
    let written: Vec<u32> = done.writes.iter().map(|b| b.addr).collect();
    let addrs: Vec<u32> = state.mem.iter().map(|b| b.addr).collect();
    assert_eq!(written, addrs);
}

/// The bytes the packets of `log` from `from` on write, by address, the last write of each.
fn written_bytes(log: &[String], from: usize) -> BTreeMap<u32, u8> {
    let mut out = BTreeMap::new();
    for p in &log[from..] {
        let Some((head, data)) = p.strip_prefix('M').and_then(|m| m.split_once(':')) else {
            continue;
        };
        let addr = u32::from_str_radix(head.split(',').next().unwrap(), 16).unwrap();
        out.extend((addr..).zip(from_hex(data).unwrap()));
    }
    out
}

/// A case after a fault, whose entry wrote a frame below R13, and with its pc in another part of the code window: the
/// session writes its three regions in full, each byte its block's or zero, its instruction, and the Non-secure area,
/// so nothing of the last case or its exception entry is left in them.
#[test]
fn a_case_after_a_fault_and_after_the_pc_moved_gets_its_regions_in_full() {
    let faults = Script {
        after: XPSR_T | 3,
        ..SCRIPT
    };
    let stub = Stub::new(target(faults));
    let log = Rc::clone(&stub.state);
    let mut s = Session::new(stub).unwrap();
    let mut first = initial();
    first.regs[15] = layout::CODE + 0x2000;
    first.mem = vec![Block {
        addr: layout::STACK + 0x20,
        data: vec![0xAA; 4],
    }];
    assert_eq!(
        s.step(&first, Insn::Narrow(0xbf00)),
        Ok(Outcome::Exception(Exception::UndefInstr))
    );
    let from = log.borrow().log.len();
    let mut second = initial();
    second.regs[15] = layout::CODE + 0x1_0000;
    second.mem = vec![Block {
        addr: layout::DATA + 8,
        data: vec![0x55; 2],
    }];
    s.step(&second, Insn::Narrow(0xbf00)).unwrap();
    let bytes = written_bytes(&log.borrow().log, from);
    let pc = second.regs[15];
    for (start, end) in regions(pc) {
        let want = (start..end).map(|a| (a, second_byte(pc, a)));
        let got = (start..end).map(|a| (a, bytes.get(&a).copied().unwrap_or(0xFF)));
        assert!(want.eq(got), "{start:#x}");
    }
    let prelude = crate::oracle::Prelude::of(&second);
    let area = non_secure_area();
    let want = (layout::NON_SECURE..).zip(area).map(|(a, byte)| {
        let at = a.wrapping_sub(layout::PRELUDE) as usize;
        (a, prelude.code.get(at).copied().unwrap_or(byte))
    });
    let got = (layout::NON_SECURE..)
        .take(layout::NON_SECURE_SIZE as usize)
        .map(|a| (a, bytes[&a]));
    assert!(want.eq(got));
}

/// The byte of the second case of [`a_case_after_a_fault_and_after_the_pc_moved_gets_its_regions_in_full`] at
/// `addr`: its NOP at `pc`, its block's, else zero.
fn second_byte(pc: u32, addr: u32) -> u8 {
    match addr {
        a if a == pc + 1 => 0xBF,
        a if (layout::DATA + 8..layout::DATA + 10).contains(&a) => 0x55,
        _ => 0,
    }
}

/// A block outside the regions is written as it is; the regions' bytes are their blocks' or zero.
#[test]
fn a_block_outside_the_regions_is_written_too() {
    let stub = Stub::new(target(SCRIPT));
    let log = Rc::clone(&stub.state);
    let mut s = Session::new(stub).unwrap();
    let mut state = initial();
    let far = layout::CODE + 0x1_8000;
    state.mem.push(Block {
        addr: far,
        data: vec![0x12, 0x34],
    });
    s.step(&state, Insn::Narrow(0xbf00)).unwrap();
    let bytes = written_bytes(&log.borrow().log, 0);
    assert_eq!(
        (bytes.get(&far), bytes.get(&(far + 1))),
        (Some(&0x12), Some(&0x34))
    );
    let blocks = [Block {
        addr: 0x10,
        data: vec![1, 2, 3],
    }];
    assert_eq!(filled((0x11, 0x14), &blocks), [2, 3, 0]);
    let area = non_secure_area();
    assert_eq!(area.len(), layout::NON_SECURE_SIZE as usize);
    assert_eq!(&area[0x400..0x402], &[0xFE, 0xE7]);
}

/// The target of `script` with CFSR's Secure view reading `secure` and its Non-secure view `non_secure`.
fn with_cfsr(script: Script, secure: u32, non_secure: u32) -> impl FnMut(&str) -> String {
    let mut inner = target(script);
    move |p: &str| {
        let word = |v: u32| frame(&to_hex(&v.to_le_bytes()));
        if p.starts_with("me000ed28,") {
            word(secure)
        } else if p.starts_with("me002ed28,") {
            word(non_secure)
        } else {
            inner(p)
        }
    }
}

/// A fault's kind comes from both views of CFSR: BFSR from the Secure view, the Non-secure UFSR from the other.
#[test]
fn a_fault_is_classified_from_both_views_of_cfsr() {
    let faults = Script {
        after: XPSR_T | 3,
        ..SCRIPT
    };
    for (secure, non_secure, kind) in [
        (0x8200, 0, Exception::BusFault),
        (0, 1 << 16, Exception::UndefInstr),
        (1 << 19, 0, Exception::NoCp),
    ] {
        let mut s = Session::new(Stub::new(with_cfsr(faults, secure, non_secure))).unwrap();
        assert_eq!(
            s.step(&initial(), Insn::Narrow(0xbf00)),
            Ok(Outcome::Exception(kind))
        );
    }
}
