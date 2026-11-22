//! QEMU 11 oracle: `qemu-system-arm -M mps2-an505` (Cortex-M33) driven through its gdbstub.
//!
//! Why the gdbstub and not a bare-metal stub + semihosting: the debugger sets every register (including
//! xPSR with ITSTATE) and memory directly and single-steps exactly one instruction, so no guest code has to
//! load state, no register is clobbered and nothing in the stub can mask a fault. Faults are detected by
//! the exception entry (IPSR != 0 after the step) and classified from CFSR/HFSR/SFSR; the machine is then
//! reset (`monitor system_reset`, RAM is preserved) to leave Handler mode.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::gdb_regs::RegNumbers;
use super::oracle::{InstrOracle, OracleError, layout, msr_setup, prelude_insn};
use super::rsp::{Rsp, Transport};
use super::state::{
    Context, CpuSnapshot, Exception, FinalState, FpState, MemBlock, Outcome, XPSR_T, changed_runs,
};
use super::vector::insn_hex;

/// GDB register number of xPSR in QEMU's M-profile target description.
const XPSR_REG: u32 = 25;
const CFSR: u32 = 0xE000_ED28;
const HFSR: u32 = 0xE000_ED2C;
const SFSR: u32 = 0xE000_EDE4;
const CPACR: u32 = 0xE000_ED88;
const FPDSCR: u32 = 0xE000_EF3C;
/// Number of double-word registers D0-D15 (S0-S31) of the Cortex-M33 FPU.
const D_REGS: u32 = 16;

/// The GDB register numbers of D0-D15 and FPSCR in the target description.
struct FpNumbers {
    d: Vec<u32>,
    fpscr: u32,
}
/// Register reads after `system_reset` before giving up on the reset becoming visible (a count, not a
/// wall-clock bound, so the verdict does not depend on host load).
const RESET_POLLS: usize = 1000;
/// Prelude steps tried while QEMU answers them without executing the instruction (count, like `RESET_POLLS`).
const STEP_POLLS: usize = 1000;
/// Bytes below SP that an exception entry may have written (zeroed again before the next step).
const FRAME_AREA: u32 = 0x100;

/// Oracle logic on top of a GDB connection to an M-profile target with the [`layout`] memory map.
#[derive(Debug)]
pub(crate) struct GdbSession {
    rsp: Rsp,
    dirty: Vec<(u32, usize)>,
    /// Register numbers of the target description, read when the first step needs a non-core register.
    numbers: Option<RegNumbers>,
    /// The context registers as the last step left them; `None` = unknown (the step may have changed them).
    applied: Option<Context>,
}

impl GdbSession {
    /// Takes over a fresh connection: installs the vector table and handlers, then resets the machine.
    ///
    /// # Errors
    /// Protocol or transport failures.
    pub(crate) fn new(stream: impl Transport + 'static) -> Result<Self, OracleError> {
        let mut rsp = Rsp::new(stream);
        rsp.command("?")?;
        let mut table = Vec::with_capacity(4 * 64);
        for i in 0..64u32 {
            let entry = if i == 0 {
                layout::STACK_TOP
            } else {
                (layout::HANDLERS + 4 * i) | 1
            };
            table.extend(entry.to_le_bytes());
        }
        rsp.write_mem(layout::VECTOR_TABLE, &table)?;
        rsp.write_mem(layout::HANDLERS, &[0xFE, 0xE7].repeat(128))?;
        let mut session = Self {
            rsp,
            dirty: Vec::new(),
            numbers: None,
            applied: None,
        };
        session.reset()?;
        Ok(session)
    }

