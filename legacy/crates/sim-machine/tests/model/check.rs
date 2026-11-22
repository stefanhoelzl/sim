//! A `#[model]` window's access rules (model.md "Access rules"): `#[access(..)]` decides an access to the fields it
//! names from the access's attributes and the model's state before the register's methods or storage run (`Allow`,
//! `Hide`, or `Refuse`), and an offset without a register answers by the framework's rule (read 0, write ignored, a
//! warning), or by the `unmapped` key (`DV3-model-check`, `an_unmapped_fault_window_answers_unmapped_and_razwi_reads_zero`).
//! With the register image on, no access of a register under a rule is served inline, so a program's unprivileged
//! access reaches the rule after privileged ones did.

use crate::{FAULTED, FLASH, Op, SRAM, script_on};
use guard::Guard;
use open::Open;
use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{
    BuildOptions, BusMatrix, Composite, EngineConfig, Harness, Machine, Memory, MemoryBlock,
    Recorder,
};
use sim_periph::access::{NeutralAttrs, Request};
use sim_periph::model::{Description, Effects, ModelDef, Reply};
use sim_periph::{Attrs, BusError, Freq, Instant, Mmio, ReadMemos, Size, Warning};
use sim_periph_generic::FixedClock;
use sim_profile::Counter;
use sim_types::mem::Domain;

/// The register list of `Guard`: `DATA` plain storage, `SEEN` a `&self` read method (a view), `STIR` a read and a
/// write method, `TICKS` a counter (a formula), `POP` a `&mut self` read method, `CTL.USER` opens `STIR` to
/// unprivileged writes; `MIX` storage fields `OPEN`, `SECRET`, `LOCK` and a `&mut self` read method `PEEK`;
/// `BANK[2]` storage; `CMD` a register write method; `ALIAS` acts as the register at the offset `SEL.N` holds; `FLAG`
/// a read-clear bit; `DUO` two fields with a register read and write method; 0x14 and 0x1C hold no register.
macro_rules! guard_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x40;
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SEEN @ 0x4 reset 0x0 { V @ 0:32 ro; }
            STIR @ 0x8 reset 0x0 { ID @ 0:8 rw; }
            TICKS @ 0xC reset 0x0 { T @ 0:32 ro; }
            POP @ 0x10 reset 0x0 { N @ 0:8 ro; }
            CTL @ 0x18 reset 0x0 { USER @ 0 rw; }
            MIX @ 0x20 reset 0x0 { OPEN @ 0:8 rw; SECRET @ 8:8 rw; PEEK @ 16:8 ro; LOCK @ 24:8 rw; }
            DUO @ 0x24 reset 0x0 { A @ 0:8 rw; B @ 8:8 rw; }
            BANK[2] @ 0x28 reset 0x0 { V @ 0:32 rw; }
            CMD @ 0x30 reset 0x0 { V @ 0:32 rw; }
            ALIAS @ 0x34 reset 0x0 { V @ 0:32 rw; }
            SEL @ 0x38 reset 0x0 { N @ 0:8 rw; }
            FLAG @ 0x3C reset 0x0 { F @ 0 rw + rc; }
        } }
    };
}

/// A window that only privileged software and a debugger reach, but for an unprivileged write of `STIR` while
/// `CTL.USER` is set (its write method refuses the others); `MIX` hides `SECRET` and `PEEK` from nonsecure accesses
/// and refuses unprivileged ones (for `LOCK`), and `POP` and `CMD` are hidden from nonsecure accesses; `BANK[1]` is
/// hidden from unprivileged software while `CTL.USER` is clear, `BANK[0]` open; `ALIAS` and `SEL` have no rule of
/// their own.
#[sim_regs_macro::model(regs = guard_regs)]
pub mod guard {
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::time::{Anchored, Clock, Counter};
    use sim_periph::{BusError, FieldRead, FieldWrite, State};

    /// The guard's description.
    pub struct Guard {}

    #[alias(ALIAS, offset = u32::from(*self.sel.n))]
    struct Model {
        pops: State<u8>,
        peeks: State<u8>,
        cmds: State<u8>,
        duos: State<u8>,
        stirs: State<u8>,
        #[default(1_000)]
        divide: State<u32>,
    }

