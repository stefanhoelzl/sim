//! The QEMU oracle: `qemu-system-arm -M mps2-an505` (a Cortex-M33) driven through its gdbstub, on an abstract Unix
//! socket of its own (no file).
//!
//! The debugger writes the core registers, ITSTATE included, and memory, and steps exactly one instruction: no guest
//! code loads the state, and nothing in a stub can mask a fault. It can't write the special registers (qemu-11.1.2
//! target/arm/gdbstub.c:419-422), so the prelude sets them (`Prelude`) and the debugger reads them back. A fault shows
//! as an exception entry, IPSR not 0 after the step, and its kind comes from CFSR, HFSR, and SFSR; `system_reset`
//! (which keeps the RAM) then returns to Thread mode, as it does before a step after one that dropped the privilege,
//! which no MSR can raise again.

use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::format::{Block, Exception, Final, Insn, Outcome, State, XPSR_T, changed_runs};
use crate::oracle::{Oracle, OracleError, Prelude, layout};
use crate::rsp::{Rsp, Transport};

/// The GDB number of xPSR in QEMU's M-profile core description.
pub(crate) const XPSR_REG: u32 = 25;
/// The Configurable Fault Status Register.
pub(crate) const CFSR: u32 = 0xE000_ED28;
/// The `HardFault` Status Register.
pub(crate) const HFSR: u32 = 0xE000_ED2C;
/// The `SecureFault` Status Register.
pub(crate) const SFSR: u32 = 0xE000_EDE4;
/// Register reads after `system_reset` before the reset counts as lost: a count, not a time, so the verdict doesn't
/// depend on the host's load.
pub(crate) const RESET_POLLS: usize = 1000;
/// Steps of the prelude QEMU may answer before it ran one (the first after a reset), counted like [`RESET_POLLS`].
pub(crate) const STEP_POLLS: usize = 1000;
/// The bytes below R13 an exception entry may have written, zeroed before the next step.
pub(crate) const FRAME_AREA: u32 = 0x100;
/// The special registers the debugger reads back, by their names in the target description, in the order of
/// `State`'s fields.
pub(crate) const SPECIAL: [&str; 6] = ["msp", "psp", "primask", "faultmask", "basepri", "control"];

/// The oracle's logic on a GDB connection to an M-profile target with the oracles' memory map.
#[derive(Debug)]
pub(crate) struct Session {
    rsp: Rsp,
    dirty: Vec<(u32, usize)>,
    /// The GDB numbers of [`SPECIAL`].
    special: [u32; 6],
    /// Whether the last step left the PE privileged, so the prelude's MSRs take effect.
    privileged: bool,
}

impl Session {
    /// Takes a new connection over: reads the special registers' numbers, writes the vector table and the handlers,
    /// and resets the machine.
    pub(crate) fn new(stream: impl Transport + 'static) -> Result<Self, OracleError> {
        let mut rsp = Rsp::new(stream);
        rsp.command("?")?;
        let special = special_numbers(&mut rsp)?;
        let table: Vec<u8> = (0..64u32)
            .map(|i| match i {
                0 => layout::STACK_TOP,
                _ => (layout::HANDLERS + 4 * i) | 1,
            })
            .flat_map(u32::to_le_bytes)
            .collect();
        rsp.write_mem(layout::VECTOR_TABLE, &table)?;
        rsp.write_mem(layout::HANDLERS, &[0xFE, 0xE7].repeat(128))?;
        let mut session = Self {
            rsp,
            dirty: Vec::new(),
            special,
            privileged: false,
        };
        session.reset()?;
        Ok(session)
    }

    /// Resets the machine and waits until the reset shows: QEMU acknowledges `system_reset` before it applies it,
    /// and a step in between races it. The reset state: R13 the initial stack, the pc the reset handler, IPSR 0.
    fn reset(&mut self) -> Result<(), OracleError> {
        self.rsp.monitor("system_reset")?;
        for _ in 0..RESET_POLLS {
            let regs = self.rsp.read_regs(17)?;
            if regs[13] == layout::STACK_TOP
                && regs[15] & !1 == layout::HANDLERS + 4
                && regs[16].trailing_zeros() >= 9
            {
                self.privileged = true;
                return Ok(());
            }
        }
        Err(OracleError::Protocol(format!(
            "system_reset not observable after {RESET_POLLS} register reads"
        )))
    }

