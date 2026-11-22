//! The register table `#[model]` generates ([`crate::regs::methods::registers`]) and, for the bus accesses, the
//! register-policy layer in front of it, as the harness's window is, on `#[model]` test models.

use crate::model::{Description, Effects, ModelDef};
use crate::regs::methods::RegisterMethods;
use crate::regs::{Access, ReadClass, ReadValue, RegisterBlock, Unmapped, locate};
use crate::{
    Attrs, BusError, Instant, MappedMemory, MasterId, Mmio, PolicyLayer, PolicyNext, ReadMemos,
    Request, Response, Size, Warning,
};
use sim_types::image::{ALLOW_APART, ALLOW_LOAD, ALLOW_STORE};

/// The register list of every model here, `TestRegs`'s: `DATA` (0x0, plain rw, reset 0x55), `FLAGS` (0x8: bits
/// 0-7 w1c, bits 8-15 rc, bits 16-19 write-once, bits 20-23 rw) and `DEBUG` (0xC, rw bits 0-7); 0x4 holds no
/// register.
macro_rules! block_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x55 { V @ 0:32 rw; }
            FLAGS @ 0x8 reset 0x0 {
                W1C @ 0:8 rw + w1c;
                RC @ 8:8 rw + rc;
                ONCE @ 16:4 rw + wonce;
                RW @ 20:4 rw;
            }
            DEBUG @ 0xC reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// `DATA` has a `&self` read method showing `0xC0DE_0000 | level` and a write method that sets the level to the
/// written word. `FLAGS` is storage with read-clear bits; the write method of its `RC` field stores and records the
/// register's bits before and after. `DEBUG` has a `&mut self` read method that counts each read and a write
/// method, which keep its value in a cell. `DATA` and `DEBUG` are served by their read methods: they have no word.
/// The access check makes `FLAGS` and the offsets without a register privileged and lets only the debugger write
/// `DEBUG`.
#[sim_regs_macro::model(regs = block_regs, check = Model::check)]
mod probe {
    use crate::regs::{AccessDir, RegId};
    use crate::{Attrs, BusError, FieldWrite, State};

    /// The probe's description.
    pub struct Probe {}

    struct Model {
        level: State<u32>,
        reads: State<u32>,
        debug: State<u32>,
        written: State<Vec<(u32, u32)>>,
    }

    impl Model {
        /// The window's access rule.
        #[expect(
            clippy::unused_self,
            reason = "the signature `check =` takes; the probe's rule reads the access only"
        )]
        fn check(&self, reg: Option<RegId>, attrs: Attrs, dir: AccessDir) -> Result<(), BusError> {
            let privileged = reg.is_none_or(|r| r == block_regs::FLAGS);
            let debug = dir == AccessDir::Write && reg.is_some_and(|r| r.offset == 0xC);
            if (privileged && !attrs.is_privileged()) || (debug && !attrs.debug) {
                return Err(BusError::Denied);
            }
            Ok(())
        }

        #[read(DATA)]
        fn data(&self) -> u32 {
            0xC0DE_0000 | *self.level
        }

        #[write(DATA)]
        fn set_data(&mut self, req: ProbeDataWrite) {
            *self.level = req.written().bits();
        }

        #[read(DEBUG)]
        fn debug(&mut self) -> u32 {
            *self.reads += 1;
            *self.debug
        }

        #[write(DEBUG)]
        fn set_debug(&mut self, req: ProbeDebugWrite) {
            *self.debug = req.written().bits();
        }

        #[write(FLAGS.RC)]
        fn rc(&mut self, req: FieldWrite<ProbeFlags, u8>) {
            let rc = req.written();
            let old = u32::from(*self.flags.rc) << 8;
            *self.flags.rc = rc;
            self.written.push((old, u32::from(rc) << 8));
        }
    }

    /// Raises the level `DATA` shows by `by`.
    pub(super) fn raise(model: &mut Model, by: u32) {
        *model.level += by;
    }

    /// The runs of `DEBUG`'s read method.
    pub(super) fn reads(model: &Model) -> u32 {
        *model.reads
    }

    /// What the write method of `FLAGS.RC` recorded: the register's bits before and after, per write.
    pub(super) fn written(model: &Model) -> &[(u32, u32)] {
        &model.written
    }
}

/// Register methods that answer or refuse, as `refuse` says: `DATA` a `&self` read method (0x5A or `Denied`),
/// `DEBUG` a `&mut self` read method (its value or `Unmapped`) and a write method (store or `BadAccess`), its value
/// in a cell; `FLAGS` is storage; with `refuse` the access check refuses unprivileged accesses.
#[sim_regs_macro::model(regs = block_regs, check = Model::check)]
mod refusing {
    use crate::regs::{AccessDir, RegId};
    use crate::{Attrs, BusError, State};

    /// The refusing model's description.
    pub struct Refusing {}

    struct Model {
        refuse: State<bool>,
        value: State<u32>,
    }

    impl Model {
        /// The window's access rule.
        fn check(
            &self,
            _reg: Option<RegId>,
            attrs: Attrs,
            _dir: AccessDir,
        ) -> Result<(), BusError> {
            if *self.refuse && !attrs.is_privileged() {
                return Err(BusError::Denied);
            }
            Ok(())
        }

