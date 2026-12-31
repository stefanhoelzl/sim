//! The sweep of the built registers, generated from their table ([`super::registers`]).
//!
//! A program holds one register, one mode, and one kind of fault, so that its claim has `CFSR`'s exact value. Each
//! access has its own setup and is followed by a load of the word:
//!
//! ```text
//!  <register>-fields                 word stores: each field written with ones and with zeros, each set and clear bit
//!  <register>-thread, -handler       a load and a store of each width at each place; the handler is SVCall's
//!  <register>-unprivileged           the same accesses, each a BusFault
//!  <register>-misaligned-<mode>      the places that the width doesn't divide, each a UsageFault, in the three modes
//! ```
//!
//! A load reads a word whose lanes differ, and a store changes its lane, where the register can: the tests hold both.
//! The manual calls a narrow access of a word-only register UNPREDICTABLE, and a set and a clear bit in one store leave
//! the state UNKNOWN: there the claim is open, and [`Target::stored`] has what the board does, which acts on the
//! lanes and toggles.

use super::case::{Case, Claimed, Source, text};
use super::claim::{
    Faults,
    Word::{self, Code, InHandler, InThread, Is, Open},
};
use super::registers::{Field, Kind, REGISTERS, Register};
use crate::format::programs::{End, Need};

/// `ICSR`'s bits [DDI0553 rB.z §D1.2.126 p.1676-1679].
const PENDSVSET: u32 = 1 << 28;
const PENDSVCLR: u32 = 1 << 27;
const PENDSTSET: u32 = 1 << 26;
const PENDSTCLR: u32 = 1 << 25;
const ISRPENDING: u32 = 1 << 22;
const RETTOBASE: u32 = 1 << 11;
/// VECTACTIVE in `SVCall`'s handler.
const SVCALL: u32 = 0xB;
/// `SYST_CSR` with COUNTFLAG and CLKSOURCE [DDI0553 rB.z §D1.2.241 p.1854-1855].
const WRAPPED: u32 = 1 << 16 | 1 << 2;
/// `CPACR` with CP10 and CP11 1, and with both 3: they are equal, as the manual asks [DDI0553 rB.z §D1.2.14 p.1483].
const CP10_PRIVILEGED: u32 = 0b0101 << 20;
const CP10_FULL: u32 = 0b1111 << 20;

/// A word whose bytes differ, also in the 4 bits that a priority has, and another, which sets bits in each byte that
/// the first has 0, clears one that it has 1, and has another priority in each.
const SAMPLE: u32 = 0x4F3E_2D1C;
const OTHER: u32 = 0xB796_A584;

/// What R2 holds where a load faulted (`READ`).
const NOT_LOADED: u32 = 0xA5A5;
/// The mark of the handler of a fault.
const FAULTED: u32 = 3;

/// The mode of a program's accesses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Mode {
    /// Privileged, in Thread mode.
    Thread,
    /// In `SVCall`'s handler.
    Handler,
    /// Unprivileged, in Thread mode.
    Unprivileged,
}

impl Mode {
    /// The modes, each with its word in a program's name and in its first line.
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Thread, "thread", "in privileged Thread mode"),
        (Self::Handler, "handler", "in SVCall's handler"),
        (Self::Unprivileged, "unprivileged", "unprivileged"),
    ];
}

/// The width of an access and its place in the register's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    /// How many bytes.
    pub(super) bytes: u32,
    /// The first byte.
    pub(super) offset: u32,
}

/// The whole word.
const WORD: Place = Place {
    bytes: 4,
    offset: 0,
};

impl Place {
    /// Every place in a word of an access of each width, the widest first.
    pub(super) fn all() -> impl Iterator<Item = Self> {
        [4, 2, 1]
            .into_iter()
            .flat_map(|bytes| (0..4).map(move |offset| Self { bytes, offset }))
    }

    /// Whether the width divides the address.
    pub(super) const fn aligned(self) -> bool {
        self.offset.is_multiple_of(self.bytes)
    }

    /// The bits of the word that it reaches.
    pub(super) const fn lanes(self) -> u32 {
        self.ones() << (8 * self.offset)
    }

