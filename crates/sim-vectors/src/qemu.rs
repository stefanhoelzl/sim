//! The QEMU oracle: `qemu-system-arm -M mps2-an521` (the SSE-200, its first Cortex-M33 with the DSP extension and the
//! FPU) driven through its gdbstub, on an abstract Unix socket of its own (no file).
//!
//! The debugger writes the core registers, ITSTATE included, and memory, and steps exactly one instruction: no guest
//! code loads the state, and nothing in a stub can mask a fault. It can't write the special registers (qemu-11.1.2
//! target/arm/gdbstub.c:419-422), so the prelude sets them (`Prelude`) and the debugger reads them back. Every case
//! runs in Non-secure state: after each reset, which leaves the core Secure, the debugger writes the setup
//! ([`SETUP`]) and the prelude runs its Secure part, whose BXNS enters Non-secure state, then its Non-secure part;
//! after a case that completed privileged, the core is still Non-secure and only the Non-secure part runs. A fault
//! shows as an exception entry, IPSR not 0 after the step, and its kind comes from CFSR, HFSR, and SFSR;
//! `system_reset` (which keeps the RAM) then returns to Secure Thread mode, as it does before a step after one that
//! dropped the privilege, which no MSR can raise again.
//!
//! Before every case the session writes the case's three regions in full ([`crate::oracle::regions`]), each byte its
//! block's or zero, and the oracles' Non-secure area, which a store from a small base can reach: what the last case or
//! its exception entry wrote is gone. Every other Non-secure address a case can store to faults or reads as zero (the
//! memory protection controllers); the system control space keeps a store until the next reset.

use std::os::linux::net::SocketAddrExt as _;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::format::{Block, Exception, Final, Insn, Outcome, State, XPSR_T, changed_runs};
use crate::oracle::{Oracle, OracleError, Prelude, layout, prelude_secure, regions};
use crate::rsp::{Rsp, Transport};

/// The GDB number of xPSR in QEMU's M-profile core description.
pub(crate) const XPSR_REG: u32 = 25;
/// The Configurable Fault Status Register, the view of the debugger's security state.
pub(crate) const CFSR: u32 = 0xE000_ED28;
/// CFSR's Non-secure view from Secure state: the Non-secure UFSR and MMFSR (the Non-secure view masks BFSR while
/// AIRCR.BFHFNMINS is 0, qemu-11.1.2 hw/intc/armv7m_nvic.c:2350-2356).
pub(crate) const CFSR_NS: u32 = 0xE002_ED28;
/// The `HardFault` Status Register.
pub(crate) const HFSR: u32 = 0xE000_ED2C;
/// The `SecureFault` Status Register.
pub(crate) const SFSR: u32 = 0xE000_EDE4;
/// The words the debugger writes after each reset, Secure, so that the cases run Non-secure.
///
/// `SAU_CTRL.ALLNS` 1: with the SAU off, every address the IDAU doesn't make Secure (bit 28 clear) is Non-secure
/// [DDI0553 rB.z §D1.2.225]. `VTOR_NS`, through the SCS's Non-secure alias. The LUT word 0 (`BLK_LUT` at 0x1C,
/// `BLK_IDX` 0 at reset) of the memory protection controllers of the SRAM's four banks (qemu-11.1.2
/// hw/arm/armsse.c:1181), of SSRAM1, and of SSRAM0 (hw/arm/mps2-tz.c:938-939), whose set bits make their 1 KiB blocks
/// Non-secure; SSRAM1's only the data and stack windows' ([`layout::SSRAM1_LUT`]), and its `CTRL.SEC_RESP` 1 makes an
/// access past them a bus error (hw/misc/tz-mpc.c:385), as on Unicorn and the STM32U585, whose memory ends there.
/// `AIRCR.BFHFNMINS` stays 0, so `HardFault` and `BusFault` stay Secure.
pub(crate) const SETUP: [(u32, u32); 9] = [
    (0xE000_EDD0, 0b10),
    (0xE002_ED08, layout::VECTOR_TABLE_NS),
    (0x5008_301C, u32::MAX),
    (0x5008_401C, u32::MAX),
    (0x5008_501C, u32::MAX),
    (0x5008_601C, u32::MAX),
    (0x5800_801C, layout::SSRAM1_LUT),
    (0x5800_8000, 1 << 4),
    (0x5800_701C, layout::SSRAM0_LUT),
];
/// Register reads after `system_reset` before the reset counts as lost: a count, not a time, so the verdict doesn't
/// depend on the host's load.
pub(crate) const RESET_POLLS: usize = 1000;
/// Steps of the prelude QEMU may answer before it ran one (the first after a reset), counted like [`RESET_POLLS`].
pub(crate) const STEP_POLLS: usize = 1000;
/// The special registers the debugger reads back, by their names in the target description, in the order of
/// `State`'s fields: those of the core's security state.
pub(crate) const SPECIAL: [&str; 6] = ["msp", "psp", "primask", "faultmask", "basepri", "control"];

