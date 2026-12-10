//! The runner on the board: its load, the batches of each [`Mode`], the debugger's step of a halting run, and the
//! outcomes of the records the runner appends.

use crate::Error;
use crate::debug::{
    C_DEBUGEN, C_MASKINTS, C_STEP, DBGKEY, DHCSR, Debug, ICSR, Image, S_HALT, S_LOCKUP, S_SLEEP,
    TIMEOUT, reg,
};
use crate::wall::Deadline;
use fw_host::hardware_test::swd::Target;
use sim_vectors_format::{Block, Exception, Final, Input, Insn, Outcome, changed_runs, layout};
use std::time::Duration;
use vectors_protocol::{Body, Clock, Fault, Mode, Record, decode, header, map, msg};

/// What the host saw of a halting run: on the careful path the bytes under SP the collect's frame covers, and MSPLIM and
/// PSPLIM after the step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The first address and the 0x24 bytes from it.
    pub(crate) frame: Option<(u32, Vec<u8>)>,
    /// MSPLIM and PSPLIM after the step; none of a run the debugger didn't step.
    pub(crate) limits: Option<(u32, u32)>,
}

/// The debugger's part of a halting run besides its record: whether it reads SP and the bytes under it (the careful
/// path), and MSPLIM and PSPLIM, which it writes before the step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Step {
    /// The careful path.
    pub(crate) careful: bool,
    /// MSPLIM and PSPLIM.
    pub(crate) limits: (u32, u32),
}

/// One run's result, before it is an outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Got {
    /// The runner's record and what the host saw.
    Run(Owned, Seen),
    /// The core locked up where no handler could record it (a BKPT's masked run, the self-test).
    Lockup,
    /// The core sleeps (a WFI run without a step, no interrupt pending); the debugger ended it with a halt.
    Sleep,
    /// The run never came back: it goes to the debugger's careful path.
    Lost(String),
}

/// A record of the runner, owned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Owned {
    Final {
        frame: u32,
        mask: u32,
        values: Vec<u32>,
        bytes: Vec<u32>,
    },
    Exception(Fault),
    Lockup(Fault),
    Bkpt,
    Redo,
}

/// A batch's results, or none and the run it lost (its index and what it gave).
type Partial = (Vec<Got>, Option<(usize, Got)>);

/// The oracle's board: the debugger and the runner's image.
pub struct Board<'t, T: Target> {
    pub(crate) d: Debug<'t, T>,
    image: Image,
    /// The batches run, the resets, and the runs the debugger stepped.
    pub counts: Counts,
}

/// What a board did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Batches.
    pub batches: u64,
    /// Resets after a lost run or a lockup.
    pub resets: u64,
    /// Runs the debugger stepped.
    pub steps: u64,
}

impl<T: Target> std::fmt::Debug for Board<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Board")
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

/// The largest batch of each mode: the debugger's step is per run, the others the runner's alone.
pub(crate) const fn batch_size(mode: Mode) -> usize {
    match mode {
        Mode::Halting => 256,
        Mode::Monitor | Mode::Bkpt => 1024,
    }
}

impl<'t, T: Target> Board<'t, T> {
    /// The board behind `t` with the runner `image`: the guard first, then a halt at reset and the runner loaded.
    ///
    /// # Errors
    /// [`Error::Refused`] for a board with TZEN 1 or RDP not 0xAA; the port's and the board's errors.
    pub fn open(t: &'t mut T, image: Image) -> Result<Self, Error> {
        let mut b = Self {
            d: Debug { t },
            image,
            counts: Counts::default(),
        };
        b.d.guard()?;
        b.reset_load()?;
        Ok(b)
    }

    /// Releases the core: the flash image runs.
    ///
    /// # Errors
    /// The port's errors, or a core that doesn't run.
    pub fn release(mut self) -> Result<(), Error> {
        self.d.halt()?;
        self.d.release()
    }