        #[read(DATA)]
        fn data(&self) -> Result<u32, BusError> {
            if *self.refuse {
                Err(BusError::Denied)
            } else {
                Ok(0x5A)
            }
        }

        #[read(DEBUG)]
        fn debug(&mut self) -> Result<u32, BusError> {
            if *self.refuse {
                Err(BusError::Unmapped)
            } else {
                Ok(*self.value)
            }
        }

        #[write(DEBUG)]
        fn debug_written(&mut self, req: RefusingDebugWrite) -> Result<(), BusError> {
            if *self.refuse {
                return Err(BusError::BadAccess);
            }
            *self.value = req.written().bits();
            Ok(())
        }
    }

    /// Makes every method and the check refuse.
    pub(super) fn refuse(model: &mut Model) {
        *model.refuse = true;
    }

    /// The value of `DEBUG`, which its write method stores.
    pub(super) fn value(model: &Model) -> u32 {
        *model.value
    }
}

/// `DATA` of the register list, in a window larger than the list (`window 0x400;`).
macro_rules! wide_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x400;
            DATA @ 0x0 reset 0x55 { V @ 0:32 rw; }
        } }
    };
}

/// A register list in a window larger than the list.
#[sim_regs_macro::model(regs = wide_regs)]
mod wide {
    /// The wide model's description.
    pub struct Wide {}

    struct Model {}
}

/// `DEBUG` stands for the register at `FLAGS.RW` x 2 (register-dsl.md "Register methods"), behind a check that refuses
/// unprivileged accesses: one model takes every path of the table's read and write.
#[sim_regs_macro::model(regs = block_regs, check = Model::check)]
mod forwarding {
    use crate::regs::{AccessDir, RegId};
    use crate::{Attrs, BusError};

    /// The forwarding model's description.
    pub struct Forwarding {}

    #[alias(DEBUG, offset = u32::from(*self.flags.rw) * 2)]
    struct Model {}

    impl Model {
        /// Refuses unprivileged accesses.
        #[expect(
            clippy::unused_self,
            reason = "the signature `check =` takes; the rule reads the access only"
        )]
        fn check(&self, _: Option<RegId>, attrs: Attrs, _: AccessDir) -> Result<(), BusError> {
            if attrs.is_privileged() {
                Ok(())
            } else {
                Err(BusError::Denied)
            }
        }
    }
}

/// The register list without register methods or a check: its plain registers are its storage.
#[sim_regs_macro::model(regs = block_regs)]
mod unchecked {
    /// The unchecked model's description.
    pub struct Unchecked {}

    struct Model {}
}

/// The register list behind a check (`FLAGS` refuses unprivileged accesses unless `open`): a `&self` read method
/// on `DATA` (the write count, its upper half set), a write method on `FLAGS.RW` that counts, `DEBUG` storage.
#[sim_regs_macro::model(regs = block_regs, check = Model::check)]
mod guarded {
    use crate::regs::{AccessDir, RegId};
    use crate::{Attrs, BusError, FieldWrite, State};

    /// The guarded model's description.
    pub struct Guarded {}

    struct Model {
        open: State<bool>,
        writes: State<u32>,
    }

    impl Model {
        /// The window's access rule.
        fn check(&self, reg: Option<RegId>, attrs: Attrs, _dir: AccessDir) -> Result<(), BusError> {
            if reg == Some(block_regs::FLAGS) && !attrs.is_privileged() && !*self.open {
                return Err(BusError::Denied);
            }
            Ok(())
        }

        #[read(DATA)]
        fn data(&self) -> u32 {
            *self.writes ^ 0xFFFF_0000
        }

        #[write(FLAGS.RW)]
        fn rw(&mut self, req: FieldWrite<GuardedFlags, u8>) {
            *self.writes += 1;
            *self.flags.rw = req.written();
        }
    }

    /// Opens `FLAGS` to unprivileged accesses.
    pub(super) fn open(model: &mut Model) {
        *model.open = true;
    }

    /// The writes of `FLAGS.RW`'s method.
    pub(super) fn writes(model: &Model) -> u32 {
        *model.writes
    }
}

/// `FLAGS` with a read method on its field `RW` (0x5) beside its storage fields, among them the read-clear `RC`: a
/// register its read methods don't serve, so it keeps its word and its read actions.
#[sim_regs_macro::model(regs = block_regs)]
mod viewed {
    /// The viewed model's description.
    pub struct Viewed {}

    struct Model {}

    impl Model {
        #[read(FLAGS.RW)]
        fn rw(&self) -> u8 {
            0x5
        }
    }
}

/// A model without registers.
#[sim_regs_macro::model]
mod bare {
    /// The bare model's description.
    pub struct Bare {}

    struct Model {}
}

type ProbeModel = <probe::Probe as Description>::Model;
type RefusingModel = <refusing::Refusing as Description>::Model;
type UncheckedModel = <unchecked::Unchecked as Description>::Model;
type WideModel = <wide::Wide as Description>::Model;
type ForwardingModel = <forwarding::Forwarding as Description>::Model;
type GuardedModel = <guarded::Guarded as Description>::Model;
type BareModel = <bare::Bare as Description>::Model;

/// The register table of the `#[model]` model `M`.
fn table<M: ModelDef>() -> MappedMemory<M> {
    M::REGISTERS.expect("a model with registers has a table")
}