/// Where the core is between two steps, which decides what the next step's load runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Core {
    /// Secure after a reset, the setup written: the prelude runs both parts.
    Reset,
    /// Non-secure and privileged after a completed case: the prelude runs its Non-secure part.
    NonSecure,
    /// Non-secure and unprivileged, where no MSR takes effect: a reset first.
    Unprivileged,
}

/// The oracle's logic on a GDB connection to an M-profile target with the oracles' memory map.
#[derive(Debug)]
pub(crate) struct Session {
    rsp: Rsp,
    /// The GDB numbers of [`SPECIAL`].
    special: [u32; 6],
    core: Core,
}

/// The vector table whose handlers are at `handlers`, a word each, entry 0 the stack's top.
fn vector_table(handlers: u32) -> Vec<u8> {
    (0..64u32)
        .map(|i| match i {
            0 => layout::STACK_TOP,
            _ => (handlers + 4 * i) | 1,
        })
        .flat_map(u32::to_le_bytes)
        .collect()
}

/// The handlers, `b .` loops, a word each.
fn handlers() -> Vec<u8> {
    [0xFE, 0xE7].repeat(128)
}

/// The oracles' Non-secure area: its vector table and its handlers, the rest zero; the prelude is written over it.
pub(crate) fn non_secure_area() -> Vec<u8> {
    let mut area = vec![0; layout::NON_SECURE_SIZE as usize];
    let table = vector_table(layout::HANDLERS_NS);
    area[..table.len()].copy_from_slice(&table);
    let at = (layout::HANDLERS_NS - layout::NON_SECURE) as usize;
    let loops = handlers();
    area[at..at + loops.len()].copy_from_slice(&loops);
    area
}

/// The bytes of the region `start..end`: those of `blocks` inside it, the rest zero.
pub(crate) fn filled((start, end): (u32, u32), blocks: &[Block]) -> Vec<u8> {
    let mut data = vec![0; (end - start) as usize];
    for b in blocks {
        for (addr, byte) in (b.addr..).zip(&b.data) {
            if (start..end).contains(&addr) {
                data[(addr - start) as usize] = *byte;
            }
        }
    }
    data
}

impl Session {
    /// Takes a new connection over: reads the special registers' numbers, writes the vector tables, the handlers,
    /// and the prelude's Secure part, and resets the machine. The core is Secure and the SAU off, so every address
    /// is Secure and every block of the memory protection controllers passes it.
    pub(crate) fn new(stream: impl Transport + 'static) -> Result<Self, OracleError> {
        let mut rsp = Rsp::new(stream);
        rsp.command("?")?;
        let special = special_numbers(&mut rsp)?;
        let loops = handlers();
        rsp.write_mem(layout::VECTOR_TABLE, &vector_table(layout::HANDLERS))?;
        rsp.write_mem(layout::HANDLERS, &loops)?;
        rsp.write_mem(layout::PRELUDE_SECURE, &prelude_secure())?;
        rsp.write_mem(layout::VECTOR_TABLE_NS, &vector_table(layout::HANDLERS_NS))?;
        rsp.write_mem(layout::HANDLERS_NS, &loops)?;
        let mut session = Self {
            rsp,
            special,
            core: Core::Reset,
        };
        session.reset()?;
        Ok(session)
    }

    /// Resets the machine, waits until the reset shows, and writes the setup: QEMU acknowledges `system_reset` before
    /// it applies it, and a step in between races it. The pc at the reset handler, where no step goes, shows it.
    fn reset(&mut self) -> Result<(), OracleError> {
        self.rsp.monitor("system_reset")?;
        for _ in 0..RESET_POLLS {
            if self.rsp.read_regs(16)?[15] & !1 == layout::HANDLERS + 4 {
                return self.setup();
            }
        }
        Err(OracleError::Protocol(format!(
            "system_reset not observable after {RESET_POLLS} register reads"
        )))
    }

    /// Writes [`SETUP`] after a reset.
    fn setup(&mut self) -> Result<(), OracleError> {
        for (addr, value) in SETUP {
            self.rsp.write_mem(addr, &value.to_le_bytes())?;
        }
        self.core = Core::Reset;
        Ok(())
    }