    /// The largest value of its width.
    const fn ones(self) -> u32 {
        u32::MAX >> (32 - 8 * self.bytes)
    }

    /// Its part of `word`.
    pub(super) const fn part(self, word: u32) -> u32 {
        word >> (8 * self.offset) & self.ones()
    }

    /// The suffix of its instructions.
    const fn suffix(self) -> &'static str {
        match self.bytes {
            4 => ".w",
            2 => "h.w",
            _ => "b.w",
        }
    }
}

/// An access of a program.
#[derive(Clone, Copy, Debug)]
pub(super) struct Access {
    /// Its width and place.
    pub(super) place: Place,
    /// What it stores; none of a load.
    pub(super) stored: Option<u32>,
    /// The register's state before it, which its setup makes: the word, but of `ICSR` its set bits with ISRPENDING, and
    /// of `SYST_CVR` 1 for a count that isn't 0.
    pub(super) before: u32,
}

/// A built register, of an array one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Target {
    /// Its row of the table.
    pub(super) register: &'static Register,
    /// Its number in the array.
    pub(super) index: u32,
}

impl Target {
    /// The registers of the sweep: every one of the table, of an array the first and the last.
    pub(super) fn all() -> Vec<Self> {
        let ends = |register: &'static Register| {
            let mut ends = vec![0, register.bank.count - 1];
            ends.dedup();
            ends.into_iter().map(move |index| Self { register, index })
        };
        REGISTERS.iter().flat_map(ends).collect()
    }

    /// The registers of the arrays between the first and the last, whose sweep has no program of faults.
    pub(super) fn between() -> Vec<Self> {
        let inner = |register: &'static Register| {
            let inner = 1..register.bank.count.saturating_sub(1);
            inner.map(move |index| Self { register, index })
        };
        REGISTERS.iter().flat_map(inner).collect()
    }

    /// The register `name` of the table, of an array the last.
    fn last(name: &str) -> Self {
        let mut named = Self::all();
        named.retain(|t| t.register.bank.name == name);
        named[named.len() - 1]
    }

    /// Its name, with its number in the array.
    pub(super) fn name(self) -> String {
        self.register.bank.register(self.index)
    }

    /// Whether it is `name`.
    fn is(self, name: &str) -> bool {
        self.register.bank.name == name
    }

    /// The bits of its fields of `kind`.
    pub(super) fn of(self, kind: Kind) -> u32 {
        self.register.of_kind(kind, self.index)
    }

    /// The bits that a store can change.
    pub(super) fn writable(self) -> u32 {
        // #[gamma::skip(collection.reverse_array, reason = "their bits are joined")]
        [Kind::Held, Kind::Set, Kind::Clear, Kind::Zeroed]
            .into_iter()
            .fold(0, |all, kind| all | self.of(kind))
    }

    /// The state that a load finds: one whose lanes differ, where the register can hold one.
    fn sample(self) -> u32 {
        match self.register.bank.name {
            "ICSR" => PENDSVSET | PENDSTSET,
            "SYST_CSR" => WRAPPED,
            "SYST_CVR" => 0,
            "CPACR" => CP10_PRIVILEGED,
            // DN and RMode 1.
            "FPDSCR" => 1 << 25 | 1 << 22,
            _ if self.writable() == 0 => self.register.bank.start,
            _ => SAMPLE & self.writable(),
        }
    }

    /// The state that a store finds; of `SYST_CSR` TICKINT with CLKSOURCE.
    fn resting(self) -> u32 {
        match self.register.bank.name {
            "ICSR" => 0,
            "SYST_CSR" => 0b110,
            "SYST_CVR" => 1,
            _ => self.sample(),
        }
    }

    /// What a store at `place` writes: its part of a word that changes each lane from [`Target::resting`], and ones in
    /// a lane that no store can change.
    fn value(self, place: Place) -> u32 {
        let word = match self.register.bank.name {
            "ICSR" => PENDSVSET | PENDSTSET,
            "SYST_CSR" => 0b101,
            "CPACR" => CP10_FULL,
            // ASPEN and CLRONRET; SPLIMVIOL; and MMRDY, USER, and LSPACT.
            "FPCCR" => 1 << 31 | 1 << 28 | 1 << 9 | 0b10_0011,
            // AHP, FZ, and RMode 2.
            "FPDSCR" => 1 << 26 | 1 << 24 | 1 << 23,
            _ => OTHER,
        };
        if self.writable() & place.lanes() == 0 {
            place.ones()
        } else {
            place.part(word)
        }
    }

    /// The state after a store of `value` at `place` over `state`: each field by its kind on the lanes of the store, a
    /// set and a clear bit together a toggle.
    pub(super) fn stored(self, state: u32, place: Place, value: u32) -> u32 {
        if self.of(Kind::Zeroed) != 0 {
            return 0;
        }
        let value = value << (8 * place.offset);
        let held = self.of(Kind::Held) & place.lanes();
        let (set, clear) = self.set_and_clear(value);
        let toggled = set & clear;
        (state & !held | value & held | set) & !clear | toggled & !state
    }

    /// The bits of the state that the word `value` sets and clears.
    fn set_and_clear(self, value: u32) -> (u32, u32) {
        let clear = value & self.of(Kind::Clear);
        // ICSR's clear bits each stand one below the bit that they clear.
        let clear = if self.is("ICSR") { clear << 1 } else { clear };
        (value & self.of(Kind::Set), clear)
    }

    /// The word that a load finds in `state`, `mode` that of the program.
    pub(super) fn word(self, state: u32, mode: Mode) -> u32 {
        if !self.is("ICSR") {
            return state;
        }
        // Every priority is 0, so the lowest number of the exceptions pending is VECTPENDING [§B3.13 RCQRV p.95].
        let first = [(PENDSVSET, 14), (PENDSTSET, 15), (ISRPENDING, 16 + 40)];
        let first = first.into_iter().find(|(bit, _)| state & bit != 0);
        let active = match mode {
            Mode::Handler => RETTOBASE | SVCALL,
            _ => 0,
        };
        state | first.map_or(0, |(_, n)| n << 12) | active
    }

    /// The claim of a load of the word in `state`.
    fn claimed(self, state: u32, mode: Mode) -> Word {
        let word = self.word(state, mode);
        match mode {
            _ if !self.is("ICSR") => Is(word),
            Mode::Handler => InHandler(word),
            _ => InThread(word),
        }
    }

    /// The lines that bring it to `state`.
    fn setup(self, state: u32) -> Vec<String> {
        let store = |name: &str, value| format!("WRITE str.w, {name}, 0, {value:#X}");
        let name = self.name();
        let bits = |set: &str, clear: &str| {
            let (set, clear) = (
                format!("{set}{}", self.index),
                format!("{clear}{}", self.index),
            );
            vec![store(&clear, u32::MAX), store(&set, state)]
        };
        match self.register.bank.name {
            "ICSR" => {
                let mut lines = vec![store("ICSR", PENDSVCLR | PENDSTCLR)];
                let pended = state & (PENDSVSET | PENDSTSET);
                lines.extend((pended != 0).then(|| store("ICSR", pended)));
                if state & ISRPENDING != 0 {
                    lines.extend(["NVIC_ISER1", "NVIC_ISPR1"].map(|r| store(r, 1 << 8)));
                }
                lines
            }
            "SYST_CSR" if state == WRAPPED => vec!["WRAP".into()],
            // A reload and a count of 0, from which an enabled timer never wraps [§B11.1 RTLGK p.290].
            "SYST_CSR" => vec![
                store("SYST_RVR", 0),
                store("SYST_CVR", 0),
                store(&name, state),
            ],
            "SYST_CVR" if state != 0 => vec!["HOLD_COUNT".into(), "NONZERO SYST_CVR".into()],
            "NVIC_ISER" | "NVIC_ICER" => bits("NVIC_ISER", "NVIC_ICER"),
            "NVIC_ISPR" | "NVIC_ICPR" => bits("NVIC_ISPR", "NVIC_ICPR"),
            // A constant, which it is in already.
            _ if self.writable() == 0 => Vec::new(),
            _ => vec![store(&name, state)],
        }
    }

    /// Word stores that write each field with ones and with zeros, and each set bit and each clear bit alone and
    /// together, over a state that each changes, and over one that it doesn't.
    fn fields(self) -> Vec<Access> {
        let ones = self.writable();
        // The bits that no store changes; the others start at 0, so that each field changes alone.
        let start = self.register.bank.start & !ones;
        let mut stores = match self.register.fields[0].kind {
            _ if self.is("ICSR") => vec![(0, self.of(Kind::ReadOnly))],
            Kind::Set => vec![(0, u32::MAX), (ones, 0), (self.sample(), OTHER)],
            Kind::Clear => vec![(ones, u32::MAX), (ones, 0), (self.sample(), OTHER)],
            Kind::Zeroed => vec![(1, 0), (1, u32::MAX)],
            Kind::ReadOnly => vec![(start, start | ones | self.of(Kind::ReadOnly))],
            _ => vec![(0, u32::MAX), (ones, 0)],
        };
        let fields = self.register.fields.iter();
        for held in fields.filter(|f| f.kind == Kind::Held).map(Field::mask) {
            let all = self.register.fields.iter().filter(|f| f.kind == Kind::Held);
            let others = all.fold(0, |all, f| all | f.mask()) & !held;
            stores.extend([(start, start | held), (start | ones, start | others)]);
        }
        if self.is("ICSR") {
            for (set, clear) in [(PENDSVSET, PENDSVCLR), (PENDSTSET, PENDSTCLR)] {
                stores.extend([(0, set), (set, 0), (set, clear), (0, clear)]);
                stores.extend([(0, set | clear), (set, set | clear)]);
            }
            let both = PENDSVSET | PENDSTSET;
            stores.extend([(0, both), (both, PENDSVCLR), (both, both >> 1)]);
        }
        let store = |(before, value)| Access {
            place: WORD,
            stored: Some(value),
            before,
        };
        stores.into_iter().map(store).collect()
    }

    /// A load and a store at each of the places that the width divides, or at the others; a load that faults finds the
    /// state that a store does, so that no exception is pending where one could be taken.
    fn accesses(self, aligned: bool, mode: Mode) -> Vec<Access> {
        let faults = !aligned || mode == Mode::Unprivileged;
        let loaded = if faults {
            self.resting()
        } else {
            self.sample()
        };
        let both = |place| {
            let load = Access {
                place,
                stored: None,
                before: loaded,
            };
            let store = Access {
                stored: Some(self.value(place)),
                before: self.resting(),
                ..load
            };
            [load, store]
        };
        let places = Place::all().filter(|p| p.aligned() == aligned);
        places.flat_map(both).collect()
    }
}