/// The register access of an access of `size` at `offset` (a register of the list, decoded under the policy of
/// `M`).
fn at<M: ModelDef>(offset: u32, size: Size) -> Access {
    (table::<M>().locate)(offset, size).unwrap().unwrap()
}

/// The access of `size` at `offset` with `attrs`, at 0.
fn mmio(offset: u32, size: Size, attrs: Attrs) -> Mmio {
    Mmio::new(offset, size, Instant::ZERO).with(attrs)
}

/// The pure read of the word at `offset` of `m` with `attrs`, without memos.
fn pure<M: ModelDef>(m: &M, offset: u32, size: Size, attrs: Attrs) -> Option<Response> {
    let access = mmio(offset, size, attrs);
    (table::<M>().read_pure)(m, at::<M>(offset, size), access, &mut ReadMemos::off())
}

/// The bus read of the privileged word at `offset` of `m`, its warnings dropped.
fn read<M: ModelDef>(m: &mut M, offset: u32) -> Response {
    let (at, access) = (
        at::<M>(offset, Size::Word),
        mmio(offset, Size::Word, Attrs::PRIVILEGED),
    );
    (table::<M>().read)(
        m,
        at,
        access,
        &mut ReadMemos::off(),
        &mut Effects::new(&mut Vec::new()),
    )
}

/// The bus write of the privileged word `value` at `offset` of `m`, its warnings dropped.
fn write<M: ModelDef>(m: &mut M, offset: u32, value: u32) -> Result<(), BusError> {
    let (at, access) = (
        at::<M>(offset, Size::Word),
        mmio(offset, Size::Word, Attrs::PRIVILEGED),
    );
    (table::<M>().write)(m, at, access, value, &mut Effects::new(&mut Vec::new()))
}

/// The tool view of the word at `offset` of `m`.
fn peek<M: ModelDef>(m: &M, offset: u32) -> Option<u32> {
    let access = mmio(offset, Size::Word, Attrs::DEBUG);
    (table::<M>().peek)(m, at::<M>(offset, Size::Word), access)
}

/// The word of storage index `index` of `m`.
fn word<M: RegisterMethods>(m: &M, index: usize) -> u32 {
    m.regs().word(index)
}

/// A model's window behind the register-policy layer, as the harness's: the policy's and the model's warnings in
/// one log.
struct Window<M: ModelDef> {
    model: M,
    warnings: Vec<Warning>,
}

/// Behind the window's policy layer: the model, always in its slot, and the window's log.
struct Behind<'a, M> {
    model: &'a mut M,
    warnings: &'a mut Vec<Warning>,
}

impl<M: ModelDef> PolicyNext for Behind<'_, M> {
    fn present(&self) -> bool {
        true
    }

    fn check(&self, at: Option<Access>, attrs: Attrs, write: bool) -> Result<(), BusError> {
        let check = table::<M>()
            .check
            .expect("the layer asks a model with a check only");
        check(self.model, at, attrs, write)
    }

    fn access(&mut self, at: Access, req: &Request) -> Response {
        let access = mmio(req.addr(), req.size(), req.attrs());
        let (t, fx) = (table::<M>(), &mut Effects::new(self.warnings));
        match req.data {
            None => (t.read)(self.model, at, access, &mut ReadMemos::off(), fx),
            Some(value) => (t.write)(self.model, at, access, value, fx).map(|()| 0),
        }
    }

    fn warn(&mut self, w: Warning) {
        self.warnings.push(w);
    }
}

impl<M: ModelDef> Window<M> {
    fn new(model: M) -> Self {
        Self {
            model,
            warnings: Vec::new(),
        }
    }

    /// The access `data` (a store, or `None` for a load) of `size` at `offset` with `attrs`.
    fn access(&mut self, (offset, size): (u32, Size), data: Option<u32>, attrs: Attrs) -> Response {
        let req = Request::new(offset, size, data, Instant::ZERO, attrs);
        let behind = &mut Behind {
            model: &mut self.model,
            warnings: &mut self.warnings,
        };
        PolicyLayer::of_model::<M>().access(&req, behind)
    }

    fn read(&mut self, offset: u32, size: Size) -> Response {
        self.read_as(offset, size, Attrs::PRIVILEGED)
    }

    fn read_as(&mut self, offset: u32, size: Size, attrs: Attrs) -> Response {
        self.access((offset, size), None, attrs)
    }

    fn write(&mut self, offset: u32, size: Size, value: u32) -> Result<(), BusError> {
        self.write_as(offset, size, value, Attrs::PRIVILEGED)
    }

    fn write_as(
        &mut self,
        offset: u32,
        size: Size,
        value: u32,
        attrs: Attrs,
    ) -> Result<(), BusError> {
        self.access((offset, size), Some(value), attrs).map(|_| ())
    }

    /// The tool view of `size` at `offset`: no check, no warning; an offset without a register peeks as 0.
    fn peek(&self, offset: u32, size: Size) -> Option<u32> {
        match (table::<M>().locate)(offset, size) {
            Ok(Some(at)) => (table::<M>().peek)(&self.model, at, mmio(offset, size, Attrs::DEBUG)),
            Ok(None) => Some(0),
            Err(_) => None,
        }
    }
}

