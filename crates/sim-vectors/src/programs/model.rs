//! The programs of exceptions as lists of steps, each of which gives a program's text and, run on [`Core`], its claim.
//!
//! The core follows the manual's rule for the execution priority and for the pending exception of the highest priority
//! [DDI0553 rB.z §B3.13 p.93-95, §E2.1.128 p.1978-1979], and for waking [§B2.1 p.63-64].

use super::case::{Claimed, text};
use super::claim::Word::{self, InHandler, InThread, Is};
use crate::format::programs::End;

/// The exception numbers.
const SVCALL: u32 = 11;
pub(super) const PENDSV: u32 = 14;
pub(super) const SYSTICK: u32 = 15;
/// Three interrupts in the second word of their registers.
pub(super) const BELOW: u32 = 16 + 39;
pub(super) const FIRST: u32 = 16 + 40;
pub(super) const ABOVE: u32 = 16 + 41;

/// What holds exceptions off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mask {
    /// Nothing.
    None,
    /// PRIMASK.
    Primask,
    /// FAULTMASK.
    Faultmask,
    /// BASEPRI at this priority; 0 masks nothing.
    Basepri(u8),
    /// PRIMASK with BASEPRI.
    PrimaskBasepri(u8),
    /// FAULTMASK with BASEPRI.
    FaultmaskBasepri(u8),
}

impl Mask {
    /// The values of PRIMASK, FAULTMASK, and BASEPRI.
    const fn registers(self) -> [u8; 3] {
        match self {
            Self::None => [0, 0, 0],
            Self::Primask => [1, 0, 0],
            Self::Faultmask => [0, 1, 0],
            Self::Basepri(p) => [0, 0, p],
            Self::PrimaskBasepri(p) => [1, 0, p],
            Self::FaultmaskBasepri(p) => [0, 1, p],
        }
    }

    /// The priority that it boosts execution to, the highest of its registers'; 256 of none [DDI0553 rB.z §E2.1.128
    /// p.1978].
    fn boost(self) -> i32 {
        let [primask, faultmask, basepri] = self.registers();
        // #[gamma::skip(collection.reverse_array, reason = "the least of them is taken")]
        let boosts = [
            (primask != 0).then_some(0),
            (faultmask != 0).then_some(
                // #[gamma::skip(expr.decrement, reason = "a priority is 0 or more, so -2, -1, and 0 hold the same exceptions off")]
                // #[gamma::skip(expr.increment, reason = "a priority is 0 or more, so -2, -1, and 0 hold the same exceptions off")]
                // #[gamma::skip(literal.int_decrement, reason = "a priority is 0 or more, so -2, -1, and 0 hold the same exceptions off")]
                // #[gamma::skip(literal.int_increment, reason = "a priority is 0 or more, so -2, -1, and 0 hold the same exceptions off")]
                -1,
            ),
            (basepri != 0).then_some(basepri.into()),
        ];
        // #[gamma::skip(literal.int_increment, reason = "a priority is 255 at most")]
        boosts.into_iter().flatten().min().unwrap_or(256)
    }

    /// The mask as if PRIMASK were 0, which WFI takes [§B2.1 RHRMJ p.64].
    const fn without_primask(self) -> Self {
        match self {
            Self::Primask => Self::None,
            Self::PrimaskBasepri(p) => Self::Basepri(p),
            other => other,
        }
    }

    /// The mask behind an exception's return, which sets FAULTMASK to 0 and keeps the others [§B3.32 RSKBJ p.145].
    const fn returned(self) -> Self {
        match self {
            Self::Faultmask => Self::None,
            Self::FaultmaskBasepri(p) => Self::Basepri(p),
            other => other,
        }
    }

    /// The lines that set it.
    fn set(self) -> Vec<String> {
        let [primask, faultmask, _] = self.registers();
        let mut lines = Vec::new();
        lines.extend((primask != 0).then(|| "cpsid i".into()));
        lines.extend((faultmask != 0).then(|| "cpsid f".into()));
        lines.extend(self.basepri().map(|p| format!("SPECIAL basepri, {p:#X}")));
        lines
    }

    /// The lines that lift it.
    fn lift(self) -> Vec<String> {
        let [primask, faultmask, _] = self.registers();
        let mut lines = Vec::new();
        lines.extend((primask != 0).then(|| "UNMASK i".into()));
        lines.extend((faultmask != 0).then(|| "UNMASK f".into()));
        lines.extend(self.basepri().map(|_| "SPECIAL basepri, 0".into()));
        lines
    }

