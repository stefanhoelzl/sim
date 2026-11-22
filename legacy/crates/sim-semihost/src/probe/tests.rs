use std::collections::BTreeMap;

use sim_types::Instant;

use super::*;
use crate::console::MemConsole;
use crate::exit::StopReason;
use crate::files::MemFiles;

/// The Debug Control Block registers the probe uses through [`DebugAccess`] (`DCRSR.REGWnR` is bit 16).
const DCRSR: u32 = 0xE000_EDF4;
const DCRDR: u32 = 0xE000_EDF8;
const REGWNR: u32 = 1 << 16;
const CODE: u32 = 0x0800_0100;
const TEXT: u32 = 0x2000_0000;
const BLOCK: u32 = 0x2000_0100;

/// A core behind a debug access port: the DCB registers, R0-R15 and byte memory. Accesses to the `faulty`
/// address fault, and writes of `faulty_write` (address, value).
#[derive(Default)]
struct Target {
    regs: [u32; 16],
    dhcsr: u32,
    dfsr: u32,
    dcrdr: u32,
    mem: BTreeMap<u32, u8>,
    faulty: Option<u32>,
    faulty_write: Option<(u32, u32)>,
}

impl Target {
    /// Halted on `insn` at [`CODE`] with `op`/`param` in r0/r1.
    fn halted_on(insn: u16, op: u32, param: u32) -> Self {
        let mut t = Self {
            dfsr: DFSR_BKPT,
            dhcsr: 0x0003,
            ..Self::default()
        };
        t.regs[..2].copy_from_slice(&[op, param]);
        t.regs[15] = CODE;
        t.put(CODE, &insn.to_le_bytes());
        t
    }

    fn put(&mut self, a: u32, bytes: &[u8]) {
        for (i, &b) in (0..).zip(bytes) {
            self.mem.insert(a + i, b);
        }
    }

    fn check(&self, a: Addr) -> Result<(), MemFault> {
        match self.faulty {
            Some(f) if f == a.get() => Err(MemFault { addr: a }),
            _ => Ok(()),
        }
    }
}

impl DebugAccess for Target {
    fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
        self.check(a)?;
        let word = match a.get() {
            DFSR => Some(self.dfsr),
            DCRDR => Some(self.dcrdr),
            _ => None,
        };
        match word {
            Some(w) => buf.copy_from_slice(&w.to_le_bytes()),
            None => {
                for (i, b) in (0..).zip(buf.iter_mut()) {
                    *b = self.mem.get(&(a.get() + i)).copied().unwrap_or(0);
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault> {
        self.check(a)?;
        let v = u32::from_le_bytes(data.try_into().unwrap_or([0; 4]));
        if self.faulty_write == Some((a.get(), v)) {
            return Err(MemFault { addr: a });
        }
        match a.get() {
            DHCSR => self.dhcsr = v & 0xFFFF,
            DFSR => self.dfsr &= !v,
            DCRDR => self.dcrdr = v,
            DCRSR if v & REGWNR != 0 => self.regs[(v & 0xF) as usize] = self.dcrdr,
            DCRSR => self.dcrdr = self.regs[(v & 0xF) as usize],
            other => self.put(other, data),
        }
        Ok(())
    }

    fn now(&self) -> Instant {
        Instant::from_ps(5)
    }

    fn wake_at(&mut self, _: Instant) {}
}

fn probe() -> Semihosting<MemConsole> {
    Semihosting::new(Config::default(), MemConsole::new())
}

#[test]
fn debug_shows_the_state_and_whether_there_are_files() {
    let p = probe();
    let text = format!("{p:?}");
    assert!(text.starts_with("Semihosting { host: Semihost {"), "{text}");
    assert!(
        text.ends_with("files: false, exit: None, error: None }"),
        "{text}"
    );
    let p = p.with_files(Box::new(MemFiles::new()));
    assert!(format!("{p:?}").contains("files: true"));
}

#[test]
fn attaching_enables_halting_debug_and_passes_on() {
    let mut t = Target::default();
    let mut p = probe();
    assert_eq!(p.on_event(DebugEvent::Attached, &mut t), ProbeAction::Pass);
    assert_eq!(t.dhcsr, 1, "C_DEBUGEN, not halted");
    assert!(p.error().is_none());
    t.faulty = Some(DHCSR);
    assert_eq!(p.on_event(DebugEvent::Attached, &mut t), ProbeAction::Pass);
    assert!(matches!(p.error(), Some(SemihostError::Memory(_))));
}

#[test]
fn a_semihosting_bkpt_is_served_and_the_core_resumed_after_it() {
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x04, TEXT);
    t.put(TEXT, b"hello\0");
    let mut p = probe();
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Continue
    );
    assert_eq!(p.console().stdout, b"hello");
    assert_eq!(
        (t.regs[0], t.regs[15]),
        (0, CODE + 2),
        "r0 written, BKPT stepped over"
    );
    assert_eq!(
        (t.dfsr, t.dhcsr),
        (0, 1),
        "DFSR.BKPT cleared, C_HALT cleared"
    );
}

#[test]
fn other_halts_are_not_the_probes() {
    let mut p = probe();
    let mut t = Target::halted_on(0xBE01, 0x04, TEXT);
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Pass,
        "BKPT #1"
    );
    t.dfsr = 1;
    t.put(CODE, &BKPT_SEMIHOSTING.to_le_bytes());
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Pass,
        "a halt request"
    );
    assert_eq!(t.dhcsr, 3, "still halted");
    assert_eq!(p.on_event(DebugEvent::Wake, &mut t), ProbeAction::Pass);
    let request = DebugEvent::HostRequest(b"?");
    assert_eq!(p.on_event(request, &mut t), ProbeAction::Pass);
    assert!(p.error().is_none() && p.exit().is_none());
}