    impl Model {
        /// Privileged software and a debugger only.
        #[access(DATA, SEEN, TICKS, POP, CTL, MIX.LOCK)]
        fn privileged_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() || attrs.debug {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::Denied)
            }
        }

        /// `STIR` refuses unprivileged reads.
        #[read(STIR.ID)]
        fn stir_read(&self, req: FieldRead<GuardStir>) -> Result<u8, BusError> {
            if req.attrs().is_privileged() {
                Ok(*self.stirs)
            } else {
                Err(BusError::Denied)
            }
        }

        /// `STIR` takes unprivileged writes only while `CTL.USER` is set: a refusal by the write method's result.
        #[write(STIR.ID)]
        fn stir(&mut self, req: FieldWrite<GuardStir, u8>) -> Result<(), BusError> {
            let attrs = req.attrs();
            if !(attrs.is_privileged() || attrs.debug || *self.ctl.user) {
                return Err(BusError::Denied);
            }
            *self.stirs = req.written();
            Ok(())
        }

        /// Secure accesses only see `MIX.SECRET`, `MIX.PEEK`, `POP`, `CMD`, and the fields of `DUO`, each named.
        #[access(MIX.SECRET, MIX.PEEK, POP, CMD, DUO.A, DUO.B)]
        fn secure_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.secure() {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Hide
            }
        }

        /// `BANK[n]`: element 0 open, element 1 hidden from unprivileged software while `CTL.USER` is clear: a rule
        /// that reads the model's state.
        #[access(BANK[n])]
        fn bank(&self, attrs: &NeutralAttrs, n: usize) -> RegisterAccess<BusError> {
            if n == 0 || attrs.is_privileged() || *self.ctl.user {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Hide
            }
        }

        #[read(MIX.PEEK)]
        fn peek(&mut self) -> u8 {
            *self.peeks += 1;
            *self.peeks
        }

        #[continuous]
        fn ticks(&self) -> Counter {
            Counter::on(Clock::root().divide(*self.divide))
        }

        #[read(SEEN)]
        fn seen(&self) -> u32 {
            *self.data.v + 1
        }

        #[read(TICKS)]
        fn tick_count(&self) -> Anchored<Counter> {
            self.ticks()
        }

        #[read(POP)]
        fn pop(&mut self) -> u8 {
            *self.pops += 1;
            *self.pops
        }

        #[write(CMD)]
        fn cmd(&mut self, _: GuardCmdWrite) {
            *self.cmds += 1;
        }

        /// `DUO` reads its accesses' count.
        #[read(DUO)]
        fn duo(&mut self) -> u32 {
            *self.duos += 1;
            u32::from(*self.duos)
        }

        /// `DUO` counts its writes.
        #[write(DUO)]
        fn duo_written(&mut self, _: GuardDuoWrite) {
            *self.duos += 1;
        }

        /// The reads and writes of `DUO`.
        pub(crate) fn duos(&self) -> u8 {
            *self.duos
        }

        /// The writes of `CMD`.
        pub(crate) fn cmds(&self) -> u8 {
            *self.cmds
        }

        /// `DATA`.
        pub(crate) fn stored(&self) -> u32 {
            *self.data.v
        }

        /// The reads of `POP`.
        pub(crate) fn pops(&self) -> u8 {
            *self.pops
        }

        /// The last id written to `STIR`.
        pub(crate) fn stirs(&self) -> u8 {
            *self.stirs
        }

        /// The reads of `MIX.PEEK`.
        pub(crate) fn peeks(&self) -> u8 {
            *self.peeks
        }
    }
}

/// The register list of `Open` and of `Strict`: `DATA` plain storage.
macro_rules! open_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x20;
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A storage register without a check, which the register image serves.
#[sim_regs_macro::model(regs = open_regs)]
pub mod open {
    /// The open window's description.
    pub struct Open {}

    struct Model {}
}

/// A storage register whose window faults at an offset without a register.
#[sim_regs_macro::model(regs = open_regs, unmapped = Fault)]
pub mod strict {
    /// The strict window's description.
    pub struct Strict {}

    struct Model {}
}

/// The guard's model.
type GuardModel = <Guard as Description>::Model;

/// The guard's registers in the harness.
const DATA: u32 = 0x0;
const SEEN: u32 = 0x4;
const STIR: u32 = 0x8;
const TICKS: u32 = 0xC;
const POP: u32 = 0x10;
const HOLE: u32 = 0x14;
const CTL: u32 = 0x18;
const MIX: u32 = 0x20;
const DUO: u32 = 0x24;
const BANK: u32 = 0x28;
const CMD: u32 = 0x30;
const ALIAS: u32 = 0x34;
const SEL: u32 = 0x38;
const FLAG: u32 = 0x3C;

/// An unprivileged access, an unprivileged debugger's access, and a privileged nonsecure access.
const USER: NeutralAttrs = NeutralAttrs::UNPRIVILEGED;
const PROBE: NeutralAttrs = NeutralAttrs {
    debug: true,
    ..NeutralAttrs::UNPRIVILEGED
};
const NONSECURE: NeutralAttrs = NeutralAttrs {
    security: Domain(1),
    ..NeutralAttrs::PRIVILEGED
};

fn guard() -> Harness {
    Harness::of(Guard::default()).expect("the harness builds")
}

fn read(h: &mut Harness, addr: u32, attrs: NeutralAttrs) -> Reply<u32, BusError> {
    h.access(Request::read(addr).with_attrs(attrs))
}

fn write(h: &mut Harness, addr: u32, value: u32, attrs: NeutralAttrs) -> Reply<u32, BusError> {
    h.access(Request::write(addr, value).with_attrs(attrs))
}