    /// Runs `insn` from `initial` (see [`Oracle::step`]).
    pub(crate) fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        self.load(initial, insn)?;
        self.rsp.step()?;
        let regs = self.rsp.read_regs(17)?;
        let ipsr = regs[16] & 0x1FF;
        if ipsr != 0 {
            let kind = classify(
                ipsr,
                self.rsp.read_word(CFSR)?,
                self.rsp.read_word(HFSR)?,
                self.rsp.read_word(SFSR)?,
            );
            self.reset()?;
            let sp = initial.regs[13];
            self.dirty
                .push((sp.saturating_sub(FRAME_AREA), FRAME_AREA as usize));
            return Ok(Outcome::Exception(kind));
        }
        let mut after = Vec::with_capacity(initial.mem.len());
        for block in &initial.mem {
            let data = self.rsp.read_mem(block.addr, block.data.len())?;
            after.push(Block {
                addr: block.addr,
                data,
            });
        }
        let mut special = [0; 6];
        for (value, &n) in special.iter_mut().zip(&self.special) {
            *value = self.rsp.read_reg(n)?;
        }
        let [msp, psp, primask, faultmask, basepri, control] = special;
        self.privileged = control & 1 == 0;
        let mut out = [0; 16];
        out.copy_from_slice(&regs[..16]);
        Ok(Outcome::Final(Box::new(Final {
            regs: out,
            xpsr: regs[16],
            msp,
            psp,
            primask,
            faultmask,
            basepri,
            control,
            writes: changed_runs(&initial.mem, &after),
        })))
    }

    /// Writes the state of a step: memory, the instruction, the privilege back if the last step dropped it, the
    /// prelude, and the registers.
    fn load(&mut self, initial: &State, insn: Insn) -> Result<(), OracleError> {
        for (addr, len) in std::mem::take(&mut self.dirty) {
            self.rsp.write_mem(addr, &vec![0; len])?;
        }
        let pc = initial.regs[15];
        let code = insn.bytes();
        let blocks = initial.mem.iter().map(|b| (b.addr, &b.data[..]));
        for (addr, data) in blocks.chain([(pc, &code[..])]) {
            self.rsp.write_mem(addr, data)?;
            self.dirty.push((addr, data.len()));
        }
        if !self.privileged {
            self.reset()?;
        }
        self.prelude(&Prelude::of(initial))?;
        for (n, value) in (0u32..).zip(initial.regs) {
            self.rsp.set_reg(n, value)?;
        }
        self.rsp.set_reg(XPSR_REG, initial.xpsr)
    }

    /// Runs `prelude` from its start to its end. The first step after a reset may be answered before it ran (the
    /// pc where it was); such a step is taken again, at most [`STEP_POLLS`] times.
    fn prelude(&mut self, prelude: &Prelude) -> Result<(), OracleError> {
        self.rsp.write_mem(layout::PRELUDE, &prelude.code)?;
        for (n, value) in (0u32..).zip(prelude.regs) {
            self.rsp.set_reg(n, value)?;
        }
        self.rsp.set_reg(15, layout::PRELUDE)?;
        self.rsp.set_reg(XPSR_REG, XPSR_T)?;
        let end = prelude.end();
        let (mut pc, mut stalls, mut stop) = (layout::PRELUDE, 0, String::new());
        while pc != end && stalls < STEP_POLLS && (layout::PRELUDE..end).contains(&pc) {
            stop = self.rsp.step()?;
            let next = self.rsp.read_regs(16)?[15];
            stalls += usize::from(next == pc);
            pc = next;
        }
        if pc == end {
            return Ok(());
        }
        self.reset()?;
        Err(OracleError::Protocol(format!(
            "prelude stopped at {pc:#010x} (stop reply {stop:?})"
        )))
    }
}

/// The GDB numbers of [`SPECIAL`], from the target description (`target.xml` and the documents it includes): a
/// `<reg>`'s `regnum`, else the previous number plus one (GDB's rule).
fn special_numbers(rsp: &mut Rsp) -> Result<[u32; 6], OracleError> {
    let mut doc = rsp.read_features("target.xml")?;
    let hrefs: Vec<String> = doc
        .split("href=\"")
        .skip(1)
        .filter_map(|part| part.split('"').next())
        .map(str::to_owned)
        .collect();
    for href in hrefs {
        doc.push_str(&rsp.read_features(&href)?);
    }
    let mut numbers = std::collections::BTreeMap::new();
    let mut next = 0u32;
    for element in doc.split("<reg ").skip(1) {
        let tag = element.split('>').next().unwrap_or_default();
        let number = attr(tag, "regnum")
            .and_then(|n| n.parse().ok())
            .unwrap_or(next);
        numbers.insert(attr(tag, "name").unwrap_or_default(), number);
        next = number + 1;
    }
    let mut out = [0; 6];
    for (slot, name) in out.iter_mut().zip(SPECIAL) {
        *slot = *numbers
            .get(name)
            .ok_or_else(|| OracleError::Protocol(format!("target has no register {name}")))?;
    }
    Ok(out)
}