    /// Resets the machine and waits until the reset is visible: `system_reset` is acknowledged before QEMU
    /// has applied it, and a step issued in between races it (the stop reply then arrives without the
    /// instruction having run). Reset state is SP = initial stack, PC = the reset handler, IPSR = 0.
    fn reset(&mut self) -> Result<(), OracleError> {
        self.rsp.monitor("system_reset")?;
        for _ in 0..RESET_POLLS {
            let regs = self.rsp.read_regs(17)?;
            if regs[13] == layout::STACK_TOP
                && regs[15] & !1 == layout::HANDLERS + 4
                && regs[16].trailing_zeros() >= 9
            {
                self.applied = Some(Context::RESET);
                return Ok(());
            }
        }
        Err(OracleError::Protocol(format!(
            "system_reset not observable after {RESET_POLLS} register reads"
        )))
    }

    /// Writes the initial state of one step (memory, instruction, context, monitor, registers) and returns
    /// the context that is now applied.
    fn load(
        &mut self,
        init: &CpuSnapshot,
        insn: &[u8],
        fp_numbers: Option<&FpNumbers>,
    ) -> Result<Context, OracleError> {
        for (addr, len) in std::mem::take(&mut self.dirty) {
            self.rsp.write_mem(addr, &vec![0; len])?;
        }
        for block in &init.mem {
            self.rsp.write_mem(block.addr, &block.data)?;
            self.dirty.push((block.addr, block.data.len()));
        }
        let pc = init.regs[15];
        self.rsp.write_mem(pc, insn)?;
        self.dirty.push((pc, insn.len()));
        let context = init.context();
        if self.applied != Some(context) {
            self.applied = None;
            self.apply_context(&context)?;
        }
        let monitor = init.exclusive.map_or(0, |e| e.addr);
        self.prelude(
            "exclusive-monitor",
            prelude_insn(init.exclusive),
            monitor,
            || format!("insn {}, exclusive {:?}", insn_hex(insn), init.exclusive),
        )?;
        for (n, value) in (0u32..).zip(init.regs) {
            self.rsp.set_reg(n, value)?;
        }
        self.rsp.set_reg(XPSR_REG, init.xpsr)?;
        if let (Some(fp), Some(numbers)) = (&init.fp, fp_numbers) {
            self.write_fp(fp, numbers)?;
        }
        Ok(context)
    }