/// `MIX` under three rules: a secure privileged access sees every field; a nonsecure one sees `SECRET` and `PEEK`
/// read 0, its write leaves `SECRET`, and `PEEK`'s read method doesn't run (nor does its read leave a memo); an
/// unprivileged one is refused by `LOCK`'s rule and changes nothing.
#[test]
fn allow_hide_and_refuse() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(MIX, 0x4433_2211)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(MIX)),
        Reply::ok(0x4401_2211),
        "Allow: every field, PEEK's first read"
    );
    hide(&mut h);
    assert_eq!(write(&mut h, MIX, 0, USER), Reply::err(BusError::Denied));
    assert_eq!(read(&mut h, MIX, USER), Reply::err(BusError::Denied));
    assert_eq!(
        h.access(Request::read(MIX)),
        Reply::ok(0x5504_2288),
        "Refuse: nothing written, no PEEK read"
    );
}

/// The `Hide` part of [`allow_hide_and_refuse`], after `MIX` was written `0x4433_2211` and read once.
fn hide(h: &mut Harness) {
    assert_eq!(
        read(h, MIX, NONSECURE),
        Reply::ok(0x4400_0011),
        "Hide: SECRET and PEEK read 0"
    );
    assert_eq!(
        h.inspect(|m: &GuardModel| m.peeks()),
        1,
        "the hidden PEEK's read method didn't run"
    );
    assert_eq!(
        h.access(Request::read(MIX)),
        Reply::ok(0x4402_2211),
        "the hidden read left no memo: the next read runs PEEK"
    );
    assert_eq!(write(h, MIX, 0x5566_7788, NONSECURE), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(MIX)),
        Reply::ok(0x5503_2288),
        "the hidden SECRET kept its bits"
    );
}

/// A register whose every addressed bit is hidden runs none of its methods: `POP`'s read method and `CMD`'s write
/// method run for a secure access only.
#[test]
fn a_hidden_register_runs_no_method() {
    let mut h = guard();
    assert_eq!(read(&mut h, POP, NONSECURE), Reply::ok(0));
    assert_eq!(write(&mut h, CMD, 1, NONSECURE), Reply::ok(0));
    assert_eq!(
        h.inspect(|m: &GuardModel| (m.pops(), m.cmds())),
        (0, 0),
        "hidden: no method ran"
    );
    assert_eq!(h.access(Request::read(POP)), Reply::ok(1));
    assert_eq!(h.access(Request::write(CMD, 1)), Reply::ok(0));
    assert_eq!(h.inspect(|m: &GuardModel| m.cmds()), 1);
    assert_eq!(h.access(Request::write(MIX, 0x2200)), Reply::ok(0));
    let byte = Request::read(MIX + 1).with_size(Size::Byte, 0x0000_FF00);
    assert_eq!(
        h.access(byte.clone()),
        Reply::ok(0x22),
        "a byte of SECRET alone"
    );
    let byte = byte.with_attrs(NONSECURE);
    assert_eq!(h.access(byte), Reply::ok(0), "hidden");
}

/// A `Hide` rule that names every field of a register one by one hides the whole register, its reserved bits too:
/// a nonsecure word access to `DUO` runs neither its read nor its write method.
#[test]
fn a_hide_over_every_field_runs_no_register_method() {
    let mut h = guard();
    assert_eq!(read(&mut h, DUO, NONSECURE), Reply::ok(0));
    assert_eq!(write(&mut h, DUO, 1, NONSECURE), Reply::ok(0));
    assert_eq!(h.inspect(|m: &GuardModel| m.duos()), 0, "no method ran");
    assert_eq!(
        h.access(Request::read(DUO)),
        Reply::ok(1),
        "a secure read runs it"
    );
}

/// A rule on a register array gets the element the access goes to: `BANK[1]` is hidden from unprivileged software,
/// `BANK[0]` is open.
#[test]
fn a_rule_on_an_array_takes_the_index() {
    let mut h = guard();
    assert_eq!(write(&mut h, BANK, 5, USER), Reply::ok(0));
    assert_eq!(write(&mut h, BANK + 4, 6, USER), Reply::ok(0));
    assert_eq!(read(&mut h, BANK, USER), Reply::ok(5), "BANK[0] open");
    assert_eq!(read(&mut h, BANK + 4, USER), Reply::ok(0), "BANK[1] hidden");
    assert_eq!(
        h.access(Request::read(BANK + 4)),
        Reply::ok(0),
        "the hidden write stored nothing"
    );
    assert_eq!(h.access(Request::write(BANK + 4, 7)), Reply::ok(0));
    assert_eq!(h.access(Request::read(BANK + 4)), Reply::ok(7));
}

