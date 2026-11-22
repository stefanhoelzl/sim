//! [`Fake`]: a core behind a debug access port, for the unit tests: the Debug Control Block (`DHCSR` control bits,
//! `DFSR` write-one-to-clear, the `DCRSR`/`DCRDR` transfer over registers by `REGSEL`), the FPB (`FP_CTRL` with
//! `NUM_CODE`, eight comparators) and byte memory. Access number `fail_at` (counting reads and writes from 0)
//! faults, so a test can fail each access of an operation in turn; writes to `rom` do not change it.

use std::collections::BTreeMap;

use sim_types::{Addr, DebugAccess, Instant, MemFault};

use crate::target::{DFSR, DHCSR, FP_COMP0, FP_CTRL};

const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;

#[derive(Debug, Default)]
pub(crate) struct Fake {
    /// Core registers by `REGSEL`.
    pub(crate) regs: BTreeMap<u8, u32>,
    /// `DHCSR` bits [15:0] of the last keyed write.
    pub(crate) dhcsr: u32,
    /// `DHCSR.S_HALT`: the core is halted (a test sets it when it halts the core).
    pub(crate) s_halt: bool,
    pub(crate) dfsr: u32,
    dcrdr: u32,
    /// `FP_CTRL.ENABLE`, and the comparator count `NUM_CODE` reads.
    pub(crate) fp_enable: bool,
    pub(crate) num_code: u32,
    pub(crate) comps: [u32; 8],
    pub(crate) mem: BTreeMap<u32, u8>,
    /// A halfword address that writes do not change.
    pub(crate) rom: Option<u32>,
    pub(crate) accesses: usize,
    pub(crate) fail_at: Option<usize>,
}

impl Fake {
    /// Eight comparators, nothing else set.
    pub(crate) fn new() -> Self {
        Self {
            num_code: 8,
            ..Self::default()
        }
    }

    pub(crate) fn put(&mut self, a: u32, bytes: &[u8]) {
        for (i, &b) in (0..).zip(bytes) {
            self.mem.insert(a + i, b);
        }
    }

    pub(crate) fn get(&self, a: u32, n: u32) -> Vec<u8> {
        (a..a + n)
            .map(|x| self.mem.get(&x).copied().unwrap_or(0))
            .collect()
    }

    pub(crate) fn reg(&self, regsel: u8) -> u32 {
        self.regs.get(&regsel).copied().unwrap_or(0)
    }

    fn count(&mut self, a: Addr) -> Result<(), MemFault> {
        let n = self.accesses;
        self.accesses += 1;
        if self.fail_at == Some(n) {
            Err(MemFault { addr: a })
        } else {
            Ok(())
        }
    }

    fn word(&self, a: u32) -> Option<u32> {
        let n = self.num_code;
        match a {
            DHCSR => Some(self.dhcsr | u32::from(self.s_halt) << 17),
            DFSR => Some(self.dfsr),
            DCRDR => Some(self.dcrdr),
            FP_CTRL => Some(u32::from(self.fp_enable) | (n & 0xF) << 4 | (n >> 4) << 12),
            _ => comparator(a).map(|i| self.comps[i]),
        }
    }

    fn store(&mut self, a: u32, v: u32, data: &[u8]) {
        match a {
            DHCSR if v >> 16 == 0xA05F => self.dhcsr = v & 0xFFFF,
            DFSR => self.dfsr &= !v,
            DCRDR => self.dcrdr = v,
            DCRSR => {
                let sel = u8::try_from(v & 0x7F).unwrap_or(0);
                if v & 1 << 16 == 0 {
                    self.dcrdr = self.reg(sel);
                } else {
                    self.regs.insert(sel, self.dcrdr);
                }
            }
            FP_CTRL if v & 2 != 0 => self.fp_enable = v & 1 != 0,
            _ => match comparator(a) {
                Some(i) => self.comps[i] = v,
                None if self.rom == Some(a) => {}
                None => self.put(a, data),
            },
        }
    }
}

/// The comparator `FP_COMPn` at `a`, if it is one.
fn comparator(a: u32) -> Option<usize> {
    let n = usize::try_from(a.checked_sub(FP_COMP0)? / 4).ok()?;
    (a.is_multiple_of(4) && n < 8).then_some(n)
}

impl DebugAccess for Fake {
    fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
        self.count(a)?;
        match self.word(a.get()) {
            Some(w) => buf.copy_from_slice(&w.to_le_bytes()),
            None => buf.copy_from_slice(&self.get(a.get(), u32::try_from(buf.len()).unwrap_or(0))),
        }
        Ok(())
    }

    fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault> {
        self.count(a)?;
        let mut w = [0; 4];
        let n = data.len().min(4);
        w[..n].copy_from_slice(&data[..n]);
        self.store(a.get(), u32::from_le_bytes(w), data);
        Ok(())
    }

    fn now(&self) -> Instant {
        Instant::ZERO
    }

    fn wake_at(&mut self, _: Instant) {}
}

/// `op` on `make()` fails while any of its accesses faults (each in turn) and succeeds once none does.
pub(crate) fn fails_on_every_fault<T, E>(
    make: impl Fn() -> Fake,
    op: impl Fn(&mut Fake) -> Result<T, E>,
) {
    for n in 0.. {
        let mut t = make();
        t.fail_at = Some(n);
        let r = op(&mut t);
        if t.accesses <= n {
            assert!(r.is_ok(), "no fault, access count {n}");
            return;
        }
        assert!(r.is_err(), "access {n} faulted");
    }
}