    /// Runs `insn` from `initial` (see [`Oracle::step`]).
    pub(crate) fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        self.load(initial, insn)?;
        self.rsp.step()?;
        let regs = self.rsp.read_regs(17)?;
        let ipsr = regs[16] & 0x1FF;
        if ipsr != 0 {
            let kind = self.exception(ipsr)?;
            self.reset()?;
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
        self.core = if control & 1 == 0 {
            Core::NonSecure
        } else {
            Core::Unprivileged
        };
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

    /// The kind of the exception number `ipsr` the step entered. A fault escalates to the Secure `HardFault`, where the
    /// debugger reads both views of CFSR: a Non-secure case's UFSR and MMFSR are in the Non-secure view, BFSR and a
    /// NOCP that NSACR raises in the Secure one [DDI0553 rB.z §B3.11, RDXYK]; a reset clears both.
    fn exception(&mut self, ipsr: u32) -> Result<Exception, OracleError> {
        let cfsr = self.rsp.read_word(CFSR)? | self.rsp.read_word(CFSR_NS)?;
        Ok(classify(
            ipsr,
            cfsr,
            self.rsp.read_word(HFSR)?,
            self.rsp.read_word(SFSR)?,
        ))
    }

    /// Writes the state of a step: a reset first if the last step dropped the privilege, then the three regions in
    /// full, each byte its block's or zero, a block outside them, the instruction, the Non-secure area, the prelude,
    /// and the registers.
    fn load(&mut self, initial: &State, insn: Insn) -> Result<(), OracleError> {
        if self.core == Core::Unprivileged {
            self.reset()?;
        }
        let pc = initial.regs[15];
        let regions = regions(pc);
        let inside = |b: &&Block| {
            regions
                .iter()
                .any(|&(start, end)| b.addr >= start && b.end() <= u64::from(end))
        };
        let filled = regions.map(|(start, end)| (start, filled((start, end), &initial.mem)));
        let outside = initial.mem.iter().filter(|b| !inside(b));
        let writes = filled
            .into_iter()
            .chain(outside.map(|b| (b.addr, b.data.clone())))
            .chain([(pc, insn.bytes()), (layout::NON_SECURE, non_secure_area())]);
        for (addr, data) in writes {
            self.rsp.write_mem(addr, &data)?;
        }
        self.prelude(&Prelude::of(initial))?;
        for (n, value) in (0u32..).zip(initial.regs) {
            self.rsp.set_reg(n, value)?;
        }
        self.rsp.set_reg(XPSR_REG, initial.xpsr)
    }

    /// Runs `prelude` from its start to its end, after its Secure part if the core is [`Core::Reset`].
    fn prelude(&mut self, prelude: &Prelude) -> Result<(), OracleError> {
        self.rsp.write_mem(layout::PRELUDE, &prelude.code)?;
        for (n, value) in (0u32..).zip(prelude.regs) {
            self.rsp.set_reg(n, value)?;
        }
        if self.core == Core::Reset {
            let len = u32::try_from(prelude_secure().len()).unwrap_or(0);
            self.run(
                layout::PRELUDE_SECURE,
                layout::PRELUDE_SECURE + len,
                layout::PRELUDE,
            )?;
        }
        self.run(layout::PRELUDE, prelude.end(), prelude.end())
    }

    /// Steps from `start` while the pc is in `start..code_end` until it is at `end`. The first step after a reset may
    /// be answered before it ran (the pc where it was); such a step is taken again, at most [`STEP_POLLS`] times.
    fn run(&mut self, start: u32, code_end: u32, end: u32) -> Result<(), OracleError> {
        self.rsp.set_reg(15, start)?;
        self.rsp.set_reg(XPSR_REG, XPSR_T)?;
        let (mut pc, mut stalls, mut stop) = (start, 0, String::new());
        while pc != end && stalls < STEP_POLLS && (start..code_end).contains(&pc) {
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

/// The GDB numbers of [`SPECIAL`], from the target description (`target.xml` and the documents it includes): the
/// `regnum` of each one's `<reg>`.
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
    for element in doc.split("<reg ").skip(1) {
        let tag = element.split('>').next().unwrap_or_default();
        if let Some(number) = attr(tag, "regnum").and_then(|n| n.parse().ok()) {
            numbers.insert(attr(tag, "name").unwrap_or_default(), number);
        }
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
        let child = Command::new(&config.binary)
            .args([
                "-M",
                "mps2-an521",
                "-global",
                "sse-200.CPU0_DSP=on",
                "-global",
                "sse-200.CPU0_FPU=on",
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
        Self::of(child, &name, config)
    }

    /// The oracle of `child`, connected to its socket `name`; a `child` that can't be is stopped.
    fn of(mut child: Child, name: &str, config: &QemuConfig) -> Result<Self, OracleError> {
        match connect(&mut child, name, config) {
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