    /// Single-steps `insn` from `init` (see [`InstrOracle::step`]).
    ///
    /// # Errors
    /// Protocol or transport failures.
    pub(crate) fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
        let fp_numbers = init.fp.as_ref().map(|_| self.fp_numbers()).transpose()?;
        let context = self.load(init, insn, fp_numbers.as_ref())?;
        self.rsp.step()?;
        // an FP instruction can change CONTROL.FPCA; the reset context is never changed by one (CPACR = 0)
        self.applied = (context == Context::RESET).then_some(context);
        let regs = self.rsp.read_regs(17)?;
        let xpsr = regs[16];
        let ipsr = xpsr & 0x1FF;
        if ipsr != 0 {
            let kind = classify(
                ipsr,
                self.rsp.read_word(CFSR)?,
                self.rsp.read_word(HFSR)?,
                self.rsp.read_word(SFSR)?,
            );
            self.reset()?;
            let sp = init.regs[13];
            self.dirty
                .push((sp.saturating_sub(FRAME_AREA), FRAME_AREA as usize));
            return Ok(Outcome::Exception(kind));
        }
        let mut after = Vec::with_capacity(init.mem.len());
        for block in &init.mem {
            after.push(MemBlock {
                addr: block.addr,
                data: self.rsp.read_mem(block.addr, block.data.len())?,
            });
        }
        let mut out = [0; 16];
        out.copy_from_slice(&regs[..16]);
        let fp = fp_numbers
            .as_ref()
            .map(|numbers| self.read_fp(numbers))
            .transpose()?;
        Ok(Outcome::Final(Box::new(FinalState {
            regs: out,
            xpsr,
            writes: changed_runs(&init.mem, &after),
            fp,
        })))
    }

    /// The GDB number of register `name`; the target description is read on the first use.
    fn number(&mut self, name: &str) -> Result<u32, OracleError> {
        let numbers = match self.numbers.take() {
            Some(numbers) => numbers,
            None => RegNumbers::read(&mut self.rsp)?,
        };
        let number = numbers.get(name);
        self.numbers = Some(numbers);
        number
    }

    /// Writes a 32-bit word of guest memory (system control space registers included).
    fn write_word(&mut self, addr: u32, value: u32) -> Result<(), OracleError> {
        self.rsp.write_mem(addr, &value.to_le_bytes())
    }

    /// Sets the context registers: CPACR and FPDSCR through the system control space (QEMU refreshes
    /// its translation flags on those writes), CONTROL.FPCA and the stack limits by `MSR` instructions. A
    /// debugger write of the GDB registers `control`, `msplim` and `psplim` takes effect in the register but
    /// not in the cached flags: FP context creation and stack-limit checks then keep the earlier setting
    /// (`specs/archive/reviews/2026-10-30-fp-p0-probes.md at 922dd838`).
    fn apply_context(&mut self, want: &Context) -> Result<(), OracleError> {
        self.write_word(CPACR, want.cpacr)?;
        self.write_word(FPDSCR, want.fpdscr)?;
        for (what, insn, value) in msr_setup(want) {
            self.prelude(what, insn, value, || format!("r0 {value:#x}"))?;
        }
        Ok(())
    }

    /// The GDB numbers of D0-D15 and FPSCR.
    fn fp_numbers(&mut self) -> Result<FpNumbers, OracleError> {
        let d = (0..D_REGS)
            .map(|n| self.number(&format!("d{n}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(FpNumbers {
            d,
            fpscr: self.number("fpscr")?,
        })
    }

    /// Writes S0-S31 (through D0-D15) and FPSCR.
    fn write_fp(&mut self, fp: &FpState, numbers: &FpNumbers) -> Result<(), OracleError> {
        let bytes: Vec<u8> = fp.s.iter().flat_map(|word| word.to_le_bytes()).collect();
        for (number, double) in numbers.d.iter().zip(bytes.chunks(8)) {
            self.rsp.set_reg_bytes(*number, double)?;
        }
        self.rsp.set_reg(numbers.fpscr, fp.fpscr)
    }

    /// Reads S0-S31 (through D0-D15) and FPSCR.
    fn read_fp(&mut self, numbers: &FpNumbers) -> Result<FpState, OracleError> {
        let mut bytes = Vec::with_capacity(128);
        for number in &numbers.d {
            bytes.extend(self.rsp.read_reg_bytes(*number, 8)?);
        }
        let mut s = [0; 32];
        for (word, chunk) in s.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*chunk);
        }
        Ok(FpState {
            s,
            fpscr: self.rsp.read_reg(numbers.fpscr)?,
        })
    }

    /// One single-step of the prelude; returns the stop reply and the PC after it.
    fn prelude_step(&mut self) -> Result<(String, u32), OracleError> {
        let stop = self.rsp.step()?;
        Ok((stop, self.rsp.read_regs(16)?[15]))
    }

    /// Runs the 4-byte setup instruction `bytes` with r0 = `r0` at [`layout::PRELUDE`]; `detail` describes
    /// the step in the error if it did not complete.
    fn prelude(
        &mut self,
        what: &str,
        bytes: [u8; 4],
        r0: u32,
        detail: impl FnOnce() -> String,
    ) -> Result<(), OracleError> {
        self.rsp.write_mem(layout::PRELUDE, &bytes)?;
        self.rsp.set_reg(0, r0)?;
        self.rsp.set_reg(15, layout::PRELUDE)?;
        self.rsp.set_reg(XPSR_REG, XPSR_T)?;
        let (mut stop, mut pc) = self.prelude_step()?;
        // the first step after a reset can be answered before it ran (PC still at the instruction); the
        // instruction has no effect then, so stepping again is exact. Bounded by a count, not by time.
        for _ in 1..STEP_POLLS {
            if pc != layout::PRELUDE {
                break;
            }
            (stop, pc) = self.prelude_step()?;
        }
        if pc == layout::PRELUDE + 4 {
            return Ok(());
        }
        self.reset()?;
        Err(OracleError::Protocol(format!(
            "{what} prelude stopped at {pc:#010x} (stop reply {stop:?}, {})",
            detail()
        )))
    }
}

