//! Minimal GDB remote serial protocol client (enough to drive QEMU's gdbstub: registers, memory, step,
//! monitor commands). The transport is a trait object so that tests can use an in-memory stub (and so that
//! there is a single, fully tested instance of the code).

use std::io::{Read, Write};

use super::oracle::OracleError;
use super::state::{from_hex, to_hex};

/// Largest memory chunk per `m`/`M` packet.
const CHUNK: usize = 1024;

/// A bidirectional byte stream (the Unix socket to QEMU, or an in-memory stub in tests).
pub(crate) trait Transport: Read + Write {}

impl<T: Read + Write> Transport for T {}

/// A GDB remote protocol connection.
pub(crate) struct Rsp {
    stream: Box<dyn Transport>,
    buf: Vec<u8>,
    pos: usize,
}

impl std::fmt::Debug for Rsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rsp")
            .field("buffered", &(self.buf.len() - self.pos))
            .finish_non_exhaustive()
    }
}

impl Rsp {
    /// Wraps a connected transport.
    pub(super) fn new(stream: impl Transport + 'static) -> Self {
        Self {
            stream: Box::new(stream),
            buf: Vec::new(),
            pos: 0,
        }
    }

    /// Sends one packet and returns the reply payload (console output packets `O...` are skipped).
    ///
    /// # Errors
    /// Transport failures, malformed replies or checksum mismatches.
    pub(super) fn command(&mut self, payload: &str) -> Result<String, OracleError> {
        let sum = payload.bytes().fold(0u8, u8::wrapping_add);
        self.stream
            .write_all(format!("${payload}#{sum:02x}").as_bytes())?;
        self.stream.flush()?;
        loop {
            let reply = self.recv()?;
            let console = reply.len() > 1
                && reply.starts_with('O')
                && reply[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if !console {
                return Ok(reply);
            }
        }
    }

    /// Sends a packet that must be answered with `OK`.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or if the reply is not `OK`.
    pub(crate) fn expect_ok(&mut self, payload: &str) -> Result<(), OracleError> {
        let reply = self.command(payload)?;
        if reply == "OK" {
            Ok(())
        } else {
            Err(OracleError::Protocol(format!(
                "{} -> {reply:?}",
                short(payload)
            )))
        }
    }

    /// Writes guest memory.
    ///
    /// # Errors
    /// Like [`Rsp::expect_ok`].
    pub(super) fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        for (i, chunk) in data.chunks(CHUNK).enumerate() {
            let a = addr.wrapping_add(offset(i));
            self.expect_ok(&format!("M{a:x},{:x}:{}", chunk.len(), to_hex(chunk)))?;
        }
        Ok(())
    }

    /// Reads guest memory.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or on an error reply or a reply of the wrong length.
    pub(super) fn read_mem(&mut self, addr: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        let mut out = Vec::with_capacity(len);
        let mut done = 0;
        while done < len {
            let n = (len - done).min(CHUNK);
            let a = addr.wrapping_add(u32::try_from(done).unwrap_or(u32::MAX));
            let reply = self.command(&format!("m{a:x},{n:x}"))?;
            let bytes = from_hex(&reply).map_err(OracleError::Protocol)?;
            if bytes.len() != n {
                return Err(OracleError::Protocol(format!("m{a:x},{n:x} -> {reply:?}")));
            }
            out.extend(bytes);
            done += n;
        }
        Ok(out)
    }

