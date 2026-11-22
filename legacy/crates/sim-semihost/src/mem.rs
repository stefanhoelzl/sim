//! Guest memory port: how the semihosting host reads argument blocks and buffers.

use sim_types::{Addr, MemFault};

/// Guest memory as seen by the semihosting host (implemented by the machine).
///
/// Multi-byte fields are little-endian: [SEMIHOST] "The semihosting interface" requires the processor's
/// endianness, and the supported cores are little-endian.
pub trait GuestMemory {
    /// Fills `buf` with the bytes at `addr..addr + buf.len()`.
    ///
    /// # Errors
    /// [`MemFault`] if any byte of the range is not readable.
    fn read(&mut self, addr: Addr, buf: &mut [u8]) -> Result<(), MemFault>;

    /// Stores `data` at `addr..addr + data.len()`.
    ///
    /// # Errors
    /// [`MemFault`] if any byte of the range is not writable.
    fn write(&mut self, addr: Addr, data: &[u8]) -> Result<(), MemFault>;
}

/// Reads the `N` 32-bit fields of the argument block at `base`.
pub(crate) fn read_fields<const N: usize, M: GuestMemory + ?Sized>(
    mem: &mut M,
    base: Addr,
) -> Result<[u32; N], MemFault> {
    let mut out = [0u32; N];
    for (i, field) in (0u32..).zip(out.iter_mut()) {
        let mut b = [0u8; 4];
        mem.read(base.wrapping_add(4 * i), &mut b)?;
        *field = u32::from_le_bytes(b);
    }
    Ok(out)
}

/// Reads `len` bytes at `addr`, in steps, so the buffer only grows as far as the memory is readable.
pub(crate) fn read_bytes<M: GuestMemory + ?Sized>(
    mem: &mut M,
    addr: Addr,
    len: u32,
) -> Result<Vec<u8>, MemFault> {
    const STEP: u32 = 4096;
    let mut out = Vec::new();
    let mut done = 0;
    while done < len {
        let n = (len - done).min(STEP);
        let start = out.len();
        out.resize(start + n as usize, 0);
        mem.read(addr.wrapping_add(done), &mut out[start..])?;
        done += n;
    }
    Ok(out)
}

/// Writes the 32-bit fields `values` to the block at `base`.
pub(crate) fn write_fields<M: GuestMemory + ?Sized>(
    mem: &mut M,
    base: Addr,
    values: &[u32],
) -> Result<(), MemFault> {
    for (i, v) in (0u32..).zip(values) {
        mem.write(base.wrapping_add(4 * i), &v.to_le_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    use super::GuestMemory;
    use sim_types::{Addr, MemFault};

    /// A flat little-endian RAM at `base`; every access outside it faults at its start address.
    pub(crate) struct FlatMem {
        base: u32,
        bytes: Vec<u8>,
        protected: Option<u32>,
    }

    impl FlatMem {
        pub(crate) fn new(base: u32, size: usize) -> Self {
            Self {
                base,
                bytes: vec![0; size],
                protected: None,
            }
        }

        fn range(&self, addr: Addr, len: usize) -> Result<std::ops::Range<usize>, MemFault> {
            let start = addr
                .offset_from(Addr::new(self.base))
                .map(|o| o as usize)
                .filter(|&s| s + len <= self.bytes.len())
                .ok_or(MemFault { addr })?;
            Ok(start..start + len)
        }

        /// Makes guest writes to the word at `addr` fault (like flash); `put` still works.
        pub(crate) fn protect(&mut self, addr: u32) {
            self.protected = Some(addr);
        }

        pub(crate) fn put(&mut self, addr: u32, data: &[u8]) {
            let r = self.range(Addr::new(addr), data.len()).unwrap();
            self.bytes[r].copy_from_slice(data);
        }

        pub(crate) fn put_words(&mut self, addr: u32, words: &[u32]) {
            for (i, w) in (0u32..).zip(words) {
                self.put(addr + 4 * i, &w.to_le_bytes());
            }
        }

        pub(crate) fn get(&self, addr: u32, len: usize) -> &[u8] {
            &self.bytes[self.range(Addr::new(addr), len).unwrap()]
        }

        pub(crate) fn word(&self, addr: u32) -> u32 {
            u32::from_le_bytes(self.get(addr, 4).try_into().unwrap())
        }
    }

    impl GuestMemory for FlatMem {
        fn read(&mut self, addr: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
            let r = self.range(addr, buf.len())?;
            buf.copy_from_slice(&self.bytes[r]);
            Ok(())
        }

        fn write(&mut self, addr: Addr, data: &[u8]) -> Result<(), MemFault> {
            if self.protected == Some(addr.get()) {
                return Err(MemFault { addr });
            }
            let r = self.range(addr, data.len())?;
            self.bytes[r].copy_from_slice(data);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FlatMem;
    use super::*;

    #[test]
    fn fields_are_little_endian_words() {
        let mut m = FlatMem::new(0x100, 16);
        m.put(0x100, &[1, 0, 0, 0, 0x78, 0x56, 0x34, 0x12]);
        assert_eq!(
            read_fields::<2, _>(&mut m, Addr::new(0x100)),
            Ok([1, 0x1234_5678])
        );
        write_fields(&mut m, Addr::new(0x108), &[0xAABB_CCDD]).unwrap();
        assert_eq!(m.get(0x108, 4), [0xDD, 0xCC, 0xBB, 0xAA]);
    }

    #[test]
    fn faults_report_the_address() {
        let mut m = FlatMem::new(0x100, 8);
        let fault = MemFault {
            addr: Addr::new(0x108),
        };
        assert_eq!(read_fields::<3, _>(&mut m, Addr::new(0x100)), Err(fault));
        assert_eq!(write_fields(&mut m, Addr::new(0x104), &[1, 2]), Err(fault));
        assert_eq!(
            read_fields::<1, _>(&mut m, Addr::new(0x10)),
            Err(MemFault {
                addr: Addr::new(0x10)
            })
        );
    }
}
