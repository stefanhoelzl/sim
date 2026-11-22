//! Optional host file port. Without one, only the special `:tt` and `:semihosting-features` paths open.

use std::collections::BTreeMap;

/// Error numbers reported through `SYS_ERRNO` ([SEMIHOST] `SYS_ERRNO (0x13)`: host-specific values).
///
/// The values are the ones newlib and Linux share, so a newlib-based guest decodes them correctly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Errno {
    /// `ENOENT` (2): no such file.
    NoEnt,
    /// `EIO` (5): host I/O error.
    Io,
    /// `EBADF` (9): bad handle, or the handle is not open for this access.
    BadF,
    /// `EACCES` (13): permission denied.
    Acces,
    /// `EINVAL` (22): invalid argument (open mode, path).
    Inval,
    /// `EMFILE` (24): too many open handles.
    MFile,
    /// `ESPIPE` (29): the handle is not seekable (console).
    SPipe,
}

impl Errno {
    /// The numeric value written to the guest.
    #[must_use]
    pub fn code(self) -> u32 {
        match self {
            Self::NoEnt => 2,
            Self::Io => 5,
            Self::BadF => 9,
            Self::Acces => 13,
            Self::Inval => 22,
            Self::MFile => 24,
            Self::SPipe => 29,
        }
    }
}

/// Access requested by an ISO C `fopen` mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// `r…`: the file must exist.
    Read,
    /// `w…`: create or truncate.
    Write,
    /// `a…`: create if missing; every write goes to the end.
    Append,
}

/// A decoded `SYS_OPEN` mode ([SEMIHOST] `SYS_OPEN (0x01)`, table "Value of mode": 0 = `r` … 11 = `a+b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenMode {
    /// `r`, `w` or `a`.
    pub access: Access,
    /// `+`: open for update (reading and writing).
    pub update: bool,
    /// `b`: binary.
    pub binary: bool,
}

impl OpenMode {
    /// Decodes a mode number; `None` above 11.
    #[must_use]
    pub fn from_number(n: u32) -> Option<Self> {
        let access = match n / 4 {
            0 => Access::Read,
            1 => Access::Write,
            2 => Access::Append,
            _ => return None,
        };
        Some(Self {
            access,
            update: n & 2 != 0,
            binary: n & 1 != 0,
        })
    }

    /// Whether reads are allowed.
    #[must_use]
    pub fn readable(self) -> bool {
        self.access == Access::Read || self.update
    }

    /// Whether writes are allowed.
    #[must_use]
    pub fn writable(self) -> bool {
        self.access != Access::Read || self.update
    }
}

/// An adapter's handle for an open file (distinct from the guest-visible semihosting handle).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(pub u32);

/// Host files behind `SYS_OPEN` of ordinary paths. Opt-in: a [`crate::Semihost`] call gets one only if the
/// caller passes it in [`crate::Host::files`].
pub trait Files {
    /// Opens `path` (the guest's bytes, without terminator).
    ///
    /// # Errors
    /// The error number to report, e.g. [`Errno::NoEnt`].
    fn open(&mut self, path: &[u8], mode: OpenMode) -> Result<FileId, Errno>;
    /// Closes `id`.
    ///
    /// # Errors
    /// [`Errno::BadF`] for an unknown id, or a host error.
    fn close(&mut self, id: FileId) -> Result<(), Errno>;
    /// Reads at the current position into `buf`; returns the number of bytes read (0 at end of file).
    ///
    /// # Errors
    /// [`Errno::BadF`] for an unknown or write-only id, or a host error.
    fn read(&mut self, id: FileId, buf: &mut [u8]) -> Result<usize, Errno>;
    /// Writes `data` at the current position (at the end in append mode); returns the bytes written.
    ///
    /// # Errors
    /// [`Errno::BadF`] for an unknown or read-only id, or a host error.
    fn write(&mut self, id: FileId, data: &[u8]) -> Result<usize, Errno>;
    /// Moves the position to byte `pos` from the start.
    ///
    /// # Errors
    /// [`Errno::BadF`] for an unknown id, or a host error.
    fn seek(&mut self, id: FileId, pos: u32) -> Result<(), Errno>;
    /// Current length in bytes.
    ///
    /// # Errors
    /// [`Errno::BadF`] for an unknown id, or a host error.
    fn len(&mut self, id: FileId) -> Result<u32, Errno>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OpenFile {
    path: Vec<u8>,
    pos: usize,
    mode: OpenMode,
}

/// In-memory files keyed by path (tests; deterministic input files for the guest).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemFiles {
    files: BTreeMap<Vec<u8>, Vec<u8>>,
    open: Vec<Option<OpenFile>>,
}