    /// The BASEPRI that it writes.
    const fn basepri(self) -> Option<u8> {
        match self {
            Self::Basepri(p) | Self::PrimaskBasepri(p) | Self::FaultmaskBasepri(p) => Some(p),
            _ => None,
        }
    }
}

/// An exception that a program pends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Exception {
    /// Its number.
    pub(super) number: u32,
    /// Its priority.
    pub(super) priority: u8,
    /// Whether it is enabled: `PendSV` and `SysTick`'s always.
    pub(super) enabled: bool,
}

/// A step of a program.
#[derive(Clone, Debug)]
pub(super) enum Step {
    /// These exceptions' priorities.
    Priorities(Vec<Exception>),
    /// A mark.
    Mark(u32),
    /// `ICSR` into the log.
    Icsr,
    /// PRIMASK, FAULTMASK, and BASEPRI into the log.
    Masks,
    /// A mask set.
    Set(Mask),
    /// The mask lifted.
    Lift(Mask),
    /// These pended by one store to each register that they need.
    Pend(Vec<Exception>),
    /// The event register cleared.
    ClearEvent,
    /// WFI.
    Wfi,
    /// WFE.
    Wfe,
}

impl Step {
    /// Its lines; none of no mask.
    fn lines(&self) -> Vec<String> {
        match self {
            Self::Priorities(all) => stores(priorities(all)),
            Self::Mark(n) => vec![format!("MARK {n:#X}")],
            Self::Icsr => vec!["LOGREG ICSR".into()],
            Self::Masks => {
                let names = ["primask", "faultmask", "basepri"].into_iter();
                let lines = names.flat_map(|name| [format!("mrs r0, {name}"), "LOG r0".into()]);
                lines.collect()
            }
            Self::Set(mask) => mask.set(),
            Self::Lift(mask) => mask.lift(),
            Self::Pend(all) => stores(pends(all)),
            Self::ClearEvent => vec!["CLEAR_EVENT".into()],
            Self::Wfi => vec!["wfi".into()],
            Self::Wfe => vec!["wfe".into()],
        }
    }
}

/// The words that a program stores, each to a register's name.
type Stores = Vec<(String, u32)>;

/// Adds the bits of `word` to those that `stores` has for `name`.
fn add(stores: &mut Stores, name: String, word: u32) {
    match stores.iter_mut().find(|(n, _)| *n == name) {
        Some((_, all)) => *all |= word,
        None => stores.push((name, word)),
    }
}

/// The words of the priorities of `exceptions`.
fn priorities(exceptions: &[Exception]) -> Stores {
    let mut words = Stores::new();
    for e in exceptions {
        let priority = u32::from(e.priority);
        match e.number.checked_sub(16) {
            Some(n) => add(
                &mut words,
                format!("NVIC_IPR{}", n / 4),
                priority << (8 * (n % 4)),
            ),
            None => add(
                &mut words,
                "SHPR3".into(),
                priority << (8 * (e.number - 12)),
            ),
        }
    }
    words
}

/// The words that pend `exceptions`.
fn pends(exceptions: &[Exception]) -> Stores {
    let mut words = Stores::new();
    for e in exceptions {
        // #[gamma::skip(relational.lt_to_le, reason = "no program has interrupt 0, exception 16: the interrupts are those of the registers' second word")]
        // #[gamma::skip(literal.int_increment, reason = "no program has interrupt 0, exception 16: the interrupts are those of the registers' second word")]
        let register = if e.number < 16 { "ICSR" } else { "NVIC_ISPR1" };
        add(&mut words, register.into(), pend_bit(e.number));
    }
    words
}

/// The lines of `stores`; a word that `STORE` doesn't take, a number from `0xE000_0000` on, by `WRITE`.
fn stores(stores: Stores) -> Vec<String> {
    let line = |(name, word)| {
        // #[gamma::skip(literal.int_decrement, reason = "no program stores 0xDFFF_FFFF")]
        if word < 0xE000_0000 {
            format!("STORE {name}, {word:#X}")
        } else {
            format!("WRITE str.w, {name}, 0, {word:#X}")
        }
    };
    stores.into_iter().map(line).collect()
}

/// The bit that pends the exception `n`: `ICSR`'s, or its register's of the NVIC.
const fn pend_bit(n: u32) -> u32 {
    match n {
        PENDSV => 1 << 28,
        SYSTICK => 1 << 26,
        _ => 1 << ((n + 16) % 32),
    }
}

/// The mark of the entry of the handler of exception `n`.
const fn handler_mark(n: u32) -> u32 {
    0x100 + n
}