    /// Halts at reset, writes the runner, and starts it: it sets the clock and halts ready.
    pub(crate) fn reset_load(&mut self) -> Result<(), Error> {
        self.counts.resets += 1;
        self.d.reset_halt()?;
        for (at, data) in self.image.segments.clone() {
            self.d.write(at, &data)?;
        }
        self.d
            .write_words(map::BATCH, &[0, 0, Clock::Mhz160 as u32, 0, 0, 0])?;
        self.d.reg_write(reg::XPSR, 1 << 24)?;
        self.d.reg_write(reg::EXTRA, 0)?;
        self.d.reg_write(reg::PC, self.image.reset_entry)?;
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN | C_MASKINTS)?;
        let Some(m) = self.wait_halt()? else {
            return Err(Error::Board(
                "the runner doesn't halt after its load".into(),
            ));
        };
        if msg::kind(m) != msg::READY {
            return Err(Error::Board(format!(
                "the runner isn't ready: DCRDR {m:#010x}"
            )));
        }
        Ok(())
    }

    /// `DCRDR` at the next halt, or none where the core doesn't halt within [`TIMEOUT`].
    fn wait_halt(&mut self) -> Result<Option<u32>, Error> {
        let t = Deadline::after(TIMEOUT);
        loop {
            let s = self.d.status()?;
            if s[0] & S_HALT != 0 {
                return Ok(Some(s[2]));
            }
            if t.passed() {
                return Ok(None);
            }
        }
    }

    /// Runs `records` on `mode` with `options` ([`vectors_protocol::BKPT_IN_HARDFAULT`]); `steps` the debugger's part of
    /// each record's halting run. One result per record, in order.
    pub(crate) fn batch(
        &mut self,
        records: &[Record],
        mode: Mode,
        options: u32,
        steps: &[Step],
    ) -> Result<Vec<Got>, Error> {
        let mut got = Vec::with_capacity(records.len());
        let mut start = 0;
        while start < records.len() {
            let end = (start + batch_size(mode)).min(records.len());
            let part = &records[start..end];
            let (done, lost) = self.one_batch(part, mode, options, &steps[start..end])?;
            let Some((at, g)) = lost else {
                got.extend(done);
                start = end;
                continue;
            };
            // The records of a batch that lost a run are lost with it: those before the run again, then on after it.
            self.reset_load()?;
            if at > 0 {
                got.extend(self.batch(&part[..at], mode, options, &steps[start..start + at])?);
            }
            got.push(g);
            start += at + 1;
        }
        Ok(got)
    }

    /// One batch of at most [`batch_size`]: its results, or none and the run it lost with what that run gave.
    fn one_batch(
        &mut self,
        records: &[Record],
        mode: Mode,
        options: u32,
        steps: &[Step],
    ) -> Result<Partial, Error> {
        self.counts.batches += 1;
        let words: Vec<u32> = records.iter().flat_map(Record::to_words).collect();
        self.d.write_words(map::INPUTS, &words)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a batch holds at most batch_size records, 1024"
        )]
        let n = records.len() as u32;
        self.d.write_words(
            map::BATCH,
            &[
                header::START,
                n,
                Clock::Mhz160 as u32,
                mode as u32 | options,
                0,
                0,
            ],
        )?;
        self.d.reg_write(reg::PC, self.image.thread_entry)?;
        self.d.reg_write(reg::XPSR, 1 << 24)?;
        if mode == Mode::Halting {
            return self.halting(records, steps);
        }
        // Halting debug off: the runner steps or escalates each run alone; the host polls the header.
        self.d.w32(DHCSR, DBGKEY)?;
        let limit = Duration::from_millis(30 + records.len() as u64);
        let t = Deadline::after(limit);
        let mut h = self.d.words(map::BATCH, 6)?;
        while h[0] != header::DONE && h[0] >> 20 != msg::ERROR && !t.passed() {
            h = self.d.words(map::BATCH, 6)?;
        }
        let status = self.d.r32(DHCSR)?;
        self.d.halt()?;
        if h[0] >> 20 == msg::ERROR {
            let diag = self.d.words(map::BATCH + 24, 10)?;
            return Err(Error::Board(format!(
                "runner error {:#010x} at record {}: ipsr cfsr hfsr mmfar bfar dfsr frame pc phase i {diag:08x?}",
                h[0], h[5]
            )));
        }
        if h[0] != header::DONE {
            let at = h[5] as usize;
            let g = if status & S_LOCKUP != 0 {
                Got::Lockup
            } else if status & S_SLEEP != 0 {
                Got::Sleep
            } else {
                Got::Lost(format!("{mode:?} run stuck, record {at}"))
            };

            return Ok((Vec::new(), Some((at, g))));
        }
        Ok((self.outcomes(records, h[4], &[])?, None))
    }

    /// The halting batch: each run at its BKPT, stepped, and collected by the NMI. A run after which the runner doesn't
    /// halt again (the core locked up, as when the NMI can't stack under `FAULTMASK`) is lost, with those before it.
    fn halting(&mut self, records: &[Record], steps: &[Step]) -> Result<Partial, Error> {
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN | C_MASKINTS)?;
        let mut seen = vec![Seen::default(); records.len()];
        let mut last = 0;
        loop {
            let Some(m) = self.wait_halt()? else {
                self.d.halt()?;
                return Ok((
                    Vec::new(),
                    Some((last, Got::Lost(format!("halting run {last} lost")))),
                ));
            };
            match msg::kind(m) {
                msg::CASE => {
                    let i = msg::arg(m) as usize;
                    last = i;
                    let r = records
                        .get(i)
                        .ok_or_else(|| Error::Board(format!("no record {i}")))?;
                    seen[i] = self.step(r, steps.get(i).copied().unwrap_or_default())?;
                }
                msg::DONE => return Ok((self.outcomes(records, msg::arg(m), &seen)?, None)),
                _ => return Err(Error::Board(format!("runner message {m:#010x}"))),
            }
        }
    }

    /// The debugger's part of a halting run, the core at the BKPT on the case's pc: the instruction, the xPSR where
    /// `ITSTATE` isn't 0, MSPLIM and PSPLIM, the step, SP and the bytes under it on the careful path, MSPLIM and PSPLIM
    /// read and set to 0, so that the NMI stacks, the NMI, the resume.
    fn step(&mut self, r: &Record, step: Step) -> Result<Seen, Error> {
        self.counts.steps += 1;
        let pc = r.regs[15];
        let bytes = r.insn.to_le_bytes();
        self.d.write(pc, &bytes[..r.size as usize])?;
        if r.xpsr & 0x0600_FC00 != 0 {
            self.d.reg_write(reg::XPSR, r.xpsr)?;
        }
        // The limits are 0 at the BKPT: after a reset, and since each step, the runner's NMI, and its fault entry clear
        // them; a case's other than 0 is written.
        if step.limits != (0, 0) {
            self.d.reg_write(reg::MSPLIM, step.limits.0)?;
            self.d.reg_write(reg::PSPLIM, step.limits.1)?;
        }
        self.d
            .w32(DHCSR, DBGKEY | C_DEBUGEN | C_STEP | C_MASKINTS)?;
        let mut seen = Seen::default();
        if step.careful {
            let sp = self.halted_read(reg::SP)?;
            if (layout::DATA + 0x24..=layout::STACK_TOP).contains(&sp) {
                let w = self.d.words(sp - 0x24, 9)?;
                seen.frame = Some((sp - 0x24, w.iter().flat_map(|x| x.to_le_bytes()).collect()));
            } else {
                // SP left the windows: the case's SP in the mailbox, the current SP into the gate's scratch.
                self.d.write_words(self.image.launch + 108, &[1, sp])?;
                self.d.reg_write(reg::SP, self.image.scratch_top)?;
            }
        }
        let msplim = self.halted_read(reg::MSPLIM)?;
        let limits = (msplim, self.halted_read(reg::PSPLIM)?);
        seen.limits = Some(limits);
        // The NMI must stack, whatever limit the case set or wrote: both 0.
        if limits != (0, 0) {
            self.d.reg_write(reg::MSPLIM, 0)?;
            self.d.reg_write(reg::PSPLIM, 0)?;
        }
        self.d.w32(ICSR, 1 << 31)?;
        self.d.w32(DHCSR, DBGKEY | C_DEBUGEN | C_MASKINTS)?;
        Ok(seen)
    }

    /// The core register `sel` after the step: an error where the core isn't halted.
    fn halted_read(&mut self, sel: u32) -> Result<u32, Error> {
        let (v, dhcsr) = self.d.reg_read(sel)?;
        if dhcsr & S_HALT == 0 {
            return Err(Error::Board(format!(
                "the step didn't halt: DHCSR {dhcsr:#010x}"
            )));
        }
        Ok(v)
    }

    /// The `n` outcome words, one result per record.
    fn outcomes(&mut self, records: &[Record], n: u32, seen: &[Seen]) -> Result<Vec<Got>, Error> {
        let words = self.d.words(map::OUT, n as usize)?;
        let mut out = vec![None; records.len()];
        for run in decode(&words) {
            let run = run.map_err(|e| Error::Board(format!("outcome records: {e:?}")))?;
            let body = match run.body {
                Body::Final {
                    frame,
                    mask,
                    values,
                    bytes,
                } => Owned::Final {
                    frame,
                    mask,
                    values: values.to_vec(),
                    bytes: bytes.to_vec(),
                },
                Body::Exception(f) => Owned::Exception(f),
                Body::Lockup(f) => Owned::Lockup(f),
                Body::Bkpt => Owned::Bkpt,
                Body::Redo => Owned::Redo,
            };
            let i = run.index as usize;
            let slot = out.get_mut(i).ok_or_else(|| {
                Error::Board(format!(
                    "an outcome record of record {i} in a batch of {}",
                    records.len()
                ))
            })?;
            *slot = Some(Got::Run(body, seen.get(i).cloned().unwrap_or_default()));
        }
        Ok(out
            .into_iter()
            .map(|g| g.unwrap_or_else(|| Got::Lost("no record".into())))
            .collect())
    }
}