/// A program of the sweep.
#[derive(Clone, Debug)]
pub(super) struct Sweep {
    /// Its name in the group of the register's block.
    pub(super) name: String,
    /// What its first line says of its accesses, behind the register's name.
    about: String,
    /// The register.
    pub(super) target: Target,
    /// The accesses' mode.
    pub(super) mode: Mode,
    /// The accesses, all of them faults of one kind, or none.
    pub(super) accesses: Vec<Access>,
}

impl Sweep {
    /// The faults of its accesses: UNALIGNED, since the pseudocode checks the alignment to Device memory before the bus
    /// answers [DDI0553 rB.z §E2.1.419 p.2088]; else PRECISERR with BFARVALID [§B8.2 p.267], whose address
    /// only a single fault gives, as a second one may overwrite it [§B3.12 p.88].
    pub(super) fn faults(&self) -> Option<Faults> {
        let first = self.accesses[0].place;
        let single = self.accesses.len() == 1;
        let address = self.target.register.bank.addr + 4 * self.target.index + first.offset;
        match (first.aligned(), self.mode) {
            (false, _) => Some(Faults {
                cfsr: 1 << 24,
                bfar: None,
            }),
            (true, Mode::Unprivileged) => Some(Faults {
                cfsr: 0x8200,
                bfar: single.then_some(address),
            }),
            (true, _) => None,
        }
    }