/// A rule that reads the model's state decides each access by the state at that access, on the window path:
/// `BANK[1]`'s rule hides it from unprivileged software while `CTL.USER` is clear, a privileged write that sets
/// `CTL.USER` shows it to the next unprivileged read and write, and one that clears it hides it again.
#[test]
fn a_rule_reads_the_model_s_state() {
    // An unprivileged read of `BANK[1]`, then an unprivileged write of `value` and what a privileged read sees.
    fn user_access(h: &mut Harness, value: u32) -> (Reply<u32, BusError>, Reply<u32, BusError>) {
        let seen = read(h, BANK + 4, USER);
        assert_eq!(write(h, BANK + 4, value, USER), Reply::ok(0));
        (seen, h.access(Request::read(BANK + 4)))
    }
    let mut h = guard();
    assert_eq!(h.access(Request::write(BANK + 4, 7)), Reply::ok(0));
    let hidden = (Reply::ok(0), Reply::ok(7));
    assert_eq!(user_access(&mut h, 8), hidden, "hidden");
    assert_eq!(h.access(Request::write(CTL, 1)), Reply::ok(0));
    let shown = (Reply::ok(7), Reply::ok(9));
    assert_eq!(user_access(&mut h, 9), shown, "shown");
    assert_eq!(h.access(Request::write(CTL, 0)), Reply::ok(0));
    let hidden = (Reply::ok(0), Reply::ok(9));
    assert_eq!(user_access(&mut h, 5), hidden, "hidden again");
}

/// An offset without a register answers by the framework's rule (`W4-6`), whatever the attributes: read 0, write
/// ignored, and `Warning::Unmapped` for each access.
#[test]
fn an_offset_without_a_register_answers_by_w4_6() {
    let mut h = guard();
    assert_eq!(read(&mut h, HOLE, USER), Reply::ok(0));
    assert_eq!(write(&mut h, HOLE, 1, USER), Reply::ok(0));
    assert_eq!(write(&mut h, HOLE, 1, NONSECURE), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(HOLE)),
        Reply::ok(0),
        "the write ignored"
    );
    assert_eq!(
        h.warnings(),
        [Warning::Unmapped { offset: HOLE }; 4],
        "each access warns"
    );
}

/// Only a model with access rules has hidden bits: the register table of one without compiles the steps of hiding
/// out.
#[test]
fn only_a_model_with_rules_hides() {
    use sim_periph::__private::RegisterMethods;
    type OpenModel = <Open as Description>::Model;
    let ruled = (
        <GuardModel as RegisterMethods>::RULED,
        <OpenModel as RegisterMethods>::RULED,
    );
    assert_eq!(ruled, (true, false));
}

/// A refusal ends the access before any method or store.
#[test]
fn a_refused_access_runs_no_method_and_answers_the_rules_error() {
    let mut h = guard();
    assert_eq!(read(&mut h, POP, USER), Reply::err(BusError::Denied));
    assert_eq!(write(&mut h, DATA, 7, USER), Reply::err(BusError::Denied));
    assert_eq!(read(&mut h, SEEN, USER), Reply::err(BusError::Denied));
    assert_eq!(
        h.access(Request::read(POP)),
        Reply::ok(1),
        "the refused read popped nothing"
    );
    assert_eq!(
        h.access(Request::read(DATA)),
        Reply::ok(0),
        "the refused write stored nothing"
    );
    assert_eq!(h.access(Request::write(DATA, 7)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(SEEN)),
        Reply::ok(8),
        "privileged software passes"
    );
}

/// The register table's read, write, and pure read each apply the rules: the read stands alone, as its pure read's
/// answer must be its own.
#[test]
fn each_access_form_of_the_register_table_applies_the_rules() {
    let table = <GuardModel as ModelDef>::REGISTERS.expect("a model with registers");
    let mut model = Guard::default().create();
    let at = |offset| {
        let located = (table.locate)(offset, Size::Word).expect("a register");
        located.expect("a register")
    };
    let mmio = Mmio::new(POP, Size::Word, Instant::ZERO).with(Attrs::UNPRIVILEGED);
    let mut warnings = Vec::new();
    let read = (table.read)(
        &mut model,
        at(POP),
        mmio,
        &mut ReadMemos::off(),
        &mut Effects::new(&mut warnings),
    );
    assert_eq!(read, Err(BusError::Denied));
    let pure = (table.read_pure)(&model, at(POP), mmio, &mut ReadMemos::off());
    assert_eq!(pure, Some(Err(BusError::Denied)));
    let mmio = Mmio::new(DATA, Size::Word, Instant::ZERO).with(Attrs::UNPRIVILEGED);
    let written = (table.write)(
        &mut model,
        at(DATA),
        mmio,
        1,
        &mut Effects::new(&mut warnings),
    );
    assert_eq!(written, Err(BusError::Denied));
    assert_eq!(
        (model.pops(), model.stored()),
        (0, 0),
        "no method and no store ran"
    );
    let nonsecure = Attrs {
        security: Domain(1),
        ..Attrs::PRIVILEGED
    };
    let mmio = Mmio::new(POP, Size::Word, Instant::ZERO).with(nonsecure);
    let read = (table.read)(
        &mut model,
        at(POP),
        mmio,
        &mut ReadMemos::off(),
        &mut Effects::new(&mut warnings),
    );
    let pure = (table.read_pure)(&model, at(POP), mmio, &mut ReadMemos::off());
    assert_eq!((read, pure), (Ok(0), Some(Ok(0))), "POP hidden");
    assert_eq!(model.pops(), 0, "its read method didn't run");
}