/// Maps the exception number and fault status registers after exception entry to an [`Exception`].
#[must_use]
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
    match ipsr {
        11 => return Exception::Svc,
        12 => return Exception::Bkpt,
        _ => {}
    }
    if let Some((_, kind)) = UFSR.iter().find(|(bit, _)| cfsr & (1 << bit) != 0) {
        return kind.clone();
    }
    if cfsr & 0xFF00 != 0 {
        Exception::BusFault
    } else if cfsr & 0xFF != 0 {
        Exception::MemManage
    } else if sfsr & 0xFF != 0 || ipsr == 7 {
        Exception::SecureFault
    } else if hfsr & (1 << 31) != 0 {
        Exception::Bkpt
    } else {
        Exception::Other(format!(
            "ipsr={ipsr} cfsr={cfsr:#x} hfsr={hfsr:#x} sfsr={sfsr:#x}"
        ))
    }
}

/// How to start QEMU.
#[derive(Clone, Debug)]
pub struct QemuConfig {
    /// The `qemu-system-arm` executable.
    pub binary: PathBuf,
    /// Connection attempts (10 ms apart) while QEMU creates its gdb socket.
    pub connect_attempts: u32,
    /// Read and write timeout on the gdb connection (QEMU hung or stopped reading).
    pub timeout: Duration,
    /// Directory for the private socket directory.
    pub tmp: PathBuf,
}

impl Default for QemuConfig {
    /// `$SIM_QEMU` or `qemu-system-arm` from `PATH`.
    fn default() -> Self {
        let binary = std::env::var_os("SIM_QEMU")
            .map_or_else(|| PathBuf::from("qemu-system-arm"), PathBuf::from);
        Self {
            binary,
            connect_attempts: 500,
            timeout: Duration::from_secs(30),
            tmp: std::env::temp_dir(),
        }
    }
}

/// The QEMU oracle: owns the QEMU process and its gdb session.
#[derive(Debug)]
pub struct QemuOracle {
    session: GdbSession,
    child: Child,
    dir: PathBuf,
}