    /// The state after `access`.
    pub(super) fn after(&self, access: &Access) -> u32 {
        match access.stored {
            _ if self.faults().is_some() => access.before,
            Some(value) => self.target.stored(access.before, access.place, value),
            // A load that returns COUNTFLAG clears it [DDI0553 rB.z §D1.2.241 p.1855].
            // #[gamma::skip(match_guard.always_true, reason = "of the states that the sweep's loads find, SYST_CSR's alone has bit 16")]
            None if self.target.is("SYST_CSR") => access.before & !(1 << 16),
            None => access.before,
        }
    }

    /// The lines of `access`: its setup, itself, and a load of the word, which is privileged again.
    fn lines(&self, access: &Access) -> Vec<String> {
        let (name, Place { offset, .. }) = (self.target.name(), access.place);
        let suffix = access.place.suffix();
        let mut lines = self.target.setup(access.before);
        let unprivileged = self.mode == Mode::Unprivileged;
        lines.extend(unprivileged.then(|| "SPECIAL control, 1".into()));
        lines.push(match access.stored {
            None => format!("READ ldr{suffix}, {name}, {offset}"),
            Some(value) => format!("WRITE str{suffix}, {name}, {offset}, {value:#X}"),
        });
        lines.extend(unprivileged.then(|| "svc #0".into()));
        lines.push(if self.counts(self.after(access)) {
            "NONZERO SYST_CVR".into()
        } else {
            format!("LOGREG {name}")
        });
        lines
    }