impl MemFiles {
    /// No files.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates or replaces the file `path`.
    pub fn insert(&mut self, path: &[u8], contents: &[u8]) {
        self.files.insert(path.to_vec(), contents.to_vec());
    }

    /// Contents of the file `path`.
    #[must_use]
    pub fn contents(&self, path: &[u8]) -> Option<&[u8]> {
        self.files.get(path).map(Vec::as_slice)
    }

    fn handle(&mut self, id: FileId) -> Result<&mut OpenFile, Errno> {
        self.open
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
            .ok_or(Errno::BadF)
    }
}

impl Files for MemFiles {
    fn open(&mut self, path: &[u8], mode: OpenMode) -> Result<FileId, Errno> {
        match mode.access {
            Access::Read if !self.files.contains_key(path) => return Err(Errno::NoEnt),
            Access::Read => {}
            Access::Write => self.insert(path, &[]),
            Access::Append => {
                self.files.entry(path.to_vec()).or_default();
            }
        }
        let file = Some(OpenFile {
            path: path.to_vec(),
            pos: 0,
            mode,
        });
        let slot = self.open.iter().position(Option::is_none);
        let index = slot.unwrap_or(self.open.len());
        if slot.is_none() {
            self.open.push(None);
        }
        self.open[index] = file;
        u32::try_from(index).map(FileId).or(Err(Errno::MFile))
    }

    fn close(&mut self, id: FileId) -> Result<(), Errno> {
        self.handle(id)?;
        self.open[id.0 as usize] = None;
        Ok(())
    }

    fn read(&mut self, id: FileId, buf: &mut [u8]) -> Result<usize, Errno> {
        let f = self
            .open
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
            .filter(|f| f.mode.readable())
            .ok_or(Errno::BadF)?;
        let data = self.files.get(&f.path).map_or(&[][..], Vec::as_slice);
        let src = data.get(f.pos..).unwrap_or(&[]);
        let n = src.len().min(buf.len());
        buf[..n].copy_from_slice(&src[..n]);
        f.pos += n;
        Ok(n)
    }

    fn write(&mut self, id: FileId, data: &[u8]) -> Result<usize, Errno> {
        let f = self
            .open
            .get_mut(id.0 as usize)
            .and_then(Option::as_mut)
            .filter(|f| f.mode.writable())
            .ok_or(Errno::BadF)?;
        let file = self.files.entry(f.path.clone()).or_default();
        if f.mode.access == Access::Append {
            f.pos = file.len();
        }
        let end = f.pos + data.len();
        if file.len() < end {
            file.resize(end, 0);
        }
        file[f.pos..end].copy_from_slice(data);
        f.pos = end;
        Ok(data.len())
    }

    fn seek(&mut self, id: FileId, pos: u32) -> Result<(), Errno> {
        self.handle(id)?.pos = pos as usize;
        Ok(())
    }