impl QemuOracle {
    /// Starts QEMU (halted, gdbstub on a private Unix socket) and connects to it.
    ///
    /// # Errors
    /// If QEMU cannot be started, exits early, or does not open its socket in time.
    pub fn spawn(config: &QemuConfig) -> Result<Self, OracleError> {
        static INSTANCE: AtomicU32 = AtomicU32::new(0);
        let n = INSTANCE.fetch_add(1, Ordering::Relaxed);
        let dir = config
            .tmp
            .join(format!("sim-l1-qemu-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let result = Self::start(config, &dir);
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let (session, child) = result?;
        Ok(Self {
            session,
            child,
            dir,
        })
    }

    fn start(config: &QemuConfig, dir: &Path) -> Result<(GdbSession, Child), OracleError> {
        let sock = dir.join("gdb.sock");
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
            .arg(format!("unix:{},server=on,wait=off", sock.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| OracleError::Io(format!("{}: {e}", config.binary.display())))?;
        let session = connect(&mut child, &sock, config);
        if session.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        session.map(|s| (s, child))
    }
}

fn connect(child: &mut Child, sock: &Path, config: &QemuConfig) -> Result<GdbSession, OracleError> {
    for _ in 0..config.connect_attempts {
        if let Ok(stream) = UnixStream::connect(sock) {
            return set_timeouts(&stream, config.timeout)
                .map_err(OracleError::from)
                .and_then(|()| GdbSession::new(stream));
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(OracleError::Io(format!("qemu exited early ({status})")));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(OracleError::Io(format!(
        "qemu did not open {}",
        sock.display()
    )))
}

/// Bounds every read and write on the gdb socket, so a hung QEMU fails the step instead of blocking it.
fn set_timeouts(stream: &UnixStream, timeout: Duration) -> std::io::Result<()> {
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|()| stream.set_write_timeout(Some(timeout)))
}

impl Drop for QemuOracle {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl InstrOracle for QemuOracle {
    fn name(&self) -> &'static str {
        "qemu"
    }

    fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
        self.session.step(init, insn)
    }
}

#[cfg(test)]
mod tests {
    use super::super::rsp::fake::{Stub, frame};
    use super::super::state::{Exclusive, FixedContext, from_hex, to_hex};
    use super::*;

    #[test]
    fn gdb_socket_gets_read_and_write_timeouts() {
        let (a, _b) = UnixStream::pair().unwrap();
        let t = Duration::from_millis(1234);
        set_timeouts(&a, t).unwrap();
        assert_eq!(
            (a.read_timeout().unwrap(), a.write_timeout().unwrap()),
            (Some(t), Some(t))
        );
    }

    #[test]
    fn classify_covers_fault_sources() {
        // (IPSR, CFSR, HFSR, SFSR) -> exception
        let cases = [
            ((11, 0, 0, 0), Exception::Svc),
            ((12, 0, 0, 0), Exception::Bkpt),
            ((3, 1 << 16, 1 << 30, 0), Exception::UndefInstr),
            ((6, 1 << 17, 0, 0), Exception::InvState),
            ((3, 1 << 18, 0, 0), Exception::InvPc),
            ((3, 1 << 19, 0, 0), Exception::NoCp),
            ((3, 1 << 20, 0, 0), Exception::StackOverflow),
            ((3, 1 << 24, 0, 0), Exception::Unaligned),
            ((3, 1 << 25, 0, 0), Exception::DivByZero),
            ((3, 0x8200, 0, 0), Exception::BusFault),
            ((3, 0x82, 0, 0), Exception::MemManage),
            ((3, 0, 0, 0x8), Exception::SecureFault),
            ((7, 0, 0, 0), Exception::SecureFault),
            ((3, 0, 1 << 31, 0), Exception::Bkpt),
        ];
        for ((ipsr, cfsr, hfsr, sfsr), want) in cases {
            assert_eq!(
                classify(ipsr, cfsr, hfsr, sfsr),
                want,
                "ipsr {ipsr} cfsr {cfsr:#x}"
            );
        }
        assert_eq!(
            classify(3, 0, 0, 0),
            Exception::Other("ipsr=3 cfsr=0x0 hfsr=0x0 sfsr=0x0".into())
        );
    }

    /// A scripted target: after a step, PC is `prelude_pc` for the prelude and PC + 2 otherwise, xPSR is
    /// `after_xpsr`, CFSR reads UNDEFINSTR and other memory reads 0x11. Packet number `cut` is not answered
    /// (connection closed). A `system_reset` takes effect only at the `reset_lag + 1`-th register read after
    /// it (earlier reads still show the stale state); then SP, PC and xPSR are the reset state.
    fn target(
        after_xpsr: u32,
        prelude_pc: u32,
        cut: usize,
        reset_lag: usize,
    ) -> impl FnMut(&str) -> String {
        let (mut pc, mut packets) = (0, 0);
        let mut stale_reads: Option<usize> = None;
        move |p: &str| {
            packets += 1;
            let reply = match p.as_bytes()[0] {
                b'P' => {
                    pc = p.strip_prefix("Pf=").map_or(pc, le_word);
                    "OK".to_string()
                }
                b's' => "T05".to_string(),
                b'q' => {
                    stale_reads = Some(reset_lag);
                    "OK".to_string()
                }
                b'g' => match stale_reads {
                    Some(0) => {
                        stale_reads = None;
                        pc = layout::HANDLERS + 4;
                        reset_regs_reply()
                    }
                    Some(n) => {
                        stale_reads = Some(n - 1);
                        regs_reply(pc, prelude_pc, after_xpsr)
                    }
                    None => regs_reply(pc, prelude_pc, after_xpsr),
                },
                b'm' if p.starts_with("me000ed28") => "00000100".to_string(),
                b'm' => {
                    "11".repeat(usize::from_str_radix(p.split(',').nth(1).unwrap(), 16).unwrap())
                }
                b'?' => "S05".to_string(),
                _ => "OK".to_string(),
            };
            if packets == cut {
                String::new()
            } else {
                frame(&reply)
            }
        }
    }

    /// A little-endian word in hex.
    fn le_word(hex: &str) -> u32 {
        let b = from_hex(hex).unwrap();
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    /// The `g` reply after a step from `pc`: r0-r12, SP, LR = 7, then the next PC (`prelude_pc` after the
    /// prelude, `pc + 2` otherwise) and `xpsr`.
    fn regs_reply(pc: u32, prelude_pc: u32, xpsr: u32) -> String {
        let next = if pc == layout::PRELUDE {
            prelude_pc
        } else {
            pc + 2
        };
        let mut regs = vec![7u32; 15];
        regs.extend([next, xpsr]);
        let bytes: Vec<u8> = regs.iter().flat_map(|r| r.to_le_bytes()).collect();
        to_hex(&bytes)
    }

    /// The `g` reply right after a reset: SP = initial stack, PC = reset handler (Thumb bit set), IPSR = 0.
    fn reset_regs_reply() -> String {
        let mut regs = vec![7u32; 15];
        regs[13] = layout::STACK_TOP;
        regs.extend([(layout::HANDLERS + 4) | 1, XPSR_T]);
        let bytes: Vec<u8> = regs.iter().flat_map(|r| r.to_le_bytes()).collect();
        to_hex(&bytes)
    }

    fn snapshot() -> CpuSnapshot {
        let mut regs = [0; 16];
        regs[13] = layout::STACK_TOP;
        regs[15] = layout::CODE;
        let mem = vec![MemBlock {
            addr: layout::DATA,
            data: vec![0, 0x11],
        }];
        CpuSnapshot {
            regs,
            xpsr: XPSR_T,
            mem,
            exclusive: Some(Exclusive {
                addr: layout::DATA,
                size: 4,
            }),
            fp: None,
            fixed: None,
        }
    }

    fn two_steps(
        after_xpsr: u32,
        prelude_pc: u32,
        cut: usize,
    ) -> Result<Vec<Outcome>, OracleError> {
        two_steps_lagged(after_xpsr, prelude_pc, cut, 0)
    }

    fn two_steps_lagged(
        after_xpsr: u32,
        prelude_pc: u32,
        cut: usize,
        reset_lag: usize,
    ) -> Result<Vec<Outcome>, OracleError> {
        let mut s = GdbSession::new(Stub::new(target(after_xpsr, prelude_pc, cut, reset_lag)))?;
        let first = s.step(&snapshot(), &[0, 0xbf])?;
        let second = s.step(&snapshot(), &[0, 0xbf])?;
        Ok(vec![first, second])
    }

    #[test]
    fn completed_steps_report_registers_and_writes() {
        let mut regs = [7; 16];
        regs[15] = layout::CODE + 2;
        let writes = vec![MemBlock {
            addr: layout::DATA,
            data: vec![0x11],
        }];
        let done = Outcome::Final(Box::new(FinalState {
            regs,
            xpsr: XPSR_T,
            writes,
            fp: None,
        }));
        assert_eq!(
            two_steps(XPSR_T, layout::PRELUDE + 4, 0),
            Ok(vec![done.clone(), done])
        );
    }

    #[test]
    fn exception_steps_classify_and_reset() {
        let undef = Outcome::Exception(Exception::UndefInstr);
        assert_eq!(
            two_steps(XPSR_T | 3, layout::PRELUDE + 4, 0),
            Ok(vec![undef.clone(), undef])
        );
    }

    fn step_with(init: &CpuSnapshot, prelude_pc: u32) -> Result<Outcome, OracleError> {
        let mut s = GdbSession::new(Stub::new(target(XPSR_T, prelude_pc, 0, 0))).unwrap();
        s.step(init, &[0, 0xbf])
    }

    /// The reply to a target description or register read of D0-D15 (GDB numbers 100..) and FPSCR (120),
    /// which read as zero, but without the register `without`; `None` for any other packet.
    fn fp_reply(packet: &str, without: &str) -> Option<String> {
        if packet.starts_with("qXfer:features:read:target.xml") {
            let regs: Vec<String> = (0..D_REGS)
                .map(|n| format!(r#"<reg name="d{n}" bitsize="64" regnum="{}"/>"#, 100 + n))
                .chain([r#"<reg name="fpscr" bitsize="32" regnum="120"/>"#.to_string()])
                .filter(|reg| !reg.contains(&format!("\"{without}\"")))
                .collect();
            return Some(frame(&format!("l<target>{}</target>", regs.concat())));
        }
        let number = packet.strip_prefix('p')?;
        let bytes = if number == "78" { 4 } else { 8 };
        Some(frame(&"00".repeat(bytes)))
    }

    /// `inner` extended by [`fp_reply`]; packet number `cut` (counting all) is not answered.
    fn with_fp_registers(
        mut inner: impl FnMut(&str) -> String + 'static,
        cut: usize,
        without: &'static str,
    ) -> impl FnMut(&str) -> String {
        let mut packets = 0;
        move |p: &str| {
            packets += 1;
            if packets == cut {
                String::new()
            } else {
                fp_reply(p, without).unwrap_or_else(|| inner(p))
            }
        }
    }

    /// A step with FP state and a context to set up, on a target without the register `without`; packet
    /// number `cut` is lost.
    fn fp_step(
        cut: usize,
        without: &'static str,
    ) -> Result<(Outcome, Option<FpState>), OracleError> {
        let init = CpuSnapshot {
            fp: Some(FpState {
                s: [0; 32],
                fpscr: 0,
            }),
            fixed: Some(FixedContext {
                msplim: Some(0x1000),
                ..FixedContext::default()
            }),
            ..snapshot()
        };
        let answer = with_fp_registers(target(XPSR_T, layout::PRELUDE + 4, 0, 0), cut, without);
        let outcome = GdbSession::new(Stub::new(answer))?.step(&init, &[0, 0xbf])?;
        Ok((outcome, init.fp))
    }

    #[test]
    fn every_lost_reply_surfaces_in_a_step_with_fp_state_and_context() {
        let closed = OracleError::Io("connection closed".into());
        let mut cut = 1;
        while fp_step(cut, "").err().as_ref() == Some(&closed) {
            cut += 1;
        }
        assert!(cut > 60, "{cut}");
        let (outcome, fp) = fp_step(cut, "").unwrap();
        assert!(matches!(outcome, Outcome::Final(done) if done.fp == fp));
    }

    #[test]
    fn a_target_without_an_fp_register_is_an_error() {
        for missing in ["d7", "fpscr"] {
            assert_eq!(
                fp_step(0, missing).unwrap_err(),
                OracleError::Protocol(format!("target has no register {missing}"))
            );
        }
    }

    #[test]
    fn a_context_setup_instruction_that_does_not_complete_is_an_error() {
        let init = CpuSnapshot {
            fixed: Some(FixedContext {
                msplim: Some(0x1000),
                ..FixedContext::default()
            }),
            ..snapshot()
        };
        assert_eq!(
            step_with(&init, 0x1234).unwrap_err(),
            OracleError::Protocol(
                "CONTROL prelude stopped at 0x00001234 (stop reply \"T05\", r0 0x0)".into()
            )
        );
    }

    #[test]
    fn fp_registers_need_a_target_description_with_them() {
        let init = CpuSnapshot {
            fp: Some(FpState {
                s: [0; 32],
                fpscr: 0,
            }),
            ..snapshot()
        };
        // the scripted target answers every qXfer request with "OK": no document
        let err = step_with(&init, layout::PRELUDE + 4).unwrap_err();
        assert!(
            err.to_string().contains("qXfer features target.xml"),
            "{err}"
        );
    }

    /// `inner`, but its first `skips` single-steps are answered with a stop reply before they ran: PC stays
    /// where it was (the race of the first step after a reset).
    fn skipping_steps(
        skips: usize,
        mut inner: impl FnMut(&str) -> String + 'static,
    ) -> impl FnMut(&str) -> String {
        let (mut left, mut unran) = (skips, false);
        move |p: &str| match p.as_bytes()[0] {
            b's' if left > 0 => {
                left -= 1;
                unran = true;
                frame("T05")
            }
            b'g' if unran => {
                unran = false;
                frame(&regs_reply(layout::PRELUDE, layout::PRELUDE, XPSR_T))
            }
            _ => inner(p),
        }
    }

    fn step_skipping(skips: usize, cut: usize) -> Result<Outcome, OracleError> {
        let answer = skipping_steps(skips, target(XPSR_T, layout::PRELUDE + 4, cut, 0));
        GdbSession::new(Stub::new(answer)).and_then(|mut s| s.step(&snapshot(), &[0, 0xbf]))
    }

    #[test]
    fn a_prelude_step_answered_before_it_ran_is_stepped_again() {
        assert!(step_skipping(STEP_POLLS - 1, 0).is_ok());
    }

    #[test]
    fn a_lost_reply_while_stepping_the_prelude_again_surfaces() {
        let closed = OracleError::Io("connection closed".into());
        let mut cut = 1;
        while step_skipping(2, cut).err().as_ref() == Some(&closed) {
            cut += 1;
        }
        assert!(cut > 10, "{cut}");
    }

    #[test]
    fn a_prelude_step_that_never_runs_is_an_error() {
        let err = step_skipping(STEP_POLLS, 0).unwrap_err().to_string();
        assert!(err.contains("prelude stopped at 0x10008000"), "{err}");
    }

    #[test]
    fn prelude_failure_is_an_error() {
        let err = two_steps(XPSR_T, 0x1234, 0).unwrap_err();
        assert_eq!(
            err,
            OracleError::Protocol(
                "exclusive-monitor prelude stopped at 0x00001234 (stop reply \"T05\", insn bf00, \
                 exclusive Some(Exclusive { addr: 270532608, size: 4 }))"
                    .into()
            )
        );
    }

    #[test]
    fn reset_barrier_waits_for_a_late_reset() {
        let done = Outcome::Exception(Exception::UndefInstr);
        let lagged = two_steps_lagged(XPSR_T | 3, layout::PRELUDE + 4, 0, RESET_POLLS - 1);
        assert_eq!(lagged, Ok(vec![done.clone(), done]));
    }

    #[test]
    fn reset_barrier_gives_up_after_the_poll_bound() {
        assert_eq!(
            two_steps_lagged(XPSR_T, layout::PRELUDE + 4, 0, RESET_POLLS).unwrap_err(),
            OracleError::Protocol("system_reset not observable after 1000 register reads".into())
        );
    }

    #[test]
    fn every_lost_reply_surfaces() {
        let closed = OracleError::Io("connection closed".into());
        for (xpsr, prelude_pc) in [
            (XPSR_T, layout::PRELUDE + 4),
            (XPSR_T | 3, layout::PRELUDE + 4),
            (XPSR_T, 0),
        ] {
            let mut cut = 1;
            while two_steps(xpsr, prelude_pc, cut).err().as_ref() == Some(&closed) {
                cut += 1;
            }
            assert!(cut > 10, "{cut}");
        }
    }
}