/// The mark in that handler behind its step `at`, from 0.
const fn step_mark(at: usize, n: u32) -> u32 {
    // A handler has a few steps, whose marks stay apart from the entries'.
    let base = [0x300, 0x400, 0x500, 0x600];
    base[at % base.len()] + n
}

/// A core by the manual's rules, as far as a program of steps reaches them.
#[derive(Debug)]
struct Core<'r> {
    /// The program.
    run: &'r Run,
    /// The active exceptions, each with its priority, the running one last.
    active: Vec<(u32, u8)>,
    /// The mask set.
    mask: Mask,
    /// What pends.
    pending: Vec<Exception>,
    /// The event register.
    event: bool,
    /// The log.
    log: Vec<Word>,
}

impl Core<'_> {
    /// The pending and enabled exception of the lowest priority value, then of the lowest number.
    fn highest(&self) -> Option<Exception> {
        let enabled = self.pending.iter().filter(|e| e.enabled);
        enabled.min_by_key(|e| (e.priority, e.number)).copied()
    }

    /// The exception that preempts under `mask`: only one of a lower priority value than the execution's does, the
    /// lowest of the active exceptions' and the boost.
    fn due(&self, mask: Mask) -> Option<Exception> {
        let active = self.active.iter().map(|(_, priority)| i32::from(*priority));
        let execution = active.fold(mask.boost(), i32::min);
        self.highest().filter(|e| i32::from(e.priority) < execution)
    }

    /// `ICSR`.
    fn icsr(&self) -> Word {
        let bit = |e: &Exception| {
            if e.number < 16 {
                pend_bit(e.number)
            } else {
                1 << 22
            }
        };
        let pended = self.pending.iter().fold(0, |all, e| all | bit(e));
        // VECTPENDING says which is pending and enabled, whatever masks it [§D1.2.126 p.1679].
        let word = pended | self.highest().map_or(0, |e| e.number << 12);
        // RETTOBASE where one exception alone is active.
        let base = u32::from(self.active.len() == 1) << 11;
        match self.active.last() {
            Some((n, _)) => InHandler(word | base | n),
            None => InThread(word),
        }
    }

    /// Runs the handler of each exception that is due, one after another, and in it those that it pends.
    fn settle(&mut self) {
        while let Some(e) = self.due(self.mask) {
            self.pending.retain(|p| p.number != e.number);
            self.active.push((e.number, e.priority));
            self.log.extend([Is(handler_mark(e.number)), self.icsr()]);
            if self.run.frames {
                self.log.extend(self.frame());
            }
            for (at, step) in self.run.steps_of(e.number).iter().enumerate() {
                self.step(step);
                self.log.extend([Is(step_mark(at, e.number)), self.icsr()]);
            }
            self.active.pop();
            self.mask = self.mask.returned();
            // The entry and the return set the event register [§B2.1 RBPBR p.63].
            self.event = true;
        }
    }

    /// `EXC_RETURN` and the main stack pointer in the handler that runs: from Handler mode where another is active,
    /// and a frame of 8 words for each [§D1.2.96 p.1628-1629, §B3.19 p.107]; a tail chain adds none [§B3.26 RFKXX
    /// p.127].
    fn frame(&self) -> [Word; 2] {
        let depth = self.active.len();
        let lr = if depth > 1 { 0xFFFF_FFB0 } else { 0xFFFF_FFB8 };
        let frames = (0..depth).fold(0x2001_D000, |sp, _| sp - 0x20);
        [Is(lr), Is(frames)]
    }

    /// Gives each of `all`, active or pending, its priority: the execution priority follows the registers
    /// (`RawExecutionPriority` [§E2.1.340 p.2063-2064]).
    fn reprioritize(&mut self, all: &[Exception]) {
        for e in all {
            let active = self.active.iter_mut().filter(|(n, _)| *n == e.number);
            active.for_each(|(_, priority)| *priority = e.priority);
            let pending = self.pending.iter_mut().filter(|p| p.number == e.number);
            pending.for_each(|p| p.priority = e.priority);
        }
    }

    /// Runs `step`; false where the core sleeps for good.
    fn step(&mut self, step: &Step) -> bool {
        match step {
            Step::Priorities(all) => self.reprioritize(all),
            Step::Mark(n) => self.log.push(Is(*n)),
            Step::Icsr => self.log.push(self.icsr()),
            Step::Masks => {
                let registers = self.mask.registers();
                self.log.extend(registers.map(|v| Is(v.into())));
            }
            Step::Set(mask) => self.mask = *mask,
            Step::Lift(_) => self.mask = Mask::None,
            Step::Pend(all) => self.pending.extend(all),
            Step::ClearEvent => self.event = false,
            // Every mask but PRIMASK counts for WFI [§B2.1 RHRMJ p.64].
            Step::Wfi => return self.due(self.mask.without_primask()).is_some(),
            // Every mask counts for WFE [§B2.1 RNNDK p.63], and what is due under it has run.
            Step::Wfe => return std::mem::take(&mut self.event),
        }
        self.settle();
        true
    }
}