    /// Whether `state` is a count that isn't 0, of which a program logs no more than that.
    fn counts(&self, state: u32) -> bool {
        self.target.is("SYST_CVR") && state != 0
    }

    /// The words that `access` logs.
    fn log(&self, access: &Access) -> Vec<Word> {
        let t = self.target;
        let mut log = Vec::new();
        log.extend(self.counts(access.before).then_some(Is(1)));
        let narrow = access.place != WORD;
        let open = |word| {
            if narrow && !t.register.narrow {
                Open
            } else {
                word
            }
        };
        if self.faults().is_some() {
            log.extend([Is(FAULTED), Code]);
            log.extend(access.stored.is_none().then_some(Is(NOT_LOADED)));
            log.push(t.claimed(self.after(access), self.mode));
            return log;
        }
        let after = open(t.claimed(self.after(access), self.mode));
        match access.stored {
            None if narrow => {
                let word = t.word(access.before, self.mode);
                log.extend([open(Is(access.place.part(word))), after]);
            }
            None => log.extend([t.claimed(access.before, self.mode), after]),
            Some(value) => {
                let (set, clear) = t.set_and_clear(value);
                log.push(if set & clear == 0 { after } else { Open });
            }
        }
        log
    }

    /// The program.
    fn case(&self) -> Case {
        let mut body = Vec::new();
        // No exception that an access pends is taken; SVC, which PRIMASK would escalate, comes before it.
        let masked = self.mode != Mode::Unprivileged;
        body.extend(masked.then(|| "cpsid i".to_owned()));
        body.extend(self.accesses.iter().flat_map(|a| self.lines(a)));
        // #[gamma::skip(collection.reverse_array, reason = "either is looked for")]
        let timer = ["SYST_CSR", "SYST_CVR"].map(|n| self.target.is(n));
        let mut end = Vec::new();
        end.extend(timer.contains(&true).then(|| "STOP_TIMER".to_owned()));
        end.push("END 0".into());
        let handler = |name: &str| format!("HANDLER {name}");
        let mut lines = match self.mode {
            Mode::Thread => [body, end].concat(),
            Mode::Handler => {
                let start = vec!["svc #0".into()];
                let head = vec![handler("h_svcall")];
                [start, end, head, body, vec!["bx lr".into()]].concat()
            }
            Mode::Unprivileged => {
                let back = ["SPECIAL control, 0".into(), "bx lr".into()];
                let head = vec![handler("h_svcall")];
                [body, end, head, back.to_vec()].concat()
            }
        };
        if self.faults().is_some() {
            lines.extend(step_over());
        }
        Case {
            name: self.name.clone(),
            claim: Claimed::log(
                self.accesses.iter().flat_map(|a| self.log(a)).collect(),
                self.faults(),
            ),
            shows: self.shows(),
            source: Source::Plan(text(
                &format!("{}: {}.", self.target.name(), self.about),
                match self.target.register.block {
                    Need::Fp => "fp.inc",
                    _ => "accesses.inc",
                },
                &lines,
            )),
        }
    }

