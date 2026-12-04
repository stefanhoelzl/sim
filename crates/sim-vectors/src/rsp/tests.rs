use std::cell::RefCell;
use std::rc::Rc;

use super::fake::{State, Stub, frame};
use super::*;

fn rsp(answer: impl FnMut(&str) -> String + 'static) -> (Rsp, Rc<RefCell<State>>) {
    let stub = Stub::new(answer);
    let state = Rc::clone(&stub.state);
    (Rsp::new(stub), state)
}

/// Memory reads as `ab`, registers as 1 and xPSR as T, a step stops with a thread, and a monitor command prints to
/// the console first.
fn target(p: &str) -> String {
    match p.as_bytes()[0] {
        b'm' => {
            let n = usize::from_str_radix(p.split(',').nth(1).unwrap(), 16).unwrap();
            frame(&"ab".repeat(n))
        }
        b'g' => frame(&format!("{}{}", "01000000".repeat(16), "00000001")),
        b's' => frame("T05thread:01;"),
        b'q' => format!("{}{}", frame("O6869"), frame("OK")),
        b'p' => frame("78563412"),
        _ => frame("OK"),
    }
}

/// A session of every kind of packet; the values it read.
fn session(r: &mut Rsp) -> Result<Vec<u32>, OracleError> {
    r.monitor("system_reset")?;
    r.write_mem(0x1000, &[1; 1500])?;
    let mem = r.read_mem(0x1000, 1500)?;
    let word = r.read_word(0)?;
    r.set_reg(25, 0x0100_0000)?;
    let mut regs = r.read_regs(17)?;
    let reg = r.read_reg(26)?;
    r.step()?;
    regs.extend([u32::from(mem[1499]), word, reg]);
    Ok(regs)
}

#[test]
fn memory_registers_a_step_and_console_output() {
    let (mut r, state) = rsp(target);
    let regs = session(&mut r).unwrap();
    assert_eq!(
        (regs[0], regs[16], regs[17], regs[18], regs[19]),
        (1, 0x0100_0000, 0xab, 0xabab_abab, 0x1234_5678)
    );
    let log = &state.borrow().log;
    assert_eq!(log[0], format!("qRcmd,{}", to_hex(b"system_reset")));
    assert!(log.contains(&"P19=00000001".to_owned()));
    assert!(log.contains(&format!("M1400,1dc:{}", "01".repeat(0x1dc))));
    assert!(log.contains(&"m1400,1dc".to_owned()));
    assert!(log.contains(&"p1a".to_owned()));
    assert_eq!(format!("{r:?}"), "Rsp { buffered: 0, .. }");
}

#[test]
fn every_io_failure_surfaces() {
    let mut k = 0;
    loop {
        let (mut r, state) = rsp(target);
        state.borrow_mut().fail_io_at = k;
        match session(&mut r) {
            Ok(regs) => {
                assert_eq!(regs.len(), 20);
                break;
            }
            Err(e) => assert_eq!(e, OracleError::Io("injected".into())),
        }
        k += 1;
    }
    assert!(k > 30, "{k}");
}

#[test]
fn error_replies_and_wrong_lengths_are_protocol_errors() {
    let (mut r, _) = rsp(|p| match p {
        "m0,4" => frame("E14"),
        "m4,4" => frame("ab"),
        "g" => frame("00"),
        "p1" => frame("0102"),
        _ => frame("E01"),
    });
    let protocol = |e: OracleError| e.to_string().starts_with("oracle protocol");
    assert!(protocol(r.read_mem(0, 4).unwrap_err()));
    assert!(protocol(r.read_mem(4, 4).unwrap_err()));
    assert!(protocol(r.read_regs(17).unwrap_err()));
    assert!(protocol(r.read_reg(1).unwrap_err()));
    assert!(protocol(r.read_reg(2).unwrap_err()));
    assert!(protocol(r.step().unwrap_err()));
    assert!(protocol(r.set_reg(0, 0).unwrap_err()));
    assert!(protocol(r.monitor("x").unwrap_err()));
    assert!(protocol(rsp(|_| frame("zz")).0.read_regs(1).unwrap_err()));
}

#[test]
fn a_feature_document_comes_in_chunks() {
    let (mut r, _) = rsp(|p| match p {
        "qXfer:features:read:t.xml:0,400" => frame("m<a>"),
        "qXfer:features:read:t.xml:3,400" => frame("l</a>"),
        "qXfer:features:read:e.xml:0,400" => frame("E00"),
        "qXfer:features:read:s.xml:0,400" => frame("m"),
        _ => frame("OK"),
    });
    assert_eq!(r.read_features("t.xml").unwrap(), "<a></a>");
    for name in ["e.xml", "s.xml"] {
        let err = r.read_features(name).unwrap_err();
        assert!(err.to_string().contains(name), "{err}");
    }
    assert!(rsp(|_| frame("")).0.read_features("t.xml").is_err());
}

#[test]
fn framing_errors() {
    let closed = OracleError::Io("connection closed".into());
    let fail = |reply: &'static str| rsp(move |_| reply.to_owned()).0.command("x").unwrap_err();
    assert!(fail("$OK#00").to_string().contains("checksum"));
    assert!(fail("!").to_string().contains("unexpected"));
    assert_eq!(fail(""), closed);
    assert_eq!(fail("$OK"), closed);
    assert_eq!(fail("$OK#"), closed);
    assert_eq!(fail("$OK#9"), closed);
    let (mut not_utf8, state) = rsp(|_| frame("OK"));
    state.borrow_mut().pending.extend(b"$\xff#ff");
    assert!(
        not_utf8
            .command("x")
            .unwrap_err()
            .to_string()
            .contains("utf-8")
    );
}

#[test]
fn the_stub_answers_a_packet_written_in_parts_once_it_is_whole() {
    use std::io::Write as _;
    let mut stub = Stub::new(|_| frame("OK"));
    let state = Rc::clone(&stub.state);
    stub.write_all(b"$g").unwrap();
    stub.write_all(b"#").unwrap();
    assert_eq!(state.borrow().log.len(), 0, "no checksum yet");
    stub.write_all(b"67").unwrap();
    assert_eq!(state.borrow().log, ["g"]);
}

#[test]
fn a_g_reply_of_fewer_registers_than_asked_for_is_a_protocol_error() {
    let read = |bytes: usize| rsp(move |_| frame(&"00".repeat(bytes))).0.read_regs(17);
    assert!(matches!(read(64), Err(OracleError::Protocol(_))));
    assert_eq!(read(68), Ok(vec![0; 17]));
}

/// A packet longer than one read takes several; one read takes several packets, and what it took past a reply is the
/// next command's.
#[test]
fn a_read_takes_several_packets_and_a_packet_several_reads() {
    let long = "ab".repeat(5000);
    let reply = long.clone();
    let (mut r, _) = rsp(move |p| match p {
        "long" => frame(&reply),
        "two" => format!("{}{}", frame("one"), frame("two")),
        _ => frame("three"),
    });
    assert_eq!(r.command("long").unwrap(), long);
    assert_eq!(r.command("two").unwrap(), "one");
    assert_eq!(r.command("next").unwrap(), "two");
    assert_eq!(r.command("next").unwrap(), "three");
}