fn probe_window() -> Window<ProbeModel> {
    Window::new(probe::Probe::default().create())
}

#[test]
fn read_methods_replace_storage_and_storage_reads_apply_modes() {
    let mut h = probe_window();
    assert_eq!(h.read(0x0, Size::Word), Ok(0xC0DE_0000));
    assert_eq!(h.read(0x3, Size::Byte), Ok(0xC0), "the addressed lane");
    assert_eq!(h.peek(0x2, Size::Half), Some(0xC0DE));
    h.write(0x8, Size::Word, 0x0000_FF00).unwrap();
    assert_eq!(h.read(0x8, Size::Word), Ok(0x0000_FF00));
    assert_eq!(h.peek(0x8, Size::Word), Some(0), "read cleared the rc bits");
    assert_eq!(h.read(0xC, Size::Word), Ok(0), "a `&mut self` read method");
    assert_eq!(probe::reads(&h.model), 1, "it ran once");
}

#[test]
fn a_model_without_formula_hooks_has_no_formula() {
    let m = probe::Probe::default().create();
    let req = crate::regs::methods::AccessRequest::new(
        mmio(0x0, Size::Word, Attrs::PRIVILEGED),
        0,
        u32::MAX,
    );
    assert!(m.formula(req).is_none());
    assert!(
        <ProbeModel as RegisterMethods>::FORMULA_HOOKS
            .iter()
            .all(Option::is_none)
            && <ProbeModel as RegisterMethods>::FORMULA_SLOTS == 0
    );
    assert_eq!(table::<ProbeModel>().formulas, 0);
}

#[test]
fn pure_reads_are_served_without_effects() {
    let mut m = probe::Probe::default().create();
    m.regs_mut().store_word(0, 0x0000_0F00);
    let privileged = Attrs::PRIVILEGED;
    assert_eq!(
        pure(&m, 0x0, Size::Word, privileged),
        Some(Ok(0xC0DE_0000)),
        "`&self` method"
    );
    assert_eq!(pure(&m, 0x8, Size::Word, privileged), None, "read actions");
    assert_eq!(
        pure(&m, 0xC, Size::Word, privileged),
        None,
        "`&mut self` method"
    );
    assert_eq!(word(&m, 0), 0x0000_0F00, "nothing cleared");
}

#[test]
fn a_sub_word_read_of_a_pure_register_is_pure_and_the_check_still_refuses() {
    let m = probe::Probe::default().create();
    assert_eq!(
        pure(&m, 0x1, Size::Byte, Attrs::PRIVILEGED),
        Some(Ok(0x00)),
        "a narrow read of a pure register stays pure"
    );
    assert_eq!(
        pure(&m, 0x8, Size::Word, Attrs::UNPRIVILEGED),
        Some(Err(BusError::Denied)),
        "refused"
    );
}

/// A read of a register its read method serves changes no word; a read of storage applies its read actions after the
/// value (`FLAGS`, the probe's one word).
#[test]
fn a_read_of_a_served_register_changes_no_word_and_storage_reads_apply_read_actions() {
    let mut m = probe::Probe::default().create();
    m.regs_mut().store_word(0, 0x0000_FF00);
    assert_eq!(read(&mut m, 0x0), Ok(0xC0DE_0000));
    assert_eq!(word(&m, 0), 0x0000_FF00, "DATA has no word to act on");
    assert_eq!(read(&mut m, 0x8), Ok(0x0000_FF00));
    assert_eq!(word(&m, 0), 0, "storage read actions after the value");
}

#[test]
fn read_classes_come_from_the_read_methods_and_the_field_modes() {
    let reads = <ProbeModel as RegisterMethods>::READS;
    let view = ReadClass {
        value: ReadValue::Method,
        mutates: false,
    };
    assert_eq!(reads[0], Some(view));
    let flags = probe::Probe::default().create().regs().descs()[1];
    assert_eq!(
        (reads[1], flags.storage_read_class()),
        (
            None,
            ReadClass {
                value: ReadValue::Plain,
                mutates: true
            }
        ),
        "rc bits"
    );
    assert!(reads[2].is_some_and(|c| c.mutates), "`&mut self`");
}

/// The bus read of a storage register (`FLAGS` of the unchecked model) applies the read-clear bits of the lanes it
/// reads only, after its value is taken.
#[test]
fn a_bus_read_of_storage_applies_the_read_actions_of_its_lanes() {
    let mut h = Window::new(unchecked::Unchecked::default().create());
    h.model.regs_mut().store_word(1, 0x00FF_FF00);
    assert_eq!(h.peek(0x8, Size::Word), Some(0x00FF_FF00));
    assert_eq!(h.read(0x8, Size::Byte), Ok(0x00), "lane 0 has no rc bits");
    assert_eq!(word(&h.model, 1), 0x00FF_FF00);
    assert_eq!(h.read(0x9, Size::Byte), Ok(0xFF));
    assert_eq!(
        word(&h.model, 1),
        0x00FF_0000,
        "rc bits cleared after the read"
    );
}