    /// The statements that it shows.
    fn shows(&self) -> Vec<&'static str> {
        let mut shows = match self.faults() {
            None => Vec::new(),
            // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
            Some(_) => vec!["RQLHB", "RXKDD"],
        };
        if self.mode == Mode::Unprivileged && self.accesses[0].place.aligned() {
            // #[gamma::skip(collection.reverse_array, reason = "the statements that a program shows are a set, whose order only `list` prints")]
            shows.extend(["RRTKK", "RNSWG"]);
        }
        if self.name.ends_with("-fields") {
            shows.extend(match self.target.register.bank.name {
                "SHPR1" | "SHPR2" | "SHPR3" => &["IQWTM", "RGGCP"][..],
                "NVIC_IPR" => &["IJQPH", "RQKFW", "RGGCP", "RQQTT", "RSGCR"],
                "NVIC_ISER" | "NVIC_ICER" => &["RXNQW", "RQQTT", "RSGCR"],
                "NVIC_ISPR" | "NVIC_ICPR" => &["ISVFP", "RQQTT", "RSGCR"],
                "ICSR" => &["ITRJJ"],
                "SYST_CVR" => &["IVHDT"],
                _ => &[],
            });
        }
        shows
    }
}

/// `HardFault`'s handler of a fault that a program steps over.
fn step_over() -> [String; 4] {
    [
        "HANDLER h_hardfault".into(),
        format!("MARK {FAULTED}"),
        "STEP_OVER".into(),
        "bx lr".into(),
    ]
}

/// The sweep of every register of `block`, a program of a single fault, and in `ICSR`'s block a sweep with an interrupt
/// pending.
pub(super) fn sweeps(block: Need) -> Vec<Sweep> {
    let targets = Target::all().into_iter();
    let targets = targets.filter(|t| t.register.block == block);
    let mut sweeps: Vec<Sweep> = targets.flat_map(of).collect();
    let between = Target::between().into_iter();
    let between = between.filter(|t| t.register.block == block).flat_map(of);
    sweeps.extend(between.filter(|s| s.faults().is_none()));
    let (register, bytes, offset, stored) = match block {
        Need::Scb => ("SHPR3", 1, 3, None),
        Need::Systick => ("SYST_RVR", 4, 0, None),
        Need::Fp => ("FPDSCR", 1, 3, None),
        _ => ("NVIC_IPR", 2, 2, Some(0xF0F0)),
    };
    let target = Target::last(register);
    sweeps.push(Sweep {
        name: "fault-address".into(),
        about: "a single fault, which alone shows BFAR".into(),
        target,
        mode: Mode::Unprivileged,
        accesses: vec![Access {
            place: Place { bytes, offset },
            stored,
            before: target.resting(),
        }],
    });
    sweeps.extend((block == Need::Scb).then(interrupted));
    sweeps
}

/// The loads of `ICSR` with interrupt 40 pending, with and without `SysTick`'s exception.
fn interrupted() -> Sweep {
    let load = |before| {
        let places = Place::all().filter(|p| p.aligned());
        places.map(move |place| Access {
            place,
            stored: None,
            before,
        })
    };
    Sweep {
        name: "icsr-interrupt".into(),
        about: "a load of each width at each place, with interrupt 40 pending".into(),
        target: Target::last("ICSR"),
        mode: Mode::Thread,
        accesses: load(ISRPENDING | PENDSTSET)
            .chain(load(ISRPENDING))
            .collect(),
    }
}

/// The programs of `target`.
fn of(target: Target) -> Vec<Sweep> {
    let program = |kind: String, about: String, mode, accesses| Sweep {
        name: format!("{}-{kind}", target.name().to_lowercase()),
        about,
        target,
        mode,
        accesses,
    };
    let names: Vec<&str> = target.register.fields.iter().map(|f| f.name).collect();
    let about = format!("word stores and loads of {}", names.join(", "));
    let mut all = vec![program(
        "fields".into(),
        about,
        Mode::Thread,
        target.fields(),
    )];
    for (aligned, prefix, places) in [
        (true, "", "each place"),
        (
            false,
            "misaligned-",
            "each place that the width doesn't divide",
        ),
    ] {
        all.extend(Mode::ALL.map(|(mode, name, words)| {
            program(
                format!("{prefix}{name}"),
                format!("a load and a store of each width at {places}, {words}"),
                mode,
                target.accesses(aligned, mode),
            )
        }));
    }
    all
}