#[test]
fn sys_exit_ends_the_run_with_the_status() {
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x20, BLOCK);
    t.put(BLOCK, &[0x26, 0, 2, 0, 3, 0, 0, 0]);
    let mut p = probe();
    assert_eq!(p.on_event(DebugEvent::Halted, &mut t), ProbeAction::Exit(3));
    assert_eq!(p.exit(), Some(Exit::Application { status: 3 }));
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x18, 0x2_0024);
    assert_eq!(p.on_event(DebugEvent::Halted, &mut t), ProbeAction::Exit(1));
    let stopped = Exit::Stopped {
        reason: StopReason::InternalError,
        subcode: None,
    };
    assert_eq!(p.exit(), Some(stopped));
}

#[test]
fn a_call_that_fails_leaves_the_core_halted() {
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x04, TEXT);
    t.faulty = Some(TEXT);
    let mut p = probe();
    assert_eq!(p.on_event(DebugEvent::Halted, &mut t), ProbeAction::Pass);
    assert!(matches!(p.error(), Some(SemihostError::Memory(_))));
    assert_eq!(t.dhcsr, 3);
    for faulty in [DFSR, CODE, DCRDR] {
        let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x04, TEXT);
        t.faulty = Some(faulty);
        assert_eq!(p.on_event(DebugEvent::Halted, &mut t), ProbeAction::Pass);
    }
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x04, TEXT);
    t.put(TEXT, b"\0");
    t.faulty = Some(DHCSR);
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Pass,
        "resume refused"
    );
}

#[test]
fn host_files_serve_ordinary_paths() {
    let mut files = MemFiles::new();
    files.insert(b"data.txt", b"xyz");
    let mut p = probe().with_files(Box::new(files));
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x01, BLOCK);
    t.put(TEXT, b"data.txt\0");
    let block: Vec<u8> = [TEXT, 0, 8].iter().flat_map(|w| w.to_le_bytes()).collect();
    t.put(BLOCK, &block);
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Continue
    );
    assert_ne!(t.regs[0], u32::MAX, "a handle, not an error");
}

#[test]
fn a_failed_register_transfer_leaves_the_core_halted() {
    let writes = [
        (DCRSR, 0),
        (DCRSR, 1),
        (DCRDR, 0),
        (DCRSR, REGWNR),
        (DCRSR, REGWNR | PC),
        (DFSR, DFSR_BKPT),
    ];
    for faulty_write in writes {
        let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x04, TEXT);
        t.put(TEXT, b"\0");
        t.faulty_write = Some(faulty_write);
        let mut p = probe();
        let action = p.on_event(DebugEvent::Halted, &mut t);
        assert_eq!(action, ProbeAction::Pass, "{faulty_write:x?}");
        assert!(matches!(p.error(), Some(SemihostError::Memory(_))));
    }
}

#[test]
fn calls_write_guest_memory_through_the_port() {
    let mut t = Target::halted_on(BKPT_SEMIHOSTING, 0x16, BLOCK);
    t.put(BLOCK, &TEXT.to_le_bytes());
    let mut p = probe();
    assert_eq!(
        p.on_event(DebugEvent::Halted, &mut t),
        ProbeAction::Continue
    );
    assert_eq!(t.mem.get(&TEXT), Some(&0), "SYS_HEAPINFO wrote its block");
}
