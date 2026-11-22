//! Console port: the host side of the `:tt` streams, `SYS_WRITEC`/`SYS_WRITE0` and `SYS_READC`.

use std::collections::VecDeque;
use std::io::{self, Read, Write};

/// Console output stream. `:tt` opened for writing is stdout, for appending stderr
/// ([SEMIHOST] `SYS_OPEN (0x01)`, extension `SH_EXT_STDOUT_STDERR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stream {
    /// Standard output; also the debug channel of `SYS_WRITEC`/`SYS_WRITE0`.
    Stdout,
    /// Standard error.
    Stderr,
}

/// Host console (low call rate: `dyn` is fine).
pub trait Console {
    /// Writes all of `bytes` to `stream`.
    ///
    /// # Errors
    /// A host I/O error; the semihosting call fails with [`crate::SemihostError::Console`].
    fn write(&mut self, stream: Stream, bytes: &[u8]) -> io::Result<()>;

    /// Reads up to `buf.len()` bytes of console input; `Ok(0)` is end of input.
    ///
    /// # Errors
    /// A host I/O error; the semihosting call fails with [`crate::SemihostError::Console`].
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
}

/// In-memory console: records output, serves queued input (tests, harness capture).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemConsole {
    /// Everything written to stdout.
    pub stdout: Vec<u8>,
    /// Everything written to stderr.
    pub stderr: Vec<u8>,
    input: VecDeque<u8>,
}

impl MemConsole {
    /// An empty console with no input.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `bytes` as console input.
    pub fn push_input(&mut self, bytes: &[u8]) {
        self.input.extend(bytes);
    }
}

impl Console for MemConsole {
    fn write(&mut self, stream: Stream, bytes: &[u8]) -> io::Result<()> {
        match stream {
            Stream::Stdout => self.stdout.extend_from_slice(bytes),
            Stream::Stderr => self.stderr.extend_from_slice(bytes),
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

/// Console on host streams: output to `out`/`err` (flushed per call), input from `input`.
#[derive(Debug)]
pub struct StdConsole<I, O, E> {
    input: I,
    out: O,
    err: E,
}

impl StdConsole<io::Empty, io::Stdout, io::Stderr> {
    /// The process's stdout and stderr. Console input is empty (end of input): forwarding host stdin
    /// would make runs depend on the terminal; pass `io::stdin()` to [`StdConsole::new`] to opt in.
    #[must_use]
    pub fn stdio() -> Self {
        Self::new(io::empty(), io::stdout(), io::stderr())
    }
}

impl<I: Read, O: Write, E: Write> StdConsole<I, O, E> {
    /// A console on the given streams.
    pub fn new(input: I, out: O, err: E) -> Self {
        Self { input, out, err }
    }
}

impl<I: Read, O: Write, E: Write> Console for StdConsole<I, O, E> {
    fn write(&mut self, stream: Stream, bytes: &[u8]) -> io::Result<()> {
        let w: &mut dyn Write = match stream {
            Stream::Stdout => &mut self.out,
            Stream::Stderr => &mut self.err,
        };
        w.write_all(bytes).and_then(|()| w.flush())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mem_console_separates_streams_and_serves_input() {
        let mut c = MemConsole::new();
        c.write(Stream::Stdout, b"out").unwrap();
        c.write(Stream::Stderr, b"err").unwrap();
        c.push_input(b"abc");
        let mut buf = [0u8; 2];
        assert_eq!(c.read(&mut buf).unwrap(), 2);
        assert_eq!(&buf, b"ab");
        assert_eq!(
            (c.stdout.as_slice(), c.stderr.as_slice()),
            (&b"out"[..], &b"err"[..])
        );
    }

    #[test]
    fn std_console_writes_to_its_streams() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let read = {
            let mut c = StdConsole::new(&b"in"[..], &mut out, &mut err);
            c.write(Stream::Stdout, b"o").unwrap();
            c.write(Stream::Stderr, b"e").unwrap();
            let mut buf = [0u8; 4];
            c.read(&mut buf).unwrap()
        };
        assert_eq!(read, 2);
        assert_eq!((out, err), (b"o".to_vec(), b"e".to_vec()));
    }

    #[test]
    fn stdio_console_has_no_input() {
        let mut c = StdConsole::stdio();
        c.write(Stream::Stdout, b"").unwrap();
        c.write(Stream::Stderr, b"").unwrap();
        assert_eq!(c.read(&mut [0u8; 1]).unwrap(), 0);
    }

    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("broken pipe"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn std_console_reports_host_errors() {
        let mut c = StdConsole::new(io::empty(), Broken, Broken);
        assert!(c.write(Stream::Stdout, b"x").is_err());
        let mut ok = Broken;
        assert!(ok.flush().is_ok());
    }
}