#[test]
fn a_debug_access_passes() {
    let mut h = guard();
    assert_eq!(write(&mut h, DATA, 5, PROBE), Reply::ok(0));
    assert_eq!(read(&mut h, DATA, PROBE), Reply::ok(5));
}

/// A write method may refuse by the model's state: `STIR`'s write method refuses an unprivileged write while
/// `CTL.USER` is clear and takes it while it's set, and its read method refuses the unprivileged reads.
#[test]
fn a_write_method_refuses_by_the_model_s_state() {
    let mut h = guard();
    assert_eq!(
        write(&mut h, STIR, 0x2A, USER),
        Reply::err(BusError::Denied),
        "closed while CTL.USER is clear"
    );
    assert_eq!(
        h.inspect(|m: &GuardModel| m.stirs()),
        0,
        "the refused write stored nothing"
    );
    assert_eq!(h.access(Request::write(CTL, 1)), Reply::ok(0));
    assert_eq!(
        write(&mut h, STIR, 0x2A, USER),
        Reply::ok(0),
        "STIR is open to writes"
    );
    assert_eq!(
        write(&mut h, CTL, 0, USER),
        Reply::err(BusError::Denied),
        "no other register"
    );
    assert_eq!(
        read(&mut h, STIR, USER),
        Reply::err(BusError::Denied),
        "not to reads"
    );
    let stirs = h.inspect(|m: &GuardModel| m.stirs());
    assert_eq!(stirs, 0x2A, "the write method ran");
}

/// An alias register's access goes through its target's rules, as a bus access to the target does: through `ALIAS`
/// onto `MIX`, a nonsecure read sees `SECRET` and `PEEK` hidden and its write leaves `SECRET`.
#[test]
fn an_alias_takes_its_targets_hide() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(MIX, 0x4433_2211)), Reply::ok(0));
    assert_eq!(h.access(Request::write(SEL, MIX)), Reply::ok(0));
    assert_eq!(
        read(&mut h, ALIAS, NONSECURE),
        Reply::ok(0x4400_0011),
        "Hide"
    );
    assert_eq!(write(&mut h, ALIAS, 0x5566_7788, NONSECURE), Reply::ok(0));
    assert_eq!(h.inspect(|m: &GuardModel| m.peeks()), 0, "PEEK didn't run");
    assert_eq!(
        h.access(Request::read(MIX)),
        Reply::ok(0x5501_2288),
        "SECRET kept"
    );
}

/// Through `ALIAS` onto `DATA`, an unprivileged access is refused by `DATA`'s rule and writes nothing.
#[test]
fn an_alias_takes_its_targets_refusal() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(SEL, DATA)), Reply::ok(0));
    assert_eq!(
        read(&mut h, ALIAS, USER),
        Reply::err(BusError::Denied),
        "Refuse"
    );
    assert_eq!(write(&mut h, ALIAS, 9, USER), Reply::err(BusError::Denied));
    assert_eq!(h.inspect(|m: &GuardModel| m.stored()), 0, "nothing written");
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::ok(0),
        "privileged software passes"
    );
}

/// Through `ALIAS` onto an offset without a register, a read gives 0 and a write is ignored, each with the warning
/// (the forward's own answer, in the window under rules).
#[test]
fn an_alias_onto_no_register_answers_with_a_warning() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(SEL, HOLE)), Reply::ok(0));
    assert_eq!(h.access(Request::read(ALIAS)), Reply::ok(0));
    assert_eq!(h.access(Request::write(ALIAS, 1)), Reply::ok(0));
    assert_eq!(h.warnings(), [Warning::Unmapped { offset: HOLE }; 2]);
}

/// Through `ALIAS` onto an offset whose word the access crosses, the forwarded access is refused as a bus access
/// there would be.
#[test]
fn an_alias_onto_a_crossing_offset_is_refused() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(SEL, MIX + 2)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(ALIAS)),
        Reply::err(BusError::BadAccess)
    );
}

/// A read-clear bit beside the rules: the bus read gives it and clears it.
#[test]
fn a_read_clear_bit_reads_once() {
    let mut h = guard();
    assert_eq!(h.access(Request::write(FLAG, 1)), Reply::ok(0));
    assert_eq!(h.access(Request::read(FLAG)), Reply::ok(1));
    assert_eq!(h.access(Request::read(FLAG)), Reply::ok(0));
}