    /// Reads a 32-bit little-endian word of guest memory.
    ///
    /// # Errors
    /// Like [`Rsp::read_mem`].
    pub(crate) fn read_word(&mut self, addr: u32) -> Result<u32, OracleError> {
        let b = self.read_mem(addr, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Writes register `n` (GDB numbering) with a 32-bit value.
    ///
    /// # Errors
    /// Like [`Rsp::expect_ok`].
    pub(super) fn set_reg(&mut self, n: u32, value: u32) -> Result<(), OracleError> {
        self.set_reg_bytes(n, &value.to_le_bytes())
    }

    /// Writes register `n` (GDB numbering) with `bytes`, little-endian, as wide as the register.
    ///
    /// # Errors
    /// Like [`Rsp::expect_ok`].
    pub(super) fn set_reg_bytes(&mut self, n: u32, bytes: &[u8]) -> Result<(), OracleError> {
        self.expect_ok(&format!("P{n:x}={}", to_hex(bytes)))
    }

    /// Reads register `n` (GDB numbering), `len` bytes little-endian.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or on an error reply or a reply of the wrong length.
    pub(super) fn read_reg_bytes(&mut self, n: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        let reply = self.command(&format!("p{n:x}"))?;
        let bytes = from_hex(&reply).map_err(OracleError::Protocol)?;
        if bytes.len() == len {
            Ok(bytes)
        } else {
            Err(OracleError::Protocol(format!("p{n:x} -> {reply:?}")))
        }
    }

    /// Reads a target description document (`qXfer:features:read:<name>`), e.g. `target.xml`.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or on an error reply or an empty chunk (the server would never finish).
    pub(super) fn read_features(&mut self, name: &str) -> Result<String, OracleError> {
        let mut doc = String::new();
        loop {
            let at = doc.len();
            let reply = self.command(&format!("qXfer:features:read:{name}:{at:x},{CHUNK:x}"))?;
            match reply.split_at_checked(1) {
                Some(("l", data)) => {
                    doc.push_str(data);
                    return Ok(doc);
                }
                Some(("m", data)) if !data.is_empty() => doc.push_str(data),
                _ => {
                    return Err(OracleError::Protocol(format!(
                        "qXfer features {name} at {at} -> {}",
                        short(&reply)
                    )));
                }
            }
        }
    }

    /// Reads the 32-bit register `n` (GDB numbering).
    ///
    /// # Errors
    /// Like [`Rsp::read_reg_bytes`].
    pub(super) fn read_reg(&mut self, n: u32) -> Result<u32, OracleError> {
        let b = self.read_reg_bytes(n, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Reads the first `count` 32-bit registers of the `g` packet.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or if the reply is shorter than requested.
    pub(crate) fn read_regs(&mut self, count: usize) -> Result<Vec<u32>, OracleError> {
        let reply = self.command("g")?;
        let bytes = from_hex(&reply).map_err(OracleError::Protocol)?;
        if bytes.len() < count * 4 {
            return Err(OracleError::Protocol(format!("g -> {} bytes", bytes.len())));
        }
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .take(count)
            .map(|c| u32::from_le_bytes(*c))
            .collect())
    }

    /// Single-steps and waits for the stop reply, which it returns.
    ///
    /// # Errors
    /// Like [`Rsp::command`], or if the reply is not a stop reply.
    pub(super) fn step(&mut self) -> Result<String, OracleError> {
        let reply = self.command("s")?;
        if reply.starts_with('T') || reply.starts_with('S') {
            Ok(reply)
        } else {
            Err(OracleError::Protocol(format!("s -> {reply:?}")))
        }
    }

    /// Runs a monitor command (`qRcmd`).
    ///
    /// # Errors
    /// Like [`Rsp::expect_ok`].
    pub(super) fn monitor(&mut self, cmd: &str) -> Result<(), OracleError> {
        self.expect_ok(&format!("qRcmd,{}", to_hex(cmd.as_bytes())))
    }

    fn recv(&mut self) -> Result<String, OracleError> {
        loop {
            match self.byte()? {
                b'+' => {}
                b'$' => break,
                other => {
                    return Err(OracleError::Protocol(format!(
                        "unexpected byte {other:#04x}"
                    )));
                }
            }
        }
        let mut payload = Vec::new();
        loop {
            match self.byte()? {
                b'#' => break,
                b => payload.push(b),
            }
        }
        let sum = [self.byte()?, self.byte()?];
        let expected = payload.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        if from_hex(&String::from_utf8_lossy(&sum)) != Ok(vec![expected]) {
            return Err(OracleError::Protocol(format!(
                "checksum mismatch in {}",
                String::from_utf8_lossy(&payload)
            )));
        }
        self.stream.write_all(b"+")?;
        String::from_utf8(payload).map_err(|e| OracleError::Protocol(e.to_string()))
    }

    fn byte(&mut self) -> Result<u8, OracleError> {
        if self.pos == self.buf.len() {
            self.buf.resize(4096, 0);
            let n = self.stream.read(&mut self.buf)?;
            self.buf.truncate(n);
            self.pos = 0;
            if n == 0 {
                return Err(OracleError::Io("connection closed".into()));
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }
}

fn offset(chunk: usize) -> u32 {
    u32::try_from(chunk * CHUNK).unwrap_or(u32::MAX)
}

fn short(payload: &str) -> &str {
    payload.get(..40).unwrap_or(payload)
}

/// In-memory GDB stub for tests: answers each packet through a closure.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::rc::Rc;

    /// Stub state, shared with the test through [`Stub::state`].
    pub(crate) struct State {
        answer: Box<dyn FnMut(&str) -> String>,
        /// Bytes not yet read by the client.
        pub pending: VecDeque<u8>,
        /// Packets received.
        pub log: Vec<String>,
        /// I/O operation number (writes, flushes and reads together) that fails.
        pub fail_io_at: usize,
        io_ops: usize,
        partial: Vec<u8>,
    }

    /// Replies to packets via the answer closure.
    pub(crate) struct Stub {
        pub state: Rc<RefCell<State>>,
    }

    impl Stub {
        pub(crate) fn new(answer: impl FnMut(&str) -> String + 'static) -> Self {
            let state = State {
                answer: Box::new(answer),
                pending: VecDeque::new(),
                log: Vec::new(),
                fail_io_at: usize::MAX,
                io_ops: 0,
                partial: Vec::new(),
            };
            Self {
                state: Rc::new(RefCell::new(state)),
            }
        }
    }

    impl State {
        fn io(&mut self) -> std::io::Result<()> {
            self.io_ops += 1;
            if self.io_ops - 1 == self.fail_io_at {
                Err(std::io::Error::other("injected"))
            } else {
                Ok(())
            }
        }
    }

    pub(crate) fn frame(payload: &str) -> String {
        let sum = payload.bytes().fold(0u8, u8::wrapping_add);
        format!("${payload}#{sum:02x}")
    }

    /// Removes the first complete `$payload#xx` packet (and anything before it) from `partial`.
    fn take_packet(partial: &mut Vec<u8>) -> Option<String> {
        let start = partial.iter().position(|b| *b == b'$')?;
        let hash = partial.iter().position(|b| *b == b'#')?;
        if partial.len() < hash + 3 {
            return None;
        }
        let payload = String::from_utf8_lossy(&partial[start + 1..hash]).into_owned();
        partial.drain(..hash + 3);
        Some(payload)
    }

    impl Write for Stub {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let mut st = self.state.borrow_mut();
            st.io()?;
            st.partial.extend_from_slice(data);
            while let Some(payload) = take_packet(&mut st.partial) {
                let reply = (st.answer)(&payload);
                st.log.push(payload);
                st.pending.extend(format!("+{reply}").bytes());
            }
            if st.partial.iter().all(|b| *b == b'+') {
                st.partial.clear();
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.state.borrow_mut().io()
        }
    }

    impl Read for Stub {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            let mut st = self.state.borrow_mut();
            st.io()?;
            let n = out.len().min(st.pending.len());
            for (slot, b) in out.iter_mut().zip(st.pending.drain(..n)) {
                *slot = b;
            }
            Ok(n)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::fake::{State, Stub, frame};
    use super::*;

    fn rsp(answer: impl FnMut(&str) -> String + 'static) -> (Rsp, Rc<RefCell<State>>) {
        let stub = Stub::new(answer);
        let state = Rc::clone(&stub.state);
        (Rsp::new(stub), state)
    }

    fn target(p: &str) -> String {
        match p.as_bytes()[0] {
            b'm' => {
                let n = usize::from_str_radix(p.split(',').nth(1).unwrap(), 16).unwrap();
                frame(&"ab".repeat(n))
            }
            b'g' => frame(&format!("{}{}", "01000000".repeat(16), "00000001")),
            b's' => frame("T05thread:01;"),
            b'q' => format!("{}{}", frame("O6869"), frame("OK")),
            _ => frame("OK"),
        }
    }

    fn session(r: &mut Rsp) -> Result<Vec<u32>, OracleError> {
        r.monitor("system_reset")?;
        r.write_mem(0x1000, &vec![1; 1500])?;
        let mem = r.read_mem(0x1000, 1500)?;
        let word = r.read_word(0)?;
        r.set_reg(25, 0x0100_0000)?;
        let mut regs = r.read_regs(17)?;
        r.step()?;
        regs.extend([u32::from(mem[1499]), word]);
        Ok(regs)
    }

    #[test]
    fn memory_registers_step_and_console_output() {
        let (mut r, state) = rsp(target);
        let regs = session(&mut r).unwrap();
        assert_eq!(
            (regs[0], regs[16], regs[17], regs[18]),
            (1, 0x0100_0000, 0xab, 0xabab_abab)
        );
        let log = &state.borrow().log;
        assert_eq!(log[0], format!("qRcmd,{}", to_hex(b"system_reset")));
        assert!(log.contains(&"P19=00000001".to_string()));
        assert!(log.contains(&format!("M1400,1dc:{}", "01".repeat(0x1dc))));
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
                    assert_eq!(regs.len(), 19);
                    break;
                }
                Err(e) => assert_eq!(e, OracleError::Io("injected".into())),
            }
            k += 1;
        }
        assert!(k > 30, "{k}");
    }

    #[test]
    fn protocol_errors() {
        let (mut r, _) = rsp(|p| match p {
            "m0,4" => frame("E14"),
            "m4,4" => frame("ab"),
            "g" => frame("00"),
            _ => frame("E01"),
        });
        let protocol = |e: OracleError| e.to_string().starts_with("oracle protocol");
        assert!(protocol(r.read_mem(0, 4).unwrap_err()));
        assert!(protocol(r.read_mem(4, 4).unwrap_err()));
        assert!(protocol(r.read_regs(17).unwrap_err()));
        assert!(protocol(r.step().unwrap_err()));
        assert!(protocol(r.set_reg(0, 0).unwrap_err()));
        assert!(protocol(rsp(|_| frame("zz")).0.read_regs(1).unwrap_err()));
    }

    #[test]
    fn wide_registers_and_feature_documents() {
        let (mut r, state) = rsp(|p| match p {
            "p10" => frame("0123456789abcdef"),
            "p11" => frame("0123"),
            "p12" => frame("01020304"),
            "qXfer:features:read:t.xml:0,400" => frame("m<a>"),
            "qXfer:features:read:t.xml:3,400" => frame("l</a>"),
            "qXfer:features:read:e.xml:0,400" => frame("E00"),
            "qXfer:features:read:s.xml:0,400" => frame("m"),
            _ => frame("OK"),
        });
        assert_eq!(
            r.read_reg_bytes(0x10, 8).unwrap(),
            [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]
        );
        assert!(r.read_reg_bytes(0x11, 8).is_err());
        assert_eq!(r.read_reg(0x12).unwrap(), 0x0403_0201);
        r.set_reg_bytes(0x10, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert!(
            state
                .borrow()
                .log
                .contains(&"P10=0102030405060708".to_string())
        );
        assert_eq!(r.read_features("t.xml").unwrap(), "<a></a>");
        for name in ["e.xml", "s.xml"] {
            let err = r.read_features(name).unwrap_err();
            assert!(err.to_string().contains(name), "{err}");
        }
        assert!(rsp(|_| frame("")).0.read_features("t.xml").is_err());
        assert!(rsp(|_| frame("zz")).0.read_reg_bytes(1, 1).is_err());
    }

    #[test]
    fn framing_errors() {
        let closed = OracleError::Io("connection closed".into());
        let fail =
            |reply: &'static str| rsp(move |_| reply.to_string()).0.command("x").unwrap_err();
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
                .starts_with("oracle protocol")
        );
    }

    #[test]
    fn stub_handles_split_writes() {
        let mut s = Stub::new(|_| frame("OK"));
        s.write_all(b"$O").unwrap();
        s.write_all(b"K#").unwrap();
        s.write_all(b"9a").unwrap();
        s.write_all(b"+").unwrap();
        s.flush().unwrap();
        assert_eq!(s.state.borrow().log, vec!["OK".to_string()]);
    }
}