/// The transfers of two registers, one program each: LDM, LDRD, STM, and STRD over two of SHPR1 to SHPR3, words that
/// each register reaches.
pub(super) fn transfers() -> Vec<Case> {
    let word = |name: &str, sample: u32| sample & Target::last(name).writable();
    let program = |name: &str, first: &str, second: &str, load: bool| {
        // #[gamma::skip(expr.decrement, reason = "the lowest bits, which no priority of the board holds")]
        // #[gamma::skip(expr.increment, reason = "the lowest bits, which no priority of the board holds")]
        let (a, b) = (word(first, SAMPLE), word(second, OTHER));
        let store = |name: &str, value| format!("WRITE str.w, {name}, 0, {value:#X}");
        let both = name.to_uppercase();
        let (mut lines, log) = if load {
            let lines = vec![
                store(first, a),
                store(second, b),
                format!("{both}_TWO {first}"),
            ];
            (lines, vec![Is(a), Is(b)])
        } else {
            let stored = format!("{both}_TWO {first}, {SAMPLE:#X}, {OTHER:#X}");
            let loads = [first, second].map(|r| format!("LOGREG {r}"));
            ([vec![stored], loads.to_vec()].concat(), vec![Is(a), Is(b)])
        };
        lines.push("END 0".into());
        Case {
            name: format!("two-{name}"),
            claim: Claimed::log(log, None),
            shows: vec!["IQWTM"],
            source: Source::Plan(text(
                &format!("{first} and {second} by one {both}."),
                "accesses.inc",
                &lines,
            )),
        }
    };
    vec![
        program("ldm", "SHPR1", "SHPR2", true),
        program("ldrd", "SHPR2", "SHPR3", true),
        program("stm", "SHPR2", "SHPR3", false),
        program("strd", "SHPR1", "SHPR2", false),
    ]
}

/// The eight unprivileged forms at `ICSR`, from privileged Thread mode and from `SVCall`'s handler. The claim is the
/// end alone: the outcome goes to the human first (specs/architecture/interrupts.md, "The core's own registers").
pub(super) fn unprivileged() -> Vec<Case> {
    let pended = PENDSVSET | PENDSTSET;
    let store = |value| format!("WRITE str.w, ICSR, 0, {value:#X}");
    let mut body = vec!["cpsid i".into(), store(pended)];
    for (form, offset) in [
        ("ldrt", 0),
        ("ldrht", 2),
        ("ldrsht", 2),
        ("ldrbt", 3),
        ("ldrsbt", 3),
    ] {
        body.push(format!("READ_UNPRIVILEGED {form}, ICSR, {offset}"));
    }
    for (form, bytes, offset) in [("strt", 4, 0), ("strht", 2, 2), ("strbt", 1, 3)] {
        let value = Place { bytes, offset }.part(pended);
        body.extend([
            store(pended >> 1),
            format!("WRITE_UNPRIVILEGED {form}, ICSR, {offset}, {value:#X}"),
            "LOGREG ICSR".into(),
        ]);
    }
    let end = vec!["END 0".to_owned()];
    let handler = vec!["HANDLER h_svcall".into()];
    let thread = [body.clone(), end.clone()].concat();
    let start = vec!["svc #0".into()];
    let in_svcall = [start, end, handler, body, vec!["bx lr".into()]].concat();
    let program = |name: &str, words: &str, lines: Vec<String>| Case {
        name: name.into(),
        claim: Claimed::End(End::Bkpt(0)),
        shows: Vec::new(),
        source: Source::Plan(text(
            &format!("ICSR by each unprivileged form {words}; no claim but its end."),
            "accesses.inc",
            &[lines, step_over().to_vec()].concat(),
        )),
    };
    vec![
        program("thread", "in privileged Thread mode", thread),
        program("handler", "in SVCall's handler", in_svcall),
    ]
}

/// The programs of the sweep of the registers of `block`.
pub(super) fn cases(block: Need) -> Vec<Case> {
    sweeps(block).iter().map(Sweep::case).collect()
}