#[test]
fn an_unmapped_fault_window_answers_unmapped_and_razwi_reads_zero() {
    let mut h = Harness::of(strict::Strict::default()).expect("the harness builds");
    assert_eq!(h.access(Request::read(0x4)), Reply::err(BusError::Unmapped));
    assert_eq!(
        h.access(Request::write(0x4, 1)),
        Reply::err(BusError::Unmapped)
    );
    assert_eq!(h.access(Request::write(0x0, 3)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(0x0)),
        Reply::ok(3),
        "a register answers"
    );
    let mut h = Harness::of(Open::default()).expect("the harness builds");
    assert_eq!(
        h.access(Request::read(0x4)),
        Reply::ok(0),
        "RazWi, the default"
    );
    assert_eq!(h.access(Request::write(0x4, 1)), Reply::ok(0));
}

/// Where the guard and the open window are.
const GUARD: u32 = 0x4000_0000;
const OPEN: u32 = 0x4000_1000;

/// A core at 100 MHz, its flash and SRAM, a guard, and an open window.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    sys: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
    guard: Guard,
    open: Open,
}

/// The machine in `mode`, counting, after the firmware ran `script`, and the results of its loads.
fn run_in(mode: EngineConfig, script: &[Op]) -> (Machine, Vec<u32>) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(100_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let sys = BusMatrix::new();
    sys.input(cpu.port(CorePort::CAhb));
    sys.input(cpu.port(CorePort::SAhb));
    let (flash, sram) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        MemoryBlock::new(Memory::ram(0x1_0000)),
    );
    sys.output(FLASH..FLASH + 0x1000).to(&flash);
    sys.output(SRAM..SRAM + 0x1_0000).to(&sram);
    let (guard, open) = (Guard::default(), Open::default());
    // Each window is its `window` key's size, as a placement at an address had it.
    sys.output(GUARD..GUARD + 0x40).to(&guard);
    sys.output(OPEN..OPEN + 0x20).to(&open);
    let board = Board {
        cpu,
        hclk,
        sys,
        flash,
        sram,
        guard,
        open,
    };
    let mut options = BuildOptions::new();
    options.jit(mode);
    options.profiler(Recorder::counting());
    let mut m = Machine::build_with(&board, options).expect("the board builds");
    let results = script_on(&mut m, script);
    (m, results)
}

fn modes() -> [EngineConfig; 2] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ]
}

/// `n` loads of `addr`.
fn loads(addr: u32, n: usize) -> impl Iterator<Item = Op> {
    std::iter::repeat_n(Op::Load(addr), n)
}

/// Loads of each register before the program drops its privilege: more than a view or a formula needs to form
/// (`image_views.rs`: from the 31st), and few enough that the script ends before the results (`SCRIPT`, `RESULTS`).
const N: usize = 40;

/// After [`N`] privileged loads each of a storage register, a view, and a formula, and two stores, the program's
/// unprivileged load and store of the storage register and its loads of the view and the formula are refused:
/// every privileged access reached the model (`mmio` counts the admitted ones), and the image gave no register under a
/// rule a kind.
#[test]
fn with_the_image_on_no_access_of_a_register_under_a_rule_is_served_inline() {
    let mut script = vec![Op::Store(GUARD + DATA, 4)];
    script.extend(loads(GUARD + DATA, N).chain(loads(GUARD + SEEN, N)));
    script.extend(loads(GUARD + TICKS, N));
    script.extend([Op::Store(GUARD + DATA, 6), Op::Unprivileged]);
    script.extend([
        Op::Load(GUARD + DATA),
        Op::Store(GUARD + DATA, 9),
        Op::Load(GUARD + SEEN),
        Op::Load(GUARD + TICKS),
    ]);
    for mode in modes() {
        let (mut m, results) = run_in(mode, &script);
        assert_eq!(results[..N], [4; N], "{mode:?}");
        assert_eq!(results[N..2 * N], [5; N], "{mode:?}");
        assert_eq!(results[3 * N..], [FAULTED; 3], "{mode:?}: refused");
        let guard = m.find::<Guard>("guard").expect("the guard");
        assert_eq!(
            m.model(guard).stored(),
            6,
            "{mode:?}: the unprivileged store refused"
        );
        let counts = m.profiler().counts();
        assert_eq!(
            counts[Counter::Mmio],
            // `Counter::Mmio` counts the accesses admitted to the window: the four unprivileged ones are refused in
            // front of it by the rule, on the chain of the core's port.
            u64::try_from(3 * N + 2).expect("a count"),
            "{mode:?}: every admitted access reached the model"
        );
        assert_eq!(counts[Counter::KindFlips], 0, "{mode:?}");
    }
}

/// The same loads of an open window's storage register: the image serves them after the first. Two accesses reach
/// the model, the store and the first load, and the routes they learn change the word's kind byte twice.
#[test]
fn the_image_serves_the_loads_of_a_register_without_a_rule() {
    let mut script = vec![Op::Store(OPEN, 4)];
    script.extend(loads(OPEN, 20));
    for mode in modes() {
        let (mut m, results) = run_in(mode, &script);
        assert_eq!(results, [4; 20], "{mode:?}");
        let counts = m.profiler().counts();
        assert_eq!(
            counts[Counter::Mmio],
            2,
            "{mode:?}: the store and the first load"
        );
        assert_eq!(counts[Counter::KindFlips], 2, "{mode:?}");
    }
}