/// The value of the attribute `key` in the text of one element.
fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(&format!("{key}=\""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// The kind of the exception QEMU entered: its number (IPSR) and the fault status registers.
pub(crate) fn classify(ipsr: u32, cfsr: u32, hfsr: u32, sfsr: u32) -> Exception {
    const UFSR: [(u32, Exception); 7] = [
        (16, Exception::UndefInstr),
        (17, Exception::InvState),
        (18, Exception::InvPc),
        (19, Exception::NoCp),
        (20, Exception::StackOverflow),
        (24, Exception::Unaligned),
        (25, Exception::DivByZero),
    ];
    match (ipsr, UFSR.iter().find(|(bit, _)| cfsr & (1 << bit) != 0)) {
        (11, _) => Exception::Svc,
        (12, _) => Exception::Bkpt,
        (_, Some((_, kind))) => kind.clone(),
        _ if cfsr & 0xFF00 != 0 => Exception::BusFault,
        _ if cfsr & 0xFF != 0 => Exception::MemManage,
        _ if sfsr & 0xFF != 0 || ipsr == 7 => Exception::SecureFault,
        _ if hfsr & (1 << 31) != 0 => Exception::Bkpt,
        _ => Exception::Other(format!(
            "ipsr={ipsr} cfsr={cfsr:#x} hfsr={hfsr:#x} sfsr={sfsr:#x}"
        )),
    }
}

/// Bounds every read and write on the socket, so a hung QEMU fails the step instead of blocking it.
fn set_timeouts(stream: &UnixStream, timeout: Duration) -> std::io::Result<()> {
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))
}

/// How to start QEMU.
#[derive(Clone, Debug)]
pub struct QemuConfig {
    /// The `qemu-system-arm` program.
    pub binary: PathBuf,
    /// Connection attempts, 10 ms apart, while QEMU opens its socket.
    pub connect_attempts: u32,
    /// The read and write timeout of the connection: QEMU hung, or stopped reading.
    pub timeout: Duration,
}

impl Default for QemuConfig {
    /// `qemu-system-arm` from PATH, 500 attempts, 30 s.
    fn default() -> Self {
        Self {
            binary: PathBuf::from("qemu-system-arm"),
            connect_attempts: 500,
            timeout: Duration::from_secs(30),
        }
    }
}

/// The QEMU oracle: the process and its session.
#[derive(Debug)]
pub struct Qemu {
    session: Session,
    child: Child,
}

impl Qemu {
    /// Starts QEMU halted, its gdbstub on an abstract socket of its own, and connects.
    ///
    /// # Errors
    /// QEMU doesn't start, exits early, or doesn't open its socket in time; or the session's first packets fail.
    pub fn spawn(config: &QemuConfig) -> Result<Self, OracleError> {
        static INSTANCE: AtomicU32 = AtomicU32::new(0);
        let n = INSTANCE.fetch_add(1, Ordering::Relaxed);
        let name = format!("sim-vectors-qemu-{}-{n}", std::process::id());
        let mut child = Command::new(&config.binary)
            .args([
                "-M",
                "mps2-an505",
                "-display",
                "none",
                "-serial",
                "null",
                "-monitor",
                "none",
                "-S",
                "-gdb",
            ])
            .arg(format!("unix:{name},server=on,wait=off,abstract=on"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| OracleError::Io(format!("{}: {e}", config.binary.display())))?;
        match connect(&mut child, &name, config) {
            Ok(session) => Ok(Self { session, child }),
            Err(e) => {
                stop(&mut child);
                Err(e)
            }
        }
    }
}

/// Connects to the socket `name` of `child` once it's open, and takes the session over.
fn connect(child: &mut Child, name: &str, config: &QemuConfig) -> Result<Session, OracleError> {
    let addr = SocketAddr::from_abstract_name(name.as_bytes())?;
    for _ in 0..config.connect_attempts {
        if let Ok(stream) = UnixStream::connect_addr(&addr) {
            set_timeouts(&stream, config.timeout)?;
            return Session::new(stream);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(OracleError::Io(format!("qemu exited early ({status})")));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(OracleError::Io(format!(
        "qemu did not open its socket {name}"
    )))
}

/// Ends `child`, which this oracle started, and waits for it.
fn stop(child: &mut Child) {
    // An error here means the process has ended already.
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for Qemu {
    fn drop(&mut self) {
        stop(&mut self.child);
    }
}

impl Oracle for Qemu {
    fn name(&self) -> &'static str {
        "qemu"
    }

    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        self.session.step(initial, insn)
    }
}

#[cfg(test)]
mod tests;