/// The bus write of a storage register goes through its field modes: a w1c bit clears, a write-once field keeps its
/// first value, a bit past the fields stays 0.
#[test]
fn a_bus_write_of_storage_applies_the_field_modes_and_the_write_once_locks() {
    let mut h = Window::new(unchecked::Unchecked::default().create());
    h.model.regs_mut().store_word(1, 0x0000_00F0);
    h.write(0x8, Size::Word, 0xFF0A_0030).unwrap();
    assert_eq!(
        word(&h.model, 1),
        0x000A_00C0,
        "w1c cleared, write-once stored, reserved ignored"
    );
    h.write(0xA, Size::Byte, 0x05).unwrap();
    assert_eq!(word(&h.model, 1), 0x000A_00C0, "write-once bits locked");
}

#[test]
fn writes_go_to_the_write_method_or_to_storage() {
    let mut h = probe_window();
    h.write(0xA, Size::Byte, 0x70).unwrap();
    assert_eq!(
        word(&h.model, 0),
        0x0070_0000,
        "`FLAGS.RW`, without a write method: stored"
    );
    h.write(0x0, Size::Word, 0x1234).unwrap();
    assert_eq!(
        h.read(0x0, Size::Word),
        Ok(0xC0DE_1234),
        "`DATA`'s write method"
    );
    h.write(0x9, Size::Byte, 0xAB).unwrap();
    h.write(0x8, Size::Word, 0x0000_0100).unwrap();
    let w = probe::written(&h.model);
    assert_eq!(w[0], (0, 0x0000_AB00));
    assert_eq!(w[1].0, 0x0000_AB00);
    assert!(h.warnings.is_empty(), "a byte write raises no warning");
}

#[test]
fn unmapped_offsets_follow_the_policy() {
    let mut h = probe_window();
    assert_eq!(h.read(0x4, Size::Word), Ok(0));
    assert_eq!(h.write(0x4, Size::Word, 1), Ok(()));
    assert_eq!(h.peek(0x4, Size::Word), Some(0));
    assert_eq!(h.warnings.len(), 2);
    assert_eq!(h.read(0x2, Size::Word), Err(BusError::BadAccess));
    assert_eq!(h.write(0x2, Size::Word, 0), Err(BusError::BadAccess));
    assert_eq!(h.peek(0x2, Size::Word), None);
}

#[test]
fn peeks_use_shared_read_methods_and_storage_only() {
    let mut h = probe_window();
    probe::raise(&mut h.model, 1);
    assert_eq!(
        h.peek(0x0, Size::Word),
        Some(0xC0DE_0001),
        "after the raise"
    );
    assert_eq!(h.peek(0xC, Size::Word), None, "a `&mut self` read method");
    assert_eq!(probe::reads(&h.model), 0, "never run by a peek");
}

fn refusing() -> RefusingModel {
    let mut m = refusing::Refusing::default().create();
    refusing::refuse(&mut m);
    m
}

#[test]
fn a_read_or_write_method_may_refuse_the_access() {
    let mut m = refusing();
    assert_eq!(read(&mut m, 0x0), Err(BusError::Denied));
    let user = Attrs::UNPRIVILEGED;
    let (t, flags) = (
        table::<RefusingModel>(),
        at::<RefusingModel>(0x8, Size::Word),
    );
    let mut log = Vec::new();
    let fx = &mut Effects::new(&mut log);
    assert_eq!(
        (
            (t.read)(
                &mut m,
                flags,
                mmio(0x8, Size::Word, user),
                &mut ReadMemos::off(),
                fx
            ),
            read(&mut m, 0x8)
        ),
        (Err(BusError::Denied), Ok(0)),
        "the check refuses the storage register to unprivileged software only"
    );
    assert_eq!(
        pure(&m, 0x0, Size::Word, Attrs::PRIVILEGED),
        Some(Err(BusError::Denied))
    );
    assert_eq!(peek(&m, 0x0), None, "a refused peek");
    assert_eq!(read(&mut m, 0xC), Err(BusError::Unmapped));
    assert_eq!(write(&mut m, 0xC, 1), Err(BusError::BadAccess));
    assert_eq!(refusing::value(&m), 0, "the write method stored nothing");
}

#[test]
fn writes_take_the_generated_dispatch() {
    let mut m = refusing::Refusing::default().create();
    assert_eq!(write(&mut m, 0xC, 0xFF00), Ok(()), "the write method");
    assert_eq!(write(&mut m, 0x8, 0x0030_0000), Ok(()), "storage");
    assert_eq!(
        (refusing::value(&m), word(&m, 0)),
        (0xFF00, 0x0030_0000),
        "`FLAGS`, the one word"
    );
}

#[test]
fn reads_and_peeks_take_every_path_of_the_generated_dispatch() {
    let mut m = refusing::Refusing::default().create();
    m.regs_mut().store_word(0, 0xFF00);
    write(&mut m, 0xC, 0x12).unwrap();
    let privileged = Attrs::PRIVILEGED;
    assert_eq!(pure(&m, 0x0, Size::Word, privileged), Some(Ok(0x5A)));
    assert_eq!(pure(&m, 0xC, Size::Word, privileged), None, "`&mut self`");
    assert_eq!(pure(&m, 0x8, Size::Word, privileged), None, "read actions");
    let peeks = [0x0, 0x8, 0xC].map(|o| peek(&m, o));
    assert_eq!(peeks, [Some(0x5A), Some(0xFF00), None]);
    let reads = [0x0, 0xC, 0x8, 0x8].map(|o| read(&mut m, o));
    assert_eq!(
        reads,
        [Ok(0x5A), Ok(0x12), Ok(0xFF00), Ok(0)],
        "the rc bits cleared after the value"
    );
}