    fn len(&mut self, id: FileId) -> Result<u32, Errno> {
        let path = self.handle(id)?.path.clone();
        let len = self.files.get(&path).map_or(0, Vec::len);
        u32::try_from(len).or(Err(Errno::Io))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(n: u32) -> OpenMode {
        OpenMode::from_number(n).unwrap()
    }

    #[test]
    fn errno_values_match_newlib_and_linux() {
        let all = [
            (Errno::NoEnt, 2),
            (Errno::Io, 5),
            (Errno::BadF, 9),
            (Errno::Acces, 13),
            (Errno::Inval, 22),
            (Errno::MFile, 24),
            (Errno::SPipe, 29),
        ];
        for (e, code) in all {
            assert_eq!(e.code(), code, "{e:?}");
        }
    }

    #[test]
    fn open_modes_follow_the_fopen_table() {
        use Access::{Append as A, Read as R, Write as W};
        let decoded: Vec<(Access, bool, bool)> = (0..12)
            .map(|n| {
                let m = mode(n);
                (m.access, m.update, m.binary)
            })
            .collect();
        assert_eq!(
            decoded,
            [
                (R, false, false),
                (R, false, true),
                (R, true, false),
                (R, true, true),
                (W, false, false),
                (W, false, true),
                (W, true, false),
                (W, true, true),
                (A, false, false),
                (A, false, true),
                (A, true, false),
                (A, true, true),
            ]
        );
        assert_eq!(OpenMode::from_number(12), None);
        assert!(mode(0).readable() && !mode(0).writable());
        assert!(mode(2).readable() && mode(2).writable());
        assert!(!mode(4).readable() && mode(4).writable());
        assert!(!mode(8).readable() && mode(8).writable());
        assert!(mode(10).readable());
    }

    #[test]
    fn reading_a_missing_file_fails() {
        let mut f = MemFiles::new();
        assert_eq!(f.open(b"in.txt", mode(0)), Err(Errno::NoEnt));
    }

    #[test]
    fn read_seek_and_length() {
        let mut f = MemFiles::new();
        f.insert(b"in.txt", b"hello");
        let id = f.open(b"in.txt", mode(1)).unwrap();
        let mut buf = [0u8; 3];
        assert_eq!(f.read(id, &mut buf), Ok(3));
        assert_eq!(&buf, b"hel");
        assert_eq!(f.read(id, &mut buf), Ok(2));
        assert_eq!(f.read(id, &mut buf), Ok(0));
        f.seek(id, 1).unwrap();
        assert_eq!(f.read(id, &mut buf), Ok(3));
        assert_eq!(&buf, b"ell");
        f.seek(id, 100).unwrap();
        assert_eq!(f.read(id, &mut buf), Ok(0));
        assert_eq!(f.len(id), Ok(5));
        assert_eq!(f.write(id, b"x"), Err(Errno::BadF));
    }

    #[test]
    fn write_truncates_and_extends() {
        let mut f = MemFiles::new();
        f.insert(b"out", b"old contents");
        let id = f.open(b"out", mode(4)).unwrap();
        assert_eq!(f.write(id, b"ab"), Ok(2));
        f.seek(id, 4).unwrap();
        assert_eq!(f.write(id, b"c"), Ok(1));
        f.seek(id, 0).unwrap();
        assert_eq!(f.write(id, b"A"), Ok(1));
        assert_eq!(f.contents(b"out"), Some(&b"Ab\0\0c"[..]));
        assert_eq!(f.read(id, &mut [0u8; 1]), Err(Errno::BadF));
    }

    #[test]
    fn append_writes_at_the_end_and_creates() {
        let mut f = MemFiles::new();
        let id = f.open(b"log", mode(10)).unwrap();
        f.write(id, b"one").unwrap();
        f.seek(id, 0).unwrap();
        f.write(id, b"two").unwrap();
        assert_eq!(f.contents(b"log"), Some(&b"onetwo"[..]));
        let again = f.open(b"log", mode(8)).unwrap();
        f.write(again, b"!").unwrap();
        assert_eq!(f.contents(b"log"), Some(&b"onetwo!"[..]));
    }

    #[test]
    fn ids_are_reused_after_close() {
        let mut f = MemFiles::new();
        let a = f.open(b"a", mode(4)).unwrap();
        let b = f.open(b"b", mode(4)).unwrap();
        assert_eq!((a, b), (FileId(0), FileId(1)));
        f.close(a).unwrap();
        assert_eq!(f.open(b"c", mode(4)), Ok(FileId(0)));
    }

    #[test]
    fn unknown_ids_are_bad_handles() {
        let mut f = MemFiles::new();
        let id = f.open(b"a", mode(6)).unwrap();
        f.close(id).unwrap();
        assert_eq!(f.close(id), Err(Errno::BadF));
        assert_eq!(f.read(id, &mut [0u8; 1]), Err(Errno::BadF));
        assert_eq!(f.write(FileId(7), b"x"), Err(Errno::BadF));
        assert_eq!(f.seek(id, 0), Err(Errno::BadF));
        assert_eq!(f.len(id), Err(Errno::BadF));
    }
}