/// A program.
#[derive(Clone, Debug)]
pub(super) struct Run {
    /// Its exceptions, each with a handler.
    pub(super) exceptions: Vec<Exception>,
    /// `SVCall`'s priority where the steps run in its handler.
    pub(super) handler: Option<u8>,
    /// What it does.
    pub(super) steps: Vec<Step>,
    /// The steps of a handler, by its exception's number; a mark and `ICSR` follow each.
    pub(super) nested: Vec<(u32, Vec<Step>)>,
    /// Whether each handler logs `EXC_RETURN` and its stack pointer.
    pub(super) frames: bool,
}

impl Run {
    /// The steps of the handler of exception `n`.
    fn steps_of(&self, n: u32) -> &[Step] {
        let steps = self.nested.iter().find(|(number, _)| *number == n);
        steps.map_or(&[], |(_, steps)| steps)
    }

    /// The claim.
    pub(super) fn claim(&self) -> Claimed {
        let mut core = Core {
            run: self,
            active: self.handler.map(|p| (SVCALL, p)).into_iter().collect(),
            mask: Mask::None,
            pending: Vec::new(),
            event: false,
            log: vec![Is(1)],
        };
        if !self.steps.iter().all(|s| core.step(s)) {
            return Claimed::Log(End::Sleep, core.log.into(), None);
        }
        // SVCall's return tail-chains what waited for it.
        core.active.clear();
        core.settle();
        core.log.extend([Is(0xF), core.icsr()]);
        Claimed::log(core.log, None)
    }

    /// The stores of the priorities and the enables.
    fn setup(&self) -> Vec<String> {
        let mut words = priorities(&self.exceptions);
        if let Some(priority) = self.handler {
            add(&mut words, "SHPR2".into(), u32::from(priority) << 24);
        }
        let enabled = self
            .exceptions
            .iter()
            // #[gamma::skip(relational.ge_to_gt, reason = "no program has interrupt 0, exception 16")]
            // #[gamma::skip(literal.int_increment, reason = "no program has interrupt 0, exception 16")]
            .filter(|e| e.enabled && e.number >= 16);
        for e in enabled {
            add(&mut words, "NVIC_ISER1".into(), pend_bit(e.number));
        }
        stores(words)
    }

    /// The handler of `e`.
    fn handler(&self, e: Exception) -> Vec<String> {
        let name = match e.number {
            PENDSV => "pendsv".into(),
            SYSTICK => "systick".into(),
            n => format!("irq{}", n - 16),
        };
        let mut lines = vec![
            format!("HANDLER h_{name}"),
            format!("MARK {:#X}", handler_mark(e.number)),
            "LOGREG ICSR".into(),
        ];
        if self.frames {
            lines.extend(["LOG lr", "mrs r2, msp", "LOG r2"].map(String::from));
        }
        for (at, step) in self.steps_of(e.number).iter().enumerate() {
            lines.extend(step.lines());
            lines.push(format!("MARK {:#X}", step_mark(at, e.number)));
            lines.push("LOGREG ICSR".into());
        }
        lines.push("bx lr".into());
        lines
    }

    /// The text, `about` its first line.
    pub(super) fn text(&self, about: &str) -> String {
        let steps: Vec<String> = self.steps.iter().flat_map(Step::lines).collect();
        let mut lines = Vec::new();
        // The rule of a program with a WFE; the steps clear the event of SVCall's entry too.
        let waits = self.steps.iter().any(|s| matches!(s, Step::Wfe));
        lines.extend(waits.then(|| "CLEAR_EVENT".to_owned()));
        lines.extend(self.setup());
        lines.push("MARK 0x1".into());
        let end = ["MARK 0xF", "LOGREG ICSR", "END 0"].map(String::from);
        if self.handler.is_some() {
            lines.push("svc #0".into());
            lines.extend(end);
            lines.push("HANDLER h_svcall".into());
            lines.extend(steps);
            lines.push("bx lr".into());
        } else {
            lines.extend(steps);
            lines.extend(end);
        }
        lines.extend(self.exceptions.iter().flat_map(|e| self.handler(*e)));
        let writes = lines.iter().any(|l| l.starts_with("WRITE"));
        let shared = if writes { "accesses.inc" } else { "common.inc" };
        text(about, shared, &lines)
    }
}