/// The allowances of the registers of `M` in the register image: the block's layout with the methods' part.
fn allowances<M: ModelDef>(m: &M) -> [u8; 3] {
    let t = table::<M>();
    let (_, layout) = (t.image)(m).expect("a register image");
    [0, 1, 2].map(|index| layout.allowance(index, &(t.image_hooks)(m)))
}

#[test]
fn plain_registers_of_an_unchecked_model_are_directly_accessible() {
    let all = ALLOW_LOAD | ALLOW_STORE;
    let [data, flags, debug] = allowances(&unchecked::Unchecked::default().create());
    assert_eq!(data & all, all, "DATA");
    assert_ne!(flags & all, all, "FLAGS has modes");
    assert_eq!(debug & all, all, "DEBUG");
}

#[test]
fn a_checked_model_has_no_directly_accessible_registers() {
    let all = ALLOW_LOAD | ALLOW_STORE;
    let [data, _, debug] = allowances(&guarded::Guarded::default().create());
    assert_eq!(data & all, 0, "DATA has a read method");
    assert_eq!(debug & all, 0, "DEBUG is plain storage, but checked");
    assert_eq!(data & ALLOW_APART, ALLOW_APART, "the view slot apart stays");
}

#[test]
fn the_access_check_decides_before_any_effect() {
    let mut h = probe_window();
    let user = Attrs::UNPRIVILEGED;
    h.write(0x8, Size::Word, 0x0000_0100).unwrap();
    assert_eq!(h.read_as(0x8, Size::Word, user), Err(BusError::Denied));
    assert_eq!(
        h.peek(0x8, Size::Word),
        Some(0x100),
        "no read-clear: no effect"
    );
    assert_eq!(h.write_as(0x8, Size::Word, 0, user), Err(BusError::Denied));
    assert_eq!(probe::written(&h.model).len(), 1, "no write method");
    assert_eq!(h.read_as(0x0, Size::Word, user), Ok(0xC0DE_0000));
    assert_eq!(
        h.read_as(0x4, Size::Word, user),
        Err(BusError::Denied),
        "an offset without a register is checked too"
    );
    assert_eq!(h.warnings, [], "a refused access raises no policy warning");
    let dma = Attrs {
        master: MasterId::new(2),
        ..Attrs::PRIVILEGED
    };
    assert_eq!(h.read_as(0x8, Size::Word, dma), Ok(0x100));
    assert_eq!(h.peek(0x8, Size::Word), Some(0), "tools see everything");
}

#[test]
fn a_register_only_the_debugger_writes() {
    let mut h = probe_window();
    assert_eq!(h.write(0xC, Size::Word, 0xAB), Err(BusError::Denied));
    assert_eq!(h.read(0xC, Size::Word), Ok(0), "software reads it");
    h.write_as(0xC, Size::Word, 0xAB, Attrs::DEBUG).unwrap();
    assert_eq!(h.read(0xC, Size::Word), Ok(0xAB));
}

#[test]
fn the_window_forms_take_the_models_methods() {
    let t = table::<GuardedModel>();
    let mut m = guarded::Guarded::default().create();
    let flags = at::<GuardedModel>(0x8, Size::Word);
    let word = mmio(0x8, Size::Word, Attrs::PRIVILEGED);
    let mut log = Vec::new();
    let fx = &mut Effects::new(&mut log);
    assert_eq!((t.write)(&mut m, flags, word, 0x00F0_0000, fx), Ok(()));
    assert_eq!(guarded::writes(&m), 1);
    assert_eq!(
        (t.read)(&mut m, flags, word, &mut ReadMemos::off(), fx),
        Ok(0x00F0_0000)
    );
    let half = at::<GuardedModel>(0x2, Size::Half);
    assert_eq!(
        (t.read_pure)(
            &m,
            half,
            mmio(0x2, Size::Half, Attrs::PRIVILEGED),
            &mut ReadMemos::off()
        ),
        Some(Ok(0xFFFF)),
        "the `&self` method's lanes"
    );
    assert_eq!(
        (t.peek)(&m, half, mmio(0x2, Size::Half, Attrs::DEBUG)),
        Some(0xFFFF)
    );
    assert_eq!(
        (
            t.extent,
            t.check.is_some(),
            table::<ProbeModel>().check.is_some()
        ),
        (0x10, true, true)
    );
}

#[test]
fn the_window_forms_keep_the_access_check() {
    let t = table::<GuardedModel>();
    let mut m = guarded::Guarded::default().create();
    let flags = at::<GuardedModel>(0x8, Size::Word);
    let user = mmio(0x8, Size::Word, Attrs::UNPRIVILEGED);
    let mut log = Vec::new();
    let fx = &mut Effects::new(&mut log);
    assert_eq!(
        (t.read)(&mut m, flags, user, &mut ReadMemos::off(), fx),
        Err(BusError::Denied)
    );
    assert_eq!(
        (t.read_pure)(&m, flags, user, &mut ReadMemos::off()),
        Some(Err(BusError::Denied))
    );
    assert_eq!((t.write)(&mut m, flags, user, 0, fx), Err(BusError::Denied));
    assert_eq!(guarded::writes(&m), 0);
    let check = t.check.unwrap();
    assert_eq!(
        check(&m, None, Attrs::UNPRIVILEGED, false),
        Ok(()),
        "an offset without a register"
    );
    assert_eq!(
        check(&m, Some(flags), Attrs::UNPRIVILEGED, true),
        Err(BusError::Denied)
    );
    guarded::open(&mut m);
    assert_eq!(
        check(&m, Some(flags), Attrs::UNPRIVILEGED, true),
        Ok(()),
        "opened"
    );
}