/// The rules on a `#[model(core)]` window: the core's own program reaches its registers, its unprivileged accesses
/// (`LDRT`, `STRT`) only where the rules let them.
mod core_window {
    use sim_machine::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
    use sim_periph::{Freq, SimDuration};
    use sim_periph_generic::FixedClock;

    use super::sentry::Sentry;

    /// The core's window.
    const BASE: u32 = 0xE000_0000;
    const SRAM: u32 = 0x2000_0000;

    /// The vector table (stack pointer, entry 0x100) and at 0x100 a program that stores 5 to `CR`, then stores 9 to
    /// `CR` and loads `CR` unprivileged (both refused), stores 3 to `STIR` unprivileged (open), and sleeps.
    fn image() -> Vec<u8> {
        let mut image = vec![0; 0x120];
        image[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
        image[4..8].copy_from_slice(&0x100_u32.to_le_bytes());
        let code: [u16; 14] = [
            0x4906, // ldr r1, [pc, #24]: BASE
            0x2005, // movs r0, #5
            0x6008, // str r0, [r1]: CR
            0x2009, // movs r0, #9
            0xF841, 0x0E00, // strt r0, [r1]: CR, refused
            0xF851, 0x2E00, // ldrt r2, [r1]: CR, refused
            0x2003, // movs r0, #3
            0xF841, 0x0E04, // strt r0, [r1, #4]: STIR
            0xBF30, // wfi
            0xE7FE, // b .
            0x0000,
        ];
        for (i, half) in code.iter().enumerate() {
            image[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&half.to_le_bytes());
        }
        image[0x11C..0x120].copy_from_slice(&BASE.to_le_bytes());
        image
    }

    /// The sentry core, its clock, its flash at 0 and its SRAM.
    #[derive(Composite)]
    struct Board {
        cpu: Sentry,
        hclk: FixedClock,
        sys: BusMatrix,
        flash: MemoryBlock,
        sram: MemoryBlock,
    }

    #[test]
    fn the_rules_on_a_core_window_decide_the_cores_own_accesses() {
        let cpu = Sentry::default();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(10_000_000).expect("a rate"))
            .build();
        hclk.clock().to(cpu.processor_clock());
        let sys = BusMatrix::new();
        sys.input(cpu.port(()));
        let flash = MemoryBlock::new(Memory::flash(0x1000));
        let sram = MemoryBlock::new(Memory::ram(0x2000));
        sys.output(0..0x1000).to(&flash);
        sys.output(SRAM..SRAM + 0x2000).to(&sram);
        let board = Board {
            cpu,
            hclk,
            sys,
            flash,
            sram,
        };
        let mut m = Machine::build(&board).expect("the board builds");
        assert!(m.write_memory(0, &image()), "the image");
        m.run_for(SimDuration::from_ns(10_000).expect("10 us"))
            .expect("the run");
        let cpu = m.find::<Sentry>("cpu").expect("the core");
        let sentry = m.model(cpu);
        assert_eq!(
            (sentry.cr(), sentry.stirs(), sentry.faults()),
            (5, 3, 2),
            "CR kept the privileged store, STIR took the unprivileged one, two accesses refused"
        );
    }
}

/// The registers of the `Sentry` core: `CR` plain storage (bit 0 opens `STIR`), `STIR` a write method.
macro_rules! sentry_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { V @ 0:32 rw; }
            STIR @ 0x4 reset 0x0 { ID @ 0:8 rw; }
        } }
    };
}

/// A Thumb core with no exceptions whose window only privileged software reaches, but for unprivileged writes of
/// `STIR` while `CR` bit 0 is set (the form of the Cortex-M's system window and its `CCR.USERSETMPEND`). It reads
/// its stack pointer and entry from the vector table at 0 at its first event; a bus fault of its program counts and
/// skips the 32-bit instruction; a wait sleeps to the end.
#[sim_regs_macro::model(core, regs = sentry_regs)]
pub mod sentry {
    use sim_cortex_m::{CortexM, CortexMRegisters};
    use sim_ir::{TrapId, WaitKind};
    use sim_isa_thumb::{Config, Helper, ItState, Thumb, Trap, costs};
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::Effects;
    use sim_periph::{BusError, Clock, Cpu, FieldWrite, Halted, HelperCall, Polled, State};
    use sim_types::{
        AccessKind, ActiveSet, Addr, Attrs, CoreAccess, CoreBus, CoreEvent, CoreModel, Cycles,
        LayoutOf, RunMode, Size, WaitFor,
    };

    /// The core's description.
    pub struct Sentry {}