/// The record of `input` with the masks `masks`.
#[must_use]
pub fn record_of(input: &Input, masks: (u32, u32)) -> Record {
    let s = input.state.with_masks(masks);
    let b = input.insn.bytes();
    Record {
        regs: s.regs,
        xpsr: s.xpsr,
        msp: s.msp,
        psp: s.psp,
        primask: s.primask,
        faultmask: s.faultmask,
        basepri: s.basepri,
        control: s.control,
        insn: b.iter().rev().fold(0, |a, x| a << 8 | u32::from(*x)),
        size: input.insn.size(),
        pattern: input.pattern,
        exclusive: s.exclusive.map(|e| (e.addr, u32::from(e.size))),
    }
}

/// The exception of a fault the runner recorded, as raised; a fault of no known kind is an error, its registers.
///
/// `CFSR` decides first; a BKPT's `HardFault` with `HFSR.DEBUGEVT` is the BKPT [DDI0553 rB.z §B13.4.1 RDVCR]. `DFSR`
/// reads 0 there, its update on the escalation IMPLEMENTATION DEFINED [DDI0553 rB.z §B13.4.1 p.322 RHNRV]
/// [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`, the self-test of `./x vectors record`]; an SVC escalated to a
/// `HardFault` is the SVC.
///
/// # Errors
/// The fault's registers where none of them names an exception.
pub fn classify(f: &Fault, insn: Insn) -> Result<Exception, String> {
    const UFSR: [(u32, Exception); 7] = [
        (16, Exception::UndefInstr),
        (17, Exception::InvState),
        (18, Exception::InvPc),
        (19, Exception::NoCp),
        (20, Exception::StackOverflow),
        (24, Exception::Unaligned),
        (25, Exception::DivByZero),
    ];
    let narrow = |mask: u16, value: u16| matches!(insn, Insn::Narrow(h) if h & mask == value);
    if f.ipsr == 3 && f.hfsr >> 31 == 1 && narrow(0xFF00, 0xBE00) {
        return Ok(Exception::Bkpt);
    }
    if f.ipsr == 11
        || (f.ipsr == 3 && f.cfsr == 0 && f.hfsr & (1 << 30) != 0 && narrow(0xFF00, 0xDF00))
    {
        return Ok(Exception::Svc);
    }
    if let Some((_, k)) = UFSR.iter().find(|(b, _)| f.cfsr >> b & 1 == 1) {
        return Ok(k.clone());
    }
    match f.cfsr {
        c if c & 0xFF00 != 0 => Ok(Exception::BusFault),
        c if c & 0xFF != 0 => Ok(Exception::MemManage),
        _ => Err(format!(
            "a fault of no known kind: ipsr={} cfsr={:#x} hfsr={:#x} dfsr={:#x} pc={:#x}",
            f.ipsr, f.cfsr, f.hfsr, f.dfsr, f.pc
        )),
    }
}