#[test]
fn the_decoding_is_the_register_blocks_under_the_models_policy() {
    type Regs = <GuardedModel as RegisterMethods>::Regs;
    let guarded = table::<GuardedModel>().locate;
    for (offset, size) in [(0x2, Size::Half), (0x1, Size::Byte), (0x4, Size::Word)] {
        assert_eq!(
            guarded(offset, size),
            locate::<Regs>(offset, size, Unmapped::RazWi),
            "{offset:#x} {size:?}"
        );
    }
    assert_eq!(guarded(0x4, Size::Word), Ok(None), "no register");
    assert_eq!(guarded(0x2, Size::Word), Err(BusError::BadAccess));
}

#[test]
fn the_register_table_is_declared_by_the_register_list() {
    // The table of a model with a check and of one without.
    let (checked, unchecked) = (table::<GuardedModel>(), table::<UncheckedModel>());
    assert_eq!((checked.extent, checked.check.is_some()), (0x10, true));
    assert_eq!((unchecked.extent, unchecked.check.is_some()), (0x10, false));
    let mut m = unchecked::Unchecked::default().create();
    assert_eq!(write(&mut m, 0x0, 0x1234), Ok(()));
    assert_eq!(
        pure(&m, 0x0, Size::Word, Attrs::PRIVILEGED),
        Some(Ok(0x1234)),
        "DATA from storage"
    );
    assert!(
        BareModel::REGISTERS.is_none(),
        "none without a register list"
    );
}

/// The hidden constructor makes a table of the fields a model author sets, without a register image; the
/// `#[model]` table adds the image's fields to it.
#[test]
fn a_table_made_by_the_constructor_has_no_register_image() {
    let dsl = table::<UncheckedModel>();
    let plain = MappedMemory::new(
        dsl.extent,
        dsl.locate,
        dsl.check,
        (dsl.read, dsl.read_pure, dsl.write, dsl.peek),
        dsl.descs,
    );
    let m = unchecked::Unchecked::default().create();
    assert_eq!((plain.extent, plain.check.is_some()), (0x10, false));
    assert_eq!(
        (plain.formulas, plain.formula_hooks, (plain.image_hooks)(&m)),
        (0, &[][..], std::borrow::Cow::Borrowed(&[][..]))
    );
    assert!((plain.image)(&m).is_none(), "no register image");
    assert!((dsl.image)(&m).is_some(), "the `#[model]` table has one");
    let load_store = ALLOW_LOAD | ALLOW_STORE;
    assert_eq!(
        *(dsl.image_hooks)(&m),
        [load_store; 3],
        "no method, no check"
    );
}

#[test]
fn the_table_hands_out_the_descriptions_of_the_instance() {
    let descs = (table::<ProbeModel>().descs)(&probe::Probe::default().create());
    let names: Vec<_> = descs.iter().map(|d| d.name).collect();
    assert_eq!(names, ["DATA", "FLAGS", "DEBUG"]);
}

#[test]
fn a_window_larger_than_the_register_list_is_the_tables_extent() {
    use crate::regs::methods::registers;
    assert_eq!(registers::<WideModel>().extent, 0x400, "the window");
    assert_eq!(
        registers::<UncheckedModel>().extent,
        0x10,
        "the list's extent"
    );
}

#[test]
fn a_table_prints_its_extent_and_whether_it_is_checked() {
    let text = format!("{:?}", table::<ProbeModel>());
    assert_eq!(text, "MappedMemory { extent: 16, checked: true, .. }");
}

#[test]
fn the_tables_read_and_write_ask_the_access_check_themselves() {
    let mut m = probe::Probe::default().create();
    let (at, user) = (at::<ProbeModel>(0x8, Size::Word), Attrs::UNPRIVILEGED);
    let read = (table::<ProbeModel>().read)(
        &mut m,
        at,
        mmio(0x8, Size::Word, user),
        &mut ReadMemos::off(),
        &mut Effects::new(&mut Vec::new()),
    );
    assert_eq!(read, Err(BusError::Denied));
    let write = (table::<ProbeModel>().write)(
        &mut m,
        at,
        mmio(0x8, Size::Word, user),
        0x100,
        &mut Effects::new(&mut Vec::new()),
    );
    assert_eq!(write, Err(BusError::Denied));
    assert_eq!(probe::written(&m), [], "no write method ran");
}