    struct Model {
        pub processor_clock: Polled<Clock>,
        started: State<bool>,
        asleep: State<bool>,
        faults: State<u32>,
        stirs: State<u8>,
    }

    impl Model {
        /// `CR` is privileged-only.
        #[access(CR)]
        fn privileged_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() || attrs.debug {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::Denied)
            }
        }

        /// `STIR` is privileged-only, but takes unprivileged writes while `CR` bit 0 is set: a refusal by the
        /// write method's result.
        #[write(STIR.ID)]
        fn stir(&mut self, req: FieldWrite<SentryStir, u8>) -> Result<(), BusError> {
            let attrs = req.attrs();
            if !(attrs.is_privileged() || attrs.debug || *self.cr.v & 1 == 1) {
                return Err(BusError::Denied);
            }
            *self.stirs = req.written();
            Ok(())
        }

        /// `CR`.
        pub(crate) fn cr(&self) -> u32 {
            *self.cr.v
        }

        /// The last id written to `STIR`.
        pub(crate) fn stirs(&self) -> u8 {
            *self.stirs
        }

        /// The bus faults of the program.
        pub(crate) fn faults(&self) -> u32 {
            *self.faults
        }
    }

    /// The word at `addr`, a vector fetch over `bus` (0 if it faults).
    fn vector(bus: &mut dyn CoreBus, addr: u32) -> u32 {
        let access = CoreAccess {
            addr: Addr::new(addr),
            size: Size::Word,
            attrs: Attrs {
                kind: AccessKind::VectorFetch,
                ..Attrs::PRIVILEGED
            },
        };
        bus.read(access).unwrap_or(0)
    }

    impl CoreModel for Model {
        type Registers = CortexMRegisters;
        type Trap = Trap;
        const LAYOUT: &'static LayoutOf<CortexMRegisters> = CortexM::LAYOUT;

        fn run_mode(&self) -> RunMode {
            if *self.asleep {
                RunMode::Sleeping(WaitFor::Interrupt)
            } else {
                RunMode::Running
            }
        }
    }

    /// The instruction set of the core.
    static THUMB: Thumb = Thumb::new(&costs::CORTEX_M33);

    /// The sentry issues on one master port.
    impl MasterPorts for Model {
        type Port = ();
    }

    impl Cpu for Model {
        type Isa = Thumb;
        const WINDOW: (u32, u32) = (0xE000_0000, 0x10);

        fn instruction_set(&self) -> &Thumb {
            &THUMB
        }

        fn translation_config(&self, _: &CortexMRegisters) -> Config {
            Config::RESET
        }

        fn entry_state(&self, _: &CortexMRegisters) -> ItState {
            ItState::NONE
        }

        fn on_event(
            &mut self,
            _: &mut Effects<'_>,
            regs: &mut CortexMRegisters,
            ev: CoreEvent<Trap>,
            bus: &mut dyn CoreBus,
        ) -> Cycles {
            match ev {
                CoreEvent::Wait(_) => *self.asleep = true,
                CoreEvent::BusFault(_) => {
                    *self.faults += 1;
                    regs.r[15] = regs.r[15].wrapping_add(4);
                }
                _ => {}
            }
            if !*self.started {
                regs.r[13] = vector(bus, 0);
                regs.r[15] = vector(bus, 4);
                *self.started = true;
            }
            Cycles::new(0)
        }

        fn helper(
            &mut self,
            _: &mut Effects<'_>,
            _: &mut CortexMRegisters,
            _: HelperCall<'_, Helper>,
            _: &mut dyn CoreBus,
        ) -> Result<u64, TrapId> {
            Ok(0)
        }

        fn debug_transfer(&mut self, _: Halted<'_, CortexMRegisters>) {}

        fn breakpoints(&self) -> impl Iterator<Item = u32> {
            core::iter::empty()
        }

        fn debug_restarts(&self) -> u32 {
            0
        }

        fn active_set(&self) -> ActiveSet {
            ActiveSet::default()
        }

        fn run_ended(&mut self, _: &mut Effects<'_>, _: u64, _: sim_periph::RunEnd) {}

        fn pc(registers: &CortexMRegisters) -> u32 {
            registers.r[15]
        }

        fn set_pc(registers: &mut CortexMRegisters, pc: u32) {
            registers.r[15] = pc;
        }

        fn privileged(&self, _: &CortexMRegisters) -> bool {
            true
        }

        /// Its window is its private part, on no port.
        fn port_of(addr: u32) -> Option<()> {
            let (base, size) = Self::WINDOW;
            (!(base..base + size).contains(&addr)).then_some(())
        }

        fn is_exit_target(_: u32) -> bool {
            false
        }

        fn trap_resume(_: Trap, pc: u32) -> u32 {
            pc
        }

        fn wait_exit(_: WaitKind, pc: u32) -> (WaitFor, u32) {
            (WaitFor::Interrupt, pc.wrapping_add(2))
        }
    }
}