/// The outcome of `input` with `masks` from the runner's record `o` and what the host `seen`: MSPLIM and PSPLIM the
/// debugger read after its step, else the input's, which a run it didn't step leaves.
///
/// # Errors
/// A fault of no known kind, a redo (the caller runs it again), or a completion with fewer values than its mask names.
pub(crate) fn outcome(
    input: &Input,
    masks: (u32, u32),
    o: &Owned,
    seen: &Seen,
) -> Result<Outcome, String> {
    let state = input.filled(masks);
    let (frame, mask, values, bytes) = match o {
        Owned::Exception(f) => return Ok(Outcome::Exception(classify(f, input.insn)?)),
        Owned::Lockup(_) => return Ok(Outcome::Exception(Exception::Lockup)),
        Owned::Bkpt => return Ok(Outcome::Exception(Exception::Bkpt)),
        Owned::Redo => return Err("a redo, not an outcome".into()),
        Owned::Final {
            frame,
            mask,
            values,
            bytes,
        } => (*frame, *mask, values, bytes),
    };
    let mut v = vectors_protocol::Values::of(&record_of(input, masks)).0;
    let mut it = values.iter();
    for (n, x) in v.iter_mut().enumerate() {
        if mask >> n & 1 == 1 {
            *x = *it
                .next()
                .ok_or("a completion with fewer values than its mask names")?;
        }
    }
    let mut after: Vec<Block> = state.mem.clone();
    apply_writes(&mut after, bytes, seen, frame);
    let extra = v[19];
    let (msplim, psplim) = seen.limits.unwrap_or((state.msplim, state.psplim));
    let mut regs = [0; 16];
    regs.copy_from_slice(&v[..16]);
    Ok(Outcome::Final(Box::new(Final {
        regs,
        xpsr: v[16],
        msp: v[17],
        psp: v[18],
        primask: extra >> 8 & 1,
        faultmask: extra >> 16 & 1,
        basepri: extra >> 24,
        control: extra & 3,
        msplim,
        psplim,
        writes: changed_runs(&state.mem, &after),
    })))
}

/// The runner's changed bytes (`(address - 0x2000_0000) << 8 | byte`) into `after`, then the bytes under SP the host
/// read where the collect's frame at `frame` covered them.
fn apply_writes(after: &mut [Block], bytes: &[u32], seen: &Seen, frame: u32) {
    let mut put = |a: u32, byte: u8| {
        for b in after.iter_mut().filter(|b| b.contains(a, 1)) {
            b.data[(a - b.addr) as usize] = byte;
        }
    };
    for w in bytes {
        put(0x2000_0000 + (w >> 8), w.to_le_bytes()[0]);
    }
    let Some((lo, under)) = &seen.frame else {
        return;
    };
    let covered = frame..frame.wrapping_add(0x20);
    for (a, byte) in (*lo..)
        .zip(under)
        .filter(|(a, _)| frame != 0 && covered.contains(a))
    {
        put(a, *byte);
    }
}
