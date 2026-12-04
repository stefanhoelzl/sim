//! A small GDB remote serial protocol client: what driving QEMU's gdbstub needs (registers, memory, a step, monitor
//! commands, target descriptions). The transport is a trait object, so the tests run it on an in-memory stub.

use std::io::{Read, Write};

use crate::format::{from_hex, to_hex};
use crate::oracle::OracleError;

/// A byte stream both ways: the socket to QEMU, or a stub in the tests.
pub(crate) trait Transport: Read + Write {}

impl<T: Read + Write> Transport for T {}

/// A connection.
pub(crate) struct Rsp {
    stream: Box<dyn Transport>,
    /// The bytes read and not yet taken: `buf[pos..len]`.
    buf: Box<[u8]>,
    len: usize,
    pos: usize,
}

impl std::fmt::Debug for Rsp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rsp")
            .field("buffered", &(self.len - self.pos))
            .finish_non_exhaustive()
    }
}

impl Rsp {
    /// The connection over `stream`.
    pub(crate) fn new(stream: impl Transport + 'static) -> Self {
        Self {
            stream: Box::new(stream),
            buf: vec![0; READ].into_boxed_slice(),
            len: 0,
            pos: 0,
        }
    }

    /// Sends the packet `payload` and gives the reply's payload; console output packets (`O` and hex) are skipped.
    pub(crate) fn command(&mut self, payload: &str) -> Result<String, OracleError> {
        let sum = payload.bytes().fold(0u8, u8::wrapping_add);
        self.stream
            .write_all(format!("${payload}#{sum:02x}").as_bytes())?;
        self.stream.flush()?;
        loop {
            let reply = self.recv()?;
            let console =
                reply.starts_with('O') && reply[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if !console {
                return Ok(reply);
            }
        }
    }

    /// Sends a packet whose reply must be `OK`.
    pub(crate) fn expect_ok(&mut self, payload: &str) -> Result<(), OracleError> {
        let reply = self.command(payload)?;
        if reply == "OK" {
            Ok(())
        } else {
            Err(protocol(payload, &reply))
        }
    }

    /// Writes `data` to guest memory at `addr`.
    pub(crate) fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        for (chunk, a) in data.chunks(CHUNK).zip((addr..).step_by(CHUNK)) {
            self.expect_ok(&format!("M{a:x},{:x}:{}", chunk.len(), to_hex(chunk)))?;
        }
        Ok(())
    }

    /// Reads `len` bytes of guest memory from `addr`.
    pub(crate) fn read_mem(&mut self, addr: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        let mut out = Vec::with_capacity(len);
        for a in (addr..).step_by(CHUNK).take(len.div_ceil(CHUNK)) {
            let n = (len - out.len()).min(CHUNK);
            let payload = format!("m{a:x},{n:x}");
            let reply = self.command(&payload)?;
            match from_hex(&reply) {
                Ok(bytes) if bytes.len() == n => out.extend(bytes),
                _ => return Err(protocol(&payload, &reply)),
            }
        }
        Ok(out)
    }

    /// Reads the little-endian word at `addr`.
    pub(crate) fn read_word(&mut self, addr: u32) -> Result<u32, OracleError> {
        let b = self.read_mem(addr, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Writes the 32-bit register `n` (GDB's number).
    pub(crate) fn set_reg(&mut self, n: u32, value: u32) -> Result<(), OracleError> {
        self.expect_ok(&format!("P{n:x}={}", to_hex(&value.to_le_bytes())))
    }

    /// Reads the 32-bit register `n`.
    pub(crate) fn read_reg(&mut self, n: u32) -> Result<u32, OracleError> {
        let payload = format!("p{n:x}");
        let reply = self.command(&payload)?;
        match from_hex(&reply).map(<[u8; 4]>::try_from) {
            Ok(Ok(word)) => Ok(u32::from_le_bytes(word)),
            _ => Err(protocol(&payload, &reply)),
        }
    }

    /// Reads the first `count` registers of the `g` packet.
    pub(crate) fn read_regs(&mut self, count: usize) -> Result<Vec<u32>, OracleError> {
        let reply = self.command("g")?;
        match from_hex(&reply) {
            Ok(bytes) if bytes.len() >= count * 4 => Ok(bytes
                .as_chunks::<4>()
                .0
                .iter()
                .take(count)
                .map(|c| u32::from_le_bytes(*c))
                .collect()),
            _ => Err(protocol("g", &reply)),
        }
    }

    /// Reads the target description document `name` (`qXfer:features:read`).
    pub(crate) fn read_features(&mut self, name: &str) -> Result<String, OracleError> {
        let mut doc = String::new();
        loop {
            let at = doc.len();
            let payload = format!("qXfer:features:read:{name}:{at:x},{CHUNK:x}");
            let reply = self.command(&payload)?;
            match reply.split_at_checked(1) {
                Some(("l", data)) => {
                    doc.push_str(data);
                    return Ok(doc);
                }
                Some(("m", data)) if !data.is_empty() => doc.push_str(data),
                _ => return Err(protocol(&payload, &reply)),
            }
        }
    }

    /// Steps one instruction and gives the stop reply.
    pub(crate) fn step(&mut self) -> Result<String, OracleError> {
        let reply = self.command("s")?;
        if reply.starts_with('T') || reply.starts_with('S') {
            Ok(reply)
        } else {
            Err(protocol("s", &reply))
        }
    }

    /// Runs the monitor command `cmd` (`qRcmd`).
    pub(crate) fn monitor(&mut self, cmd: &str) -> Result<(), OracleError> {
        self.expect_ok(&format!("qRcmd,{}", to_hex(cmd.as_bytes())))
    }

    /// The payload of the next packet, acknowledged.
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

    /// The next byte of the stream; its end is an error.
    fn byte(&mut self) -> Result<u8, OracleError> {
        if self.pos == self.len {
            let n = self.stream.read(&mut self.buf)?;
            (self.len, self.pos) = (n, 0);
            if n == 0 {
                return Err(OracleError::Io("connection closed".into()));
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Ok(b)
    }
}

/// The most bytes one read of the stream takes.
const READ: usize = 4096;

/// The largest memory chunk of an `m` or `M` packet.
const CHUNK: usize = 1024;

/// The error of the reply `reply` to `payload` (its start).
fn protocol(payload: &str, reply: &str) -> OracleError {
    let short = payload.get(..40).unwrap_or(payload);
    OracleError::Protocol(format!("{short} -> {reply:?}"))
}

/// An in-memory GDB stub for the tests: a closure answers each packet.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::rc::Rc;

    /// The stub's state, which a test shares through [`Stub::state`].
    pub(crate) struct State {
        answer: Box<dyn FnMut(&str) -> String>,
        /// The bytes the client hasn't read yet.
        pub(crate) pending: VecDeque<u8>,
        /// The packets received.
        pub(crate) log: Vec<String>,
        /// The number of the I/O operation (writes, flushes, and reads) that fails.
        pub(crate) fail_io_at: usize,
        io_ops: usize,
        partial: Vec<u8>,
    }

    /// The stub.
    pub(crate) struct Stub {
        pub(crate) state: Rc<RefCell<State>>,
    }

    impl Stub {
        /// The stub that answers each packet's payload with `answer`'s text (framed by [`frame`], or not).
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

    /// `payload` as a packet.
    pub(crate) fn frame(payload: &str) -> String {
        let sum = payload.bytes().fold(0u8, u8::wrapping_add);
        format!("${payload}#{sum:02x}")
    }

    /// The first whole packet of `partial`, removed with what precedes it.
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
mod tests;