#[test]
fn one_model_takes_every_path_of_the_tables_read_and_write() {
    let mut m = forwarding::Forwarding::default().create();
    let (debug, user) = (at::<ForwardingModel>(0xC, Size::Word), Attrs::UNPRIVILEGED);
    let refused = (table::<ForwardingModel>().read)(
        &mut m,
        debug,
        mmio(0xC, Size::Word, user),
        &mut ReadMemos::off(),
        &mut Effects::new(&mut Vec::new()),
    );
    assert_eq!(refused, Err(BusError::Denied), "the check");
    let refused = (table::<ForwardingModel>().write)(
        &mut m,
        debug,
        mmio(0xC, Size::Word, user),
        1,
        &mut Effects::new(&mut Vec::new()),
    );
    assert_eq!(refused, Err(BusError::Denied), "the check");
    assert_eq!(read(&mut m, 0x0), Ok(0x55), "no alias");
    write(&mut m, 0x0, 0x66).unwrap();
    assert_eq!(read(&mut m, 0xC), Ok(0x66), "FLAGS.RW is 0: DATA");
    write(&mut m, 0xC, 0x77).unwrap();
    assert_eq!(read(&mut m, 0x0), Ok(0x77), "a write of DEBUG went to DATA");
}

#[test]
fn an_alias_to_an_offset_without_a_register_reads_0_and_drops_the_write() {
    let mut m = forwarding::Forwarding::default().create();
    write(&mut m, 0x8, 0x0020_0000).unwrap();
    assert_eq!(
        read(&mut m, 0xC),
        Ok(0),
        "FLAGS.RW is 2: 0x4 has no register"
    );
    assert_eq!(write(&mut m, 0xC, 9), Ok(()), "dropped");
    assert_eq!(read(&mut m, 0x0), Ok(0x55), "DATA unchanged");
}

#[test]
fn a_word_access_of_an_alias_to_an_offset_off_a_word_is_refused() {
    let mut m = forwarding::Forwarding::default().create();
    write(&mut m, 0x8, 0x0010_0000).unwrap();
    assert_eq!(
        read(&mut m, 0xC),
        Err(BusError::BadAccess),
        "FLAGS.RW is 1: a word at 0x2 crosses a word"
    );
    assert_eq!(write(&mut m, 0xC, 9), Err(BusError::BadAccess));
    assert_eq!(read(&mut m, 0x0), Ok(0x55), "DATA unchanged");
}

/// A register served by read methods has no word: the probe's `DATA` and `DEBUG` keep their register indices and
/// have none, so its storage is `FLAGS`'s word alone (the shape of one word), its snapshot holds that word and its
/// locks only, and a served register's stored word, under its methods, is its reset value from the register list.
#[test]
fn a_served_register_has_no_word() {
    use crate::regs::storage::StorageShape;
    type Regs = <ProbeModel as RegisterMethods>::Regs;
    /// The saved form of one word.
    #[derive(serde::Serialize)]
    struct OneWord {
        #[serde(with = "crate::serde_array")]
        words: [u32; 1],
        #[serde(with = "crate::serde_array")]
        locked: [u32; 1],
    }
    assert_eq!(<Regs as StorageShape<1>>::REGISTERS, [1], "`FLAGS`'s word");
    assert_eq!(
        [0, 1, 2].map(<Regs as RegisterBlock>::word_of),
        [None, Some(0), None]
    );
    assert_eq!(<Regs as RegisterBlock>::COUNT, 3, "every register");
    let mut m = probe::Probe::default().create();
    m.regs_mut().store_word(0, 0x0070_0000);
    let one = OneWord {
        words: [0x0070_0000],
        locked: [0],
    };
    assert_eq!(crate::state::encode(m.regs()), crate::state::encode(&one));
    assert_eq!(
        [0, 1, 2].map(|index| crate::regs::methods::stored(&m, index)),
        [0x55, 0x0070_0000, 0],
        "`DATA`'s reset value, `FLAGS`'s word, `DEBUG`'s reset value"
    );
}

/// The write request of a served register's write method merges the written lanes over the register's reset value
/// from the register list (`DATA`, reset 0x55), not over an earlier write: the register has no word.
#[test]
fn a_served_register_s_write_merges_over_the_reset_value() {
    let mut h = probe_window();
    h.write(0x1, Size::Byte, 0x12).unwrap();
    assert_eq!(h.read(0x0, Size::Word), Ok(0xC0DE_1255), "lane 1 over 0x55");
    h.write(0x0, Size::Byte, 0x34).unwrap();
    assert_eq!(
        h.read(0x0, Size::Word),
        Ok(0xC0DE_0034),
        "lane 0 over the reset value's lane 1, 0x00, not the earlier 0x12"
    );
}

/// A register with a field read method beside a read-clear field keeps its word: a read takes the method's value over
/// the stored bits, then runs the read actions, and no pure read answers it.
#[test]
fn a_field_read_method_beside_read_clear_bits_keeps_the_read_actions() {
    let mut m = viewed::Viewed::default().create();
    m.regs_mut().store_word(1, 0x0000_FF00);
    let privileged = Attrs::PRIVILEGED;
    assert_eq!(pure(&m, 0x8, Size::Word, privileged), None, "read actions");
    assert_eq!(
        read(&mut m, 0x8),
        Ok(0x0050_FF00),
        "`RW`'s method over the stored `RC`"
    );
    assert_eq!(
        read(&mut m, 0x8),
        Ok(0x0050_0000),
        "`RC` cleared after the first value"
    );
}
