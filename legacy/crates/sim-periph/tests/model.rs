//! A `#[model]` module without a machine (model.md "The model module"): the description's builder and identity,
//! the parameters, the cells' reset values, the field cells, the register accessor, and the reset kinds. The
//! tests sit in a child module of the model module, which sees `Model`'s private fields.

/// The register list of `Lamp`, as `svd2regs` emits a `<x>_regs!` macro: `CR` (`EN`, `MODE` with four values,
/// `DIV`), `SR` (`FULL` with a read method, `TC` write-1-to-clear, `ERR` read-only), `CH[4]` with `ON` and the
/// backup bit `KEEP`, `LINES` with the field array `L[8]`, and `BKP`, which survives the system reset.
macro_rules! lamp_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x2 {
                EN @ 0 rw;
                MODE @ 1:2 rw values { A = 0, B = 1, C = 2, D = 3 };
                DIV @ 8:8 rw;
            }
            SR @ 0x4 reset 0x2 {
                FULL @ 0 ro;
                TC @ 1 rw + w1c;
                ERR @ 2 ro;
            }
            CH[4] @ 0x10 stride 0x4 reset 0x0 {
                ON @ 0 rw;
                KEEP @ 1 rw survives(System);
            }
            LINES @ 0x20 reset 0x0 {
                L[8] @ 0 rw;
            }
            BKP @ 0x24 reset 0x0 survives(System) {
                DATA @ 0:32 rw;
            }
        } }
    };
}

/// A lamp with a dimmer: parameters, cells, registers, and two reset kinds.
#[sim_regs_macro::model(regs = lamp_regs)]
pub mod lamp {
    use sim_periph::{FieldWrite, State};
    use sim_regs_macro::ResetKind;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// A feature of the lamp.
    pub enum Feature {
        /// The lamp has it.
        Present,
        /// The lamp lacks it.
        Absent,
    }

    #[derive(ResetKind)]
    /// The lamp's reset kinds.
    pub enum Reset {
        /// The system reset: the backup bits survive.
        System,
        /// The backup domain reset: everything.
        Backup,
    }

    /// The lamp's description.
    pub struct Lamp {
        dimmer: Feature,
        #[default(3)]
        depth: u8,
    }

    impl Lamp {
        /// A variant helper: a builder the author can still refine.
        #[must_use]
        pub fn dimmable() -> LampBuilder<Complete> {
            Self::builder().dimmer(Feature::Present)
        }
    }

    pub struct Model {
        #[default(*self.depth * 2)]
        level: State<u8>,
        #[survives(System)]
        kept: State<u32>,
        #[default([7_u16; 40])]
        table: State<[u16; 40]>,
        seen: sim_periph::time::Stamp,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level >= 3 && *self.cr.en
        }

        #[write(CR.DIV)]
        fn div(&mut self, req: FieldWrite<LampCr, u8>) {
            if *self.dimmer == Feature::Present {
                *self.cr.div = req.written();
            }
        }

        fn status(&self) -> bool {
            self.sr().full()
        }
    }

    /// The field cells as the tests drive them: model code is where a field path becomes a cell.
    #[cfg(test)]
    impl Model {
        fn cr(&self) -> (bool, CrMode, u8) {
            (*self.cr.en, *self.cr.mode, *self.cr.div)
        }

        fn configure(&mut self) {
            *self.cr.en = true;
            *self.cr.mode = CrMode::D;
            *self.cr.div += 7;
        }

        fn status_bits(&self) -> (bool, bool) {
            (*self.sr.tc, *self.sr.err)
        }

        fn set_status(&mut self, tc: bool, err: bool) {
            *self.sr.tc = tc;
            *self.sr.err = err;
        }

        fn set_lines(&mut self, c: usize, n: usize) {
            *self.ch[c].on = true;
            *self.lines.l[n] = true;
        }

        /// Element `c` of `CH` through its view.
        fn element(&self, c: usize) -> (bool, bool) {
            let ch = &self.ch[c];
            (*ch.on, *ch.keep)
        }

        fn set_keep(&mut self, c: usize) {
            *self.ch[c].keep = true;
        }

        fn lines(&self, c: usize, n: usize) -> (bool, bool) {
            (*self.ch[c].on, *self.lines.l[n])
        }

        fn backup(&mut self) {
            *self.cr.en = true;
            *self.ch[0].on = true;
            *self.ch[0].keep = true;
            *self.bkp.data = 0xAB;
        }

        fn backed(&self) -> (bool, bool, bool, u32) {
            (
                *self.cr.en,
                *self.ch[0].on,
                *self.ch[0].keep,
                *self.bkp.data,
            )
        }

        fn enable(&mut self) {
            *self.cr.en = true;
        }

        fn div_value(&self) -> u8 {
            *self.cr.div
        }
    }

    #[cfg(test)]
    mod tests {
        use super::__hooks::Hooks;
        use super::*;
        use sim_periph::model::Description;

        fn model(d: &Lamp) -> Model {
            d.create()
        }

        /// The request of a word write of `div` to `CR.DIV` (bits 8 to 15), as the bus gives the write method.
        fn div_write(div: u8) -> sim_periph::FieldWrite<LampCr, u8> {
            let req = sim_periph::__private::AccessRequest::new(
                sim_periph::Mmio::new(0x0, sim_periph::Size::Word, sim_periph::Instant::ZERO),
                0,
                u32::MAX,
            );
            sim_periph::__private::field_write(req, u32::from(div) << 8, (0xFF00, 8))
        }

        #[test]
        fn the_builder_takes_the_parameters_in_any_order_and_build_gives_a_new_part() {
            let a = Lamp::builder().dimmer(Feature::Absent).depth(1).build();
            let b = Lamp::builder().depth(1).dimmer(Feature::Absent).build();
            assert_eq!(*model(&a).depth, 1);
            assert_eq!(*model(&b).dimmer, Feature::Absent);
            assert!(
                a.part().id() != b.part().id(),
                "two build() calls give two identities"
            );
            assert_eq!(
                *model(&Lamp::dimmable().build()).depth,
                3,
                "the default of an optional parameter"
            );
            assert_eq!(Lamp::NAME, "Lamp");
            assert_eq!(a.extent(), Some(0x28));
            assert_eq!(
                format!("{a:?} {:?}", Lamp::builder()),
                "Lamp { .. } LampBuilder { .. }"
            );
        }

        #[test]
        fn a_cell_takes_its_reset_value_from_its_default_which_reads_the_parameters() {
            let m = model(&Lamp::dimmable().depth(5).build());
            assert_eq!(*m.level, 10);
            assert_eq!(*m.kept, 0, "without #[default]: T::default()");
            assert_eq!(m.table[39], 7, "State<[T; 40]>");
            assert_eq!(*m.seen, None);
        }

        #[test]
        fn field_cells_read_and_write_their_bits() {
            let mut m = model(&Lamp::dimmable().build());
            assert_eq!(m.cr(), (false, CrMode::B, 0), "the SVD reset values");
            m.configure();
            assert_eq!(m.cr(), (true, CrMode::D, 7));
            assert_eq!(
                m.status_bits(),
                (true, false),
                "TC and the read-only ERR read their reset values"
            );
        }

        #[test]
        fn an_element_view_sees_only_its_element() {
            let mut m = model(&Lamp::dimmable().build());
            m.set_lines(2, 0);
            assert_eq!(m.element(2), (true, false), "ON of element 2");
            m.set_keep(2);
            assert_eq!(m.element(2), (true, true), "KEEP of element 2");
            assert_eq!(
                (m.element(1), m.element(3)),
                ((false, false), (false, false))
            );
            m.set_keep(3);
            assert_eq!(
                m.element(2),
                (true, true),
                "a write of element 3 isn't element 2's"
            );
        }

        #[test]
        fn array_fields_take_their_index() {
            let mut m = model(&Lamp::dimmable().build());
            m.set_lines(2, 5);
            assert_eq!(m.lines(2, 5), (true, true));
            assert_eq!(m.lines(1, 4), (false, false));
            assert_eq!(m.lines(3, 6), (false, false));
        }

        /// The bus write of `value` to `SR` (offset 0x4).
        fn write_sr(m: &mut Model, value: u32) {
            use sim_periph::__private::MappedMemory;
            use sim_periph::model::{Effects, ModelDef};
            use sim_periph::{Mmio, Size};
            let table: MappedMemory<Model> = <Model as ModelDef>::REGISTERS.expect("registers");
            let at = (table.locate)(0x4, Size::Word)
                .expect("a register")
                .expect("a register");
            let mmio = Mmio::new(0x4, Size::Word, sim_types::Instant::ZERO);
            let mut warnings = Vec::new();
            let mut fx = Effects::new(&mut warnings);
            assert_eq!((table.write)(m, at, mmio, value, &mut fx), Ok(()));
        }

        #[test]
        fn a_w1c_field_set_by_assignment_is_cleared_by_the_bus() {
            let mut m = model(&Lamp::dimmable().build());
            assert_eq!(m.status_bits(), (true, false), "TC is set from reset");
            m.set_status(false, false);
            assert_eq!(m.status_bits(), (false, false), "cleared by assignment");
            m.set_status(true, false);
            write_sr(&mut m, 0);
            assert_eq!(
                m.status_bits(),
                (true, false),
                "set by assignment, kept by a 0"
            );
            write_sr(&mut m, 0b10);
            assert_eq!(
                m.status_bits(),
                (false, false),
                "cleared by a bus write of 1"
            );
        }

        #[test]
        fn an_ro_field_is_set_by_assignment_only() {
            let mut m = model(&Lamp::dimmable().build());
            m.set_status(true, true);
            assert_eq!(m.status_bits(), (true, true), "ERR set by assignment");
            write_sr(&mut m, 0);
            assert_eq!(m.status_bits(), (true, true), "a bus write leaves it");
            m.set_status(true, false);
            write_sr(&mut m, 0b100);
            assert_eq!(
                m.status_bits(),
                (true, false),
                "cleared by assignment, not set by the bus"
            );
        }

        #[test]
        fn read_and_write_methods_run_through_the_hidden_trait() {
            let mut m = model(&Lamp::dimmable().build());
            Hooks::div(&mut m, div_write(9));
            assert_eq!(m.div_value(), 9, "the write method stored it");
            let mut off = model(&Lamp::builder().dimmer(Feature::Absent).build());
            Hooks::div(&mut off, div_write(9));
            assert_eq!(
                off.div_value(),
                0,
                "a write method that stores nothing leaves the field"
            );
            *m.level = 4;
            assert!(!m.status());
            m.enable();
            assert!(
                m.status(),
                "the accessor reads the field through its read method"
            );
            assert!(Hooks::full(&m));
        }

        #[test]
        fn a_reset_keeps_what_survives_its_kind() {
            let mut m = model(&Lamp::dimmable().build());
            *m.level = 1;
            *m.kept = 5;
            m.backup();
            m.seen.record();
            m.reset(Reset::System);
            assert_eq!((*m.level, *m.kept), (6, 5));
            assert_eq!(m.backed(), (false, false, true, 0xAB));
            assert_eq!(*m.seen, None);
            m.reset(Reset::Backup);
            assert_eq!(*m.kept, 0);
            assert_eq!(m.backed(), (false, false, false, 0));
        }

        #[test]
        fn the_reset_kinds_are_ordered_and_indexed() {
            use sim_periph::model::ResetKind;
            assert_eq!(Reset::ALL, &[Reset::System, Reset::Backup]);
            assert_eq!(Reset::Backup.index(), 1);
            assert!(Reset::System < Reset::Backup);
            assert_eq!(format!("{:?}", Reset::Backup), "Backup");
        }

        #[test]
        fn a_reset_of_either_kind_allocates_nothing() {
            let mut m = model(&Lamp::dimmable().build());
            m.configure();
            m.reset(Reset::System);
            let info = allocation_counter::measure(|| {
                for _ in 0..100 {
                    m.configure();
                    m.reset(Reset::System);
                    m.configure();
                    m.reset(Reset::Backup);
                }
            });
            assert_eq!(info.count_total, 0, "{info:?}");
            assert_eq!(m.cr(), (false, CrMode::B, 0), "the reset ran");
        }
    }
}

/// A counter without registers.
#[sim_regs_macro::model]
pub mod bare {
    use sim_periph::State;

    /// The counter's description.
    pub struct Bare {}

    struct Model {
        count: State<u8>,
    }

    impl Model {
        /// Counts, and resets at 3.
        fn bump(&mut self) {
            *self.count += 1;
            if *self.count > 2 {
                self.reset();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::model::Description;

        #[test]
        fn a_model_without_registers_resets_everything() {
            let mut m = Bare::default().create();
            assert_eq!(Bare::default().extent(), None);
            m.bump();
            m.bump();
            assert_eq!(*m.count, 2);
            m.bump();
            assert_eq!(*m.count, 0);
        }
    }
}

/// The register list of `Pump`: `CTRL` (`GO` storage, `SPEED` with a write method), `STAT` (`BUSY` and `LEVEL` with
/// read views, `DONE` write-1-to-clear storage), `DATA` with a read action, `CMD` with a write method, `CNT` read as
/// a timeline, the array `ID[2]` with a read method, `PINS` with the field array `P[4]`, `EVT`
/// with a read-clear field, `KEY` with a write method that answers a `Reply`, and `WARN` with a view that warns.
macro_rules! pump_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTRL @ 0x0 reset 0x0 {
                GO @ 0 rw;
                SPEED @ 4:4 rw;
            }
            STAT @ 0x4 reset 0x1000 {
                BUSY @ 0 ro;
                LEVEL @ 4:8 ro;
                DONE @ 12 rw + w1c;
            }
            DATA @ 0x8 reset 0x0 {
                VALUE @ 0:16 ro;
            }
            CMD @ 0xC reset 0x0 {
                ARG @ 0:32 rw;
            }
            CNT @ 0x10 reset 0x0 {
                COUNT @ 0:32 ro;
            }
            ID[2] @ 0x14 stride 0x4 reset 0x0 {
                ID @ 0:32 ro;
            }
            PINS @ 0x1C reset 0x0 {
                P[4] @ 0 ro;
            }
            EVT @ 0x20 reset 0x0 {
                HIT @ 0 rw + rc;
            }
            KEY @ 0x24 reset 0x0 {
                KEY @ 0:32 wo;
            }
            WARN @ 0x28 reset 0x0 {
                LEVEL @ 0:8 ro;
            }
        } }
    };
}

/// A pump whose registers the bus reaches through read and write methods of every form.
#[sim_regs_macro::model(regs = pump_regs)]
pub mod pump {
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, FieldWrite, State, Warning};

    /// The pump's description.
    pub struct Pump {}

    struct Model {
        fifo: State<Vec<u16>>,
        level: State<u8>,
        commands: State<Vec<u32>>,
        pins: State<u8>,
    }

    impl Model {
        #[write(CTRL.SPEED)]
        fn speed(&mut self, fx: &mut Effects, req: FieldWrite<PumpCtrl, u8>) {
            let speed = req.written();
            if speed > 10 {
                fx.warn(Warning::Model {
                    model: "Pump",
                    name: "TooFast",
                });
            } else {
                *self.ctrl.speed = speed;
            }
        }

        #[read(STAT.BUSY)]
        fn busy(&self) -> bool {
            !self.fifo.is_empty()
        }

        #[read(STAT.LEVEL)]
        fn level(&self) -> Result<u8, BusError> {
            if *self.level == 0xFF {
                Err(BusError::Denied)
            } else {
                Ok(*self.level)
            }
        }

        #[read(DATA)]
        fn pop(&mut self, fx: &mut Effects) -> u32 {
            let head = self.fifo.first().copied();
            if head.is_none() {
                fx.warn(Warning::Model {
                    model: "Pump",
                    name: "Empty",
                });
            } else {
                self.fifo.remove(0);
            }
            u32::from(head.unwrap_or(0))
        }

        #[write(CMD)]
        fn command(&mut self, req: PumpCmdWrite) -> Result<(), BusError> {
            let arg = req.written().bits();
            if arg == 0 {
                return Err(BusError::Denied);
            }
            self.commands.push(arg);
            Ok(())
        }

        #[read(CNT)]
        fn count(&self) -> impl Timeline<Value = u32> {
            Step::now(u32::from(*self.level) + 100)
        }

        #[read(ID[n])]
        fn id(&self, n: usize) -> Reply<u32, BusError> {
            if n == 0 {
                Reply::ok(0xC0DE)
            } else {
                Reply::err(BusError::BadAccess)
            }
        }

        #[read(PINS.P[n])]
        fn pin(&self, n: usize) -> bool {
            *self.pins & (1 << n) != 0
        }

        #[read(WARN.LEVEL)]
        fn warned(&self, fx: &mut Effects) -> u8 {
            fx.warn(Warning::Model {
                model: "Pump",
                name: "Watched",
            });
            *self.level
        }

        #[write(KEY.KEY)]
        fn key(&mut self, req: FieldWrite<PumpKey, u32>) -> Reply<(), BusError> {
            if req.written() == 0x5A {
                Reply::ok(())
            } else {
                Reply::err(BusError::Denied)
            }
        }
    }

    #[cfg(test)]
    impl Model {
        fn fill(&mut self, items: &[u16], level: u8, pins: u8) {
            self.fifo.extend_from_slice(items);
            *self.level = level;
            *self.pins = pins;
        }

        fn ctrl(&self) -> (bool, u8) {
            (*self.ctrl.go, *self.ctrl.speed)
        }

        fn done(&self) -> bool {
            *self.stat.done
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::__private::MappedMemory;
        use sim_periph::model::{Description, ModelDef};
        use sim_periph::regs::Access;
        use sim_periph::{Mmio, ReadMemos, Response, Size};
        use sim_types::Instant;

        fn table() -> MappedMemory<Model> {
            <Model as ModelDef>::REGISTERS.expect("a model with registers has a table")
        }

        fn at(offset: u32, size: Size) -> (Access, Mmio) {
            let located = (table().locate)(offset, size).expect("a register");
            (
                located.expect("a register"),
                Mmio::new(offset, size, Instant::ZERO),
            )
        }

        fn read(m: &mut Model, offset: u32, warnings: &mut Vec<Warning>) -> Response {
            let (acc, mmio) = at(offset, Size::Word);
            (table().read)(
                m,
                acc,
                mmio,
                &mut ReadMemos::off(),
                &mut Effects::new(warnings),
            )
        }

        fn write(
            m: &mut Model,
            offset: u32,
            size: Size,
            value: u32,
        ) -> (Result<(), BusError>, Vec<Warning>) {
            let mut warnings = Vec::new();
            let (acc, mmio) = at(offset, size);
            let result = (table().write)(m, acc, mmio, value, &mut Effects::new(&mut warnings));
            (result, warnings)
        }

        fn pure(m: &Model, offset: u32) -> Option<Response> {
            let (acc, mmio) = at(offset, Size::Word);
            (table().read_pure)(m, acc, mmio, &mut ReadMemos::off())
        }

        fn peek(m: &Model, offset: u32) -> Option<u32> {
            let (acc, mmio) = at(offset, Size::Word);
            (table().peek)(m, acc, mmio)
        }

        #[test]
        fn the_table_covers_the_register_block() {
            let t = table();
            assert_eq!(t.extent, 0x2C);
            assert!(t.check.is_none());
            assert_eq!((t.descs)(&Pump::default().create()).len(), 11);
            assert_eq!(
                sim_periph::__private::registers::<Model>().extent,
                0x2C,
                "the table at run time"
            );
        }

        #[test]
        fn field_read_views_merge_into_the_stored_word() {
            let mut m = Pump::default().create();
            m.fill(&[1], 0x2A, 0);
            let mut warnings = Vec::new();
            assert_eq!(read(&mut m, 0x4, &mut warnings), Ok(0x1000 | 0x2A0 | 1));
            assert_eq!(pure(&m, 0x4), Some(Ok(0x12A1)), "a read of views is pure");
            assert_eq!(peek(&m, 0x4), Some(0x12A1));
            m.fill(&[], 0xFF, 0);
            assert_eq!(
                read(&mut m, 0x4, &mut warnings),
                Err(BusError::Denied),
                "a Result's error"
            );
            assert_eq!(peek(&m, 0x4), None, "a failed view has no peek");
            assert_eq!(warnings, []);
        }

        #[test]
        fn a_read_action_runs_with_effects_and_is_never_pure() {
            let mut m = Pump::default().create();
            m.fill(&[7, 8], 0, 0);
            let mut warnings = Vec::new();
            assert_eq!(pure(&m, 0x8), None);
            assert_eq!(peek(&m, 0x8), None);
            assert_eq!(read(&mut m, 0x8, &mut warnings), Ok(7));
            assert_eq!(read(&mut m, 0x8, &mut warnings), Ok(8));
            assert_eq!(read(&mut m, 0x8, &mut warnings), Ok(0));
            assert_eq!(
                warnings,
                [Warning::Model {
                    model: "Pump",
                    name: "Empty"
                }]
            );
        }

        /// A view that warns (register-dsl.md "Register methods") warns on each read outside an instance, has no
        /// pure read, and a tool's peek reads its value without a warning.
        #[test]
        fn a_view_that_warns_warns_on_each_read_and_its_peek_warns_nothing() {
            let mut m = Pump::default().create();
            m.fill(&[], 9, 0);
            let mut warnings = Vec::new();
            assert_eq!(pure(&m, 0x28), None);
            assert_eq!(peek(&m, 0x28), Some(9));
            assert_eq!(read(&mut m, 0x28, &mut warnings), Ok(9));
            assert_eq!(read(&mut m, 0x28, &mut warnings), Ok(9));
            let watched = Warning::Model {
                model: "Pump",
                name: "Watched",
            };
            assert_eq!(warnings, [watched; 2]);
        }

        #[test]
        fn a_timeline_answers_its_value_at_the_access() {
            let mut m = Pump::default().create();
            m.fill(&[], 5, 0);
            assert_eq!(read(&mut m, 0x10, &mut Vec::new()), Ok(105));
        }

        #[test]
        fn a_method_on_an_array_takes_the_elements_index() {
            let mut m = Pump::default().create();
            m.fill(&[], 0, 0b1010);
            let mut warnings = Vec::new();
            assert_eq!(read(&mut m, 0x14, &mut warnings), Ok(0xC0DE), "Reply::ok");
            assert_eq!(
                read(&mut m, 0x18, &mut warnings),
                Err(BusError::BadAccess),
                "Reply::err"
            );
            assert_eq!(
                read(&mut m, 0x1C, &mut warnings),
                Ok(0b1010),
                "one call per field element"
            );
        }

        #[test]
        fn a_write_stores_by_the_field_modes_and_leaves_method_fields_to_their_methods() {
            let mut m = Pump::default().create();
            assert_eq!(write(&mut m, 0x0, Size::Word, 0x51), (Ok(()), Vec::new()));
            assert_eq!(m.ctrl(), (true, 5), "GO by storage, SPEED by its method");
            let (result, warnings) = write(&mut m, 0x0, Size::Word, 0xC0);
            assert_eq!(result, Ok(()));
            assert_eq!(
                warnings,
                [Warning::Model {
                    model: "Pump",
                    name: "TooFast"
                }]
            );
            assert_eq!(
                m.ctrl(),
                (false, 5),
                "a write method that stores nothing keeps the field"
            );
            assert_eq!(write(&mut m, 0x1, Size::Byte, 0xFF).0, Ok(()));
            assert_eq!(
                m.ctrl(),
                (false, 5),
                "a write that misses SPEED's lanes calls no method"
            );
        }

        #[test]
        fn a_write_one_to_clear_field_clears_on_a_write_of_one() {
            let mut m = Pump::default().create();
            assert!(m.done(), "DONE is set from reset");
            assert_eq!(write(&mut m, 0x4, Size::Word, 0x1000).0, Ok(()));
            assert!(!m.done(), "a write-1-to-clear field clears");
        }

        #[test]
        fn a_register_write_method_takes_the_written_word_and_answers_its_error() {
            let mut m = Pump::default().create();
            assert_eq!(write(&mut m, 0xC, Size::Word, 9).0, Ok(()));
            assert_eq!(write(&mut m, 0xC, Size::Word, 0).0, Err(BusError::Denied));
            assert_eq!(*m.commands, [9]);
            assert_eq!(peek(&m, 0xC), Some(0), "the method stored nothing");
        }

        #[test]
        fn a_register_without_methods_reads_its_storage_and_its_read_actions() {
            let mut m = Pump::default().create();
            assert_eq!(write(&mut m, 0x0, Size::Word, 0x1).0, Ok(()));
            assert_eq!(pure(&m, 0x0), Some(Ok(1)), "storage reads purely");
            assert_eq!(read(&mut m, 0x0, &mut Vec::new()), Ok(1));
            assert_eq!(write(&mut m, 0x20, Size::Word, 0x1).0, Ok(()));
            assert_eq!(pure(&m, 0x20), None, "a read-clear field's read isn't pure");
            assert_eq!(read(&mut m, 0x20, &mut Vec::new()), Ok(1));
            assert_eq!(
                read(&mut m, 0x20, &mut Vec::new()),
                Ok(0),
                "the read cleared it"
            );
        }

        #[test]
        fn a_field_write_method_answers_its_reply() {
            let mut m = Pump::default().create();
            assert_eq!(write(&mut m, 0x24, Size::Word, 0x5A).0, Ok(()));
            assert_eq!(
                write(&mut m, 0x24, Size::Word, 0x1).0,
                Err(BusError::Denied)
            );
        }
    }
}

/// The register list of `Gate`: `SEC` with a read view that takes its request, the array `WIN[2]` with one that
/// takes the request and the index, `GATE_TX` with a write action that takes the request and the word, `STAT` with
/// a field read view that takes the request, beside the cells `EN` and `COUNT`, `FLD` with a field write method that
/// takes its field request (`WIDE`) beside a cell (`TOP`), `PROBE` with a field read action that takes its field
/// request, `HOLD` with a register write method that stores what its write request brings, and `FLAG` with a
/// field write method that assigns its read-only `DONE`.
macro_rules! gate_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SEC @ 0x0 reset 0x0 {
                VALUE @ 0:32 ro;
            }
            WIN[2] @ 0x4 stride 0x4 reset 0x0 {
                VALUE @ 0:32 ro;
            }
            GATE_TX @ 0xC reset 0x0 {
                DATA @ 0:32 rw;
            }
            STAT @ 0x10 reset 0x0 {
                OPEN @ 0 ro;
                EN @ 1 rw;
                COUNT @ 4:12 rw;
            }
            FLD @ 0x14 reset 0x0 {
                WIDE @ 0:16 rw;
                TOP @ 16:16 rw;
            }
            PROBE @ 0x18 reset 0x0 {
                SEEN @ 0 ro;
            }
            HOLD @ 0x1C reset 0x0 {
                V @ 0:32 rw;
            }
            FLAG @ 0x20 reset 0x0 {
                GO @ 0 rw;
                DONE @ 1 ro;
            }
        } }
    };
}

/// A gate whose read and write methods take their register's request: the access's attributes, size, and lanes.
#[sim_regs_macro::model(regs = gate_regs)]
pub mod gate {
    use sim_periph::access::{MasterPort, NeutralAttrs};
    use sim_periph::model::Effects;
    use sim_periph::{Attrs, FieldRead, FieldWrite, Size, State, Warning};

    /// The gate's description.
    pub struct Gate {}

    struct Model {
        /// Per send: the size's bytes, the word, and the lanes.
        sent: State<Vec<(u32, u32, u32)>>,
        /// Per write of `FLD.WIDE`: its value, the written register's word and `TOP`, and the lanes.
        fields: State<Vec<(u16, u32, u16, u32)>>,
        /// Per read of `PROBE.SEEN`: the size's bytes and the lanes.
        probes: State<Vec<(u32, u32)>>,
        /// Per write of `HOLD`: the written word.
        held: State<Vec<u32>>,
        /// Per write of `FLAG.GO`: `DONE` before and after its assignment, as the method reads it.
        done: State<Vec<(bool, bool)>>,
        /// Per write of `FLD.WIDE` and read of `PROBE.SEEN`: the field request's master port and privilege.
        issued: State<Vec<(MasterPort, u8)>>,
    }

    /// The master port and privilege of a field request, from its `master()` and its `attrs()`.
    fn issued(master: MasterPort, attrs: NeutralAttrs) -> (MasterPort, u8) {
        (master, attrs.privilege)
    }

    /// The bytes of `size`.
    fn bytes(size: Size) -> u32 {
        size.bytes()
    }

    impl Model {
        #[read(SEC)]
        fn sec(&self, req: GateSecRequest) -> u32 {
            if req.attrs().is_privileged() {
                0x5EC0 | bytes(req.size())
            } else {
                0
            }
        }

        #[read(WIN[n])]
        fn window(&self, req: GateWinRequest, n: usize) -> u32 {
            if n == 0 { 0x100 } else { req.lanes() }
        }

        #[write(GATE_TX)]
        fn send(&mut self, fx: &mut Effects, req: GateTxWrite) {
            if *req.attrs() == sim_periph::access::NeutralAttrs::DEBUG {
                fx.warn(Warning::Model {
                    model: "Gate",
                    name: "DebugSend",
                });
            }
            self.sent
                .push((bytes(req.size()), req.written().bits(), req.lanes()));
            *self.stat.count += 1;
        }

        #[read(STAT.OPEN)]
        fn open(&self, req: FieldRead<GateStat>) -> bool {
            req.attrs().is_privileged() && *self.stat.en
        }

        #[write(FLD.WIDE)]
        fn wide(&mut self, req: FieldWrite<GateFld, u16>) {
            let register = req.register();
            self.issued.push(issued(req.master(), *req.attrs()));
            self.fields
                .push((req.written(), register.bits(), register.top(), req.lanes()));
            *self.fld.wide = req.written();
        }

        #[read(PROBE.SEEN)]
        fn probe(&mut self, req: FieldRead<GateProbe>) -> bool {
            self.probes.push((bytes(req.size()), req.lanes()));
            self.issued.push(issued(req.master(), *req.attrs()));
            true
        }

        #[write(HOLD)]
        fn hold(&mut self, req: GateHoldWrite) {
            self.held.push(req.written().bits());
            *self.hold.v = req.written().v();
        }

        #[write(FLAG.GO)]
        fn go(&mut self, req: FieldWrite<GateFlag, bool>) {
            let before = *self.flag.done;
            *self.flag.done = req.written();
            self.done.push((before, *self.flag.done));
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::__private::MappedMemory;
        use sim_periph::model::{Description, ModelDef};
        use sim_periph::{Mmio, ReadMemos, Response};
        use sim_types::{Instant, track};

        /// A model without a view that warns has none to read.
        #[test]
        fn a_model_without_a_view_that_warns_reads_none_through_it() {
            use sim_periph::__private::{AccessRequest, FieldBits, RegisterMethods};
            let m = Gate::default().create();
            let req = AccessRequest::new(Mmio::new(0x0, Size::Word, Instant::ZERO), 0, u32::MAX);
            let (mut warnings, mut bits) = (Vec::new(), Vec::new());
            let fx = &mut Effects::new(&mut warnings);
            assert_eq!(
                FieldBits::raise(&mut bits, fx, |fx, raised| m
                    .read_warning_view(req, fx, raised, &mut None)),
                None
            );
            assert_eq!(<Model as RegisterMethods>::WARNS, [] as [bool; 0]);
        }

        fn table() -> MappedMemory<Model> {
            <Model as ModelDef>::REGISTERS.expect("a model with registers has a table")
        }

        fn access(offset: u32, size: Size, attrs: Attrs) -> (sim_periph::regs::Access, Mmio) {
            let located = (table().locate)(offset, size).expect("a register");
            (
                located.expect("a register"),
                Mmio::new(offset, size, Instant::ZERO).with(attrs),
            )
        }

        fn read(m: &mut Model, offset: u32, size: Size, attrs: Attrs) -> Response {
            let (acc, mmio) = access(offset, size, attrs);
            (table().read)(
                m,
                acc,
                mmio,
                &mut ReadMemos::off(),
                &mut Effects::new(&mut Vec::new()),
            )
        }

        /// The pure read of `offset` in a frame: its answer, and whether it read something unmemoizable.
        fn recorded(m: &Model, offset: u32) -> (Option<Response>, bool) {
            let (acc, mmio) = access(offset, Size::Word, Attrs::PRIVILEGED);
            let (value, _, recorded) =
                track::frame(track::RowPlace::UNPLACED, &mut Vec::new(), || {
                    (table().read_pure)(m, acc, mmio, &mut ReadMemos::off())
                });
            (value, recorded.unknown)
        }

        #[test]
        fn a_read_method_reads_the_attributes_and_size_of_its_request() {
            let mut m = Gate::default().create();
            assert_eq!(read(&mut m, 0x0, Size::Word, Attrs::PRIVILEGED), Ok(0x5EC4));
            assert_eq!(read(&mut m, 0x0, Size::Half, Attrs::PRIVILEGED), Ok(0x5EC2));
            assert_eq!(read(&mut m, 0x0, Size::Word, Attrs::UNPRIVILEGED), Ok(0));
            let (acc, mmio) = access(0x0, Size::Word, Attrs::DEBUG);
            assert_eq!(
                (table().peek)(&m, acc, mmio),
                Some(0x5EC4),
                "a peek has its request too"
            );
        }

        #[test]
        fn an_array_read_method_takes_the_element_index_after_the_request() {
            let mut m = Gate::default().create();
            assert_eq!(read(&mut m, 0x4, Size::Word, Attrs::PRIVILEGED), Ok(0x100));
            assert_eq!(
                read(&mut m, 0x8, Size::Word, Attrs::PRIVILEGED),
                Ok(u32::MAX)
            );
            assert_eq!(
                read(&mut m, 0xA, Size::Half, Attrs::PRIVILEGED),
                Ok(0xFFFF),
                "the upper half's lanes, read back at the access's own lanes"
            );
        }

        #[test]
        fn the_request_is_a_recorded_read() {
            let m = Gate::default().create();
            assert_eq!(
                recorded(&m, 0x4),
                (Some(Ok(0x100)), false),
                "the request unread"
            );
            assert_eq!(
                recorded(&m, 0x8),
                (Some(Ok(u32::MAX)), true),
                "its lanes read"
            );
            assert_eq!(
                recorded(&m, 0x0),
                (Some(Ok(0x5EC4)), true),
                "its attributes read"
            );
        }

        #[test]
        fn a_write_method_takes_the_request_and_the_word() {
            let mut m = Gate::default().create();
            let mut warnings = Vec::new();
            for (size, attrs, value) in [
                (Size::Byte, Attrs::PRIVILEGED, 0x11),
                (Size::Word, Attrs::DEBUG, 0x2233_4455),
            ] {
                let (acc, mmio) = access(0xC, size, attrs);
                let mut fx = Effects::new(&mut warnings);
                assert_eq!((table().write)(&mut m, acc, mmio, value, &mut fx), Ok(()));
            }
            assert_eq!(*m.sent, [(1, 0x11, 0xFF), (4, 0x2233_4455, u32::MAX)]);
            assert_eq!(
                read(&mut m, 0x10, Size::Word, Attrs::UNPRIVILEGED),
                Ok(2 << 4),
                "COUNT counts the sends"
            );
            assert_eq!(
                warnings,
                [Warning::Model {
                    model: "Gate",
                    name: "DebugSend"
                }]
            );
        }

        #[test]
        fn a_field_read_method_takes_the_request() {
            let mut m = Gate::default().create();
            let (acc, mmio) = access(0x10, Size::Word, Attrs::PRIVILEGED);
            let mut warnings = Vec::new();
            let mut fx = Effects::new(&mut warnings);
            assert_eq!((table().write)(&mut m, acc, mmio, 0x2, &mut fx), Ok(()));
            assert_eq!(read(&mut m, 0x10, Size::Word, Attrs::PRIVILEGED), Ok(0x3));
            assert_eq!(read(&mut m, 0x10, Size::Word, Attrs::UNPRIVILEGED), Ok(0x2));
        }

        /// The write of `value` with `size` at `offset`, privileged.
        fn write(m: &mut Model, offset: u32, size: Size, value: u32) {
            let (acc, mmio) = access(offset, size, Attrs::PRIVILEGED);
            let mut warnings = Vec::new();
            let mut fx = Effects::new(&mut warnings);
            assert_eq!((table().write)(m, acc, mmio, value, &mut fx), Ok(()));
        }

        #[test]
        fn field_write_gives_its_value_and_register() {
            let mut m = Gate::default().create();
            write(&mut m, 0x14, Size::Word, 0x1234_5678);
            assert_eq!(*m.fields, [(0x5678, 0x1234_5678, 0x1234, u32::MAX)]);
            assert_eq!(
                read(&mut m, 0x14, Size::Word, Attrs::PRIVILEGED),
                Ok(0x1234_5678),
                "the method stored WIDE, the storage TOP"
            );
        }

        /// A field read method and a field write method read the master port that issued the access and its
        /// attributes without the master (`OD4-21`).
        #[test]
        fn field_requests_give_master_and_neutral_attrs() {
            let mut m = Gate::default().create();
            let user = Attrs {
                master: sim_periph::MasterId::with_port(3, 1),
                ..Attrs::UNPRIVILEGED
            };
            let (acc, mmio) = access(0x14, Size::Word, user);
            let mut warnings = Vec::new();
            let mut fx = Effects::new(&mut warnings);
            assert_eq!((table().write)(&mut m, acc, mmio, 0x5, &mut fx), Ok(()));
            assert_eq!(read(&mut m, 0x18, Size::Word, Attrs::PRIVILEGED), Ok(1));
            let unprivileged = NeutralAttrs::UNPRIVILEGED.privilege;
            assert_eq!(
                *m.issued,
                [
                    (MasterPort::from_parts(3, 1), unprivileged),
                    (MasterPort::from_parts(0, 0), NeutralAttrs::PRIVILEGE)
                ],
                "the write's port 1 of slot 3, unprivileged; the read's port 0 of slot 0, privileged"
            );
        }

        #[test]
        fn field_read_gives_size_and_lanes() {
            let mut m = Gate::default().create();
            assert_eq!(read(&mut m, 0x19, Size::Byte, Attrs::PRIVILEGED), Ok(0));
            assert_eq!(read(&mut m, 0x18, Size::Word, Attrs::PRIVILEGED), Ok(1));
            assert_eq!(*m.probes, [(1, 0x0000_FF00), (4, u32::MAX)]);
        }

        #[test]
        fn lanes_is_the_bit_mask_in_register_position() {
            let mut m = Gate::default().create();
            write(&mut m, 0xD, Size::Byte, 0xAB);
            write(&mut m, 0x15, Size::Byte, 0xCD);
            write(&mut m, 0x17, Size::Byte, 0xEF);
            assert_eq!(m.sent[0].2, 0x0000_FF00, "the register write request");
            assert_eq!(
                m.fields.iter().map(|f| f.3).collect::<Vec<_>>(),
                [0x0000_FF00],
                "the field write request"
            );
        }

        #[test]
        fn a_partial_lane_field_write_is_lane_merged() {
            let mut m = Gate::default().create();
            write(&mut m, 0x14, Size::Word, 0xABCD);
            write(&mut m, 0x14, Size::Byte, 0x12);
            assert_eq!(m.fields[1], (0xAB12, 0xAB12, 0, 0x0000_00FF));
            assert_eq!(
                read(&mut m, 0x14, Size::Word, Attrs::PRIVILEGED),
                Ok(0xAB12)
            );
        }

        /// The one merge of both requests: a byte write to lane 1 brings the stored word's other lanes.
        #[test]
        fn a_register_write_request_is_lane_merged() {
            let mut m = Gate::default().create();
            write(&mut m, 0x1C, Size::Word, 0x1234_5678);
            write(&mut m, 0x1D, Size::Byte, 0xAB);
            assert_eq!(*m.held, [0x1234_5678, 0x1234_AB78], "the register request");
            write(&mut m, 0x14, Size::Word, 0x1234_5678);
            write(&mut m, 0x15, Size::Byte, 0xAB);
            assert_eq!(
                m.fields[1],
                (0xAB78, 0x1234_AB78, 0x1234, 0x0000_FF00),
                "the field request"
            );
        }

        /// H6: a field write method's assignment to a field of its own register, read-only on the bus, joins the
        /// write's pending word: the method still reads the value from before the write, the write's end stores it.
        #[test]
        fn an_assignment_in_a_write_method_joins_the_pending_word() {
            let mut m = Gate::default().create();
            write(&mut m, 0x20, Size::Word, 0x1);
            assert_eq!(*m.done, [(false, false)], "the value from before the write");
            assert_eq!(
                read(&mut m, 0x20, Size::Word, Attrs::PRIVILEGED),
                Ok(0b10),
                "DONE set"
            );
        }

        #[test]
        fn a_request_shows_its_access() {
            let (acc, mmio) = access(0x0, Size::Word, Attrs::PRIVILEGED);
            let req = GateSecRequest(sim_periph::__private::AccessRequest::new(
                mmio,
                acc.index(),
                acc.lanes(),
            ));
            let copy = req;
            assert!(format!("{copy:?}").starts_with("GateSecRequest(AccessRequest { size: Word"));
        }
    }
}

/// The register list of `Log`: one register `CR` with `EN`.
macro_rules! log_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 {
                EN @ 0 rw;
            }
        } }
    };
}

/// A log with an array cell of 40 entries, a plain cell, a stamp, a group of cells, and a register field: what a
/// snapshot visits.
#[sim_regs_macro::model(regs = log_regs)]
pub mod log {
    use sim_periph::{Each, PortNumber, SimDuration, Stamp, State};

    /// A channel of the log.
    pub type Chan = PortNumber<0, 2>;

    /// The log's description.
    pub struct Log {}

    struct Model {
        #[default([0; 40])]
        entries: State<[u16; 40]>,
        next: State<u8>,
        seen: Stamp,
        #[default(1)]
        per: Each<Chan, State<u16>>,
    }

    impl Model {
        /// Logs `value` and stamps it, and adds it to channel `chan`.
        fn log(&mut self, value: u16, chan: Chan) {
            let at = usize::from(*self.next);
            self.entries[at] = value;
            *self.next += 1;
            *self.cr.en = true;
            self.seen.record_after(SimDuration::from_ps(7));
            *self.per[chan] += value;
        }
    }

    #[cfg(test)]
    impl Model {
        fn enabled(&self) -> bool {
            *self.cr.en
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde::Serialize;
        use serde::de::DeserializeOwned;
        use sim_periph::__private::RegisterBlock;
        use sim_periph::model::{CellReader, Description, ModelCellVisitor, ModelDef};
        use sim_periph::{Cells, Instant};

        /// A test snapshot: each visited cell as a JSON value, in visit order, and what each visit was.
        #[derive(Default)]
        struct Save {
            values: Vec<serde_json::Value>,
            visits: Vec<&'static str>,
        }

        impl CellReader for Save {
            fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(
                &mut self,
                cell: &State<T>,
            ) {
                self.values
                    .push(serde_json::to_value(&**cell).expect("a cell serializes"));
                self.visits.push("cell");
            }

            fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
                &mut self,
                cell: &State<[T; N]>,
            ) {
                let value = sim_periph::serde_array::serialize(cell, serde_json::value::Serializer);
                self.values.push(value.expect("an array cell serializes"));
                self.visits.push("array");
            }

            fn stamp(&mut self, stamp: &Stamp) {
                self.values
                    .push(serde_json::to_value(stamp).expect("a stamp serializes"));
                self.visits.push("stamp");
            }

            fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
                &mut self,
                store: &sim_periph::model::noted::NotedLines<T>,
            ) {
                self.values
                    .push(serde_json::to_value(store).expect("a noted store serializes"));
                self.visits.push("noted");
            }

            fn stream<T: sim_periph::model::StreamItem>(&mut self, stream: &sim_periph::Stream<T>) {
                self.values
                    .push(serde_json::to_value(stream).expect("a stream serializes"));
                self.visits.push("stream");
            }

            fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(
                &mut self,
                block: &B,
            ) {
                self.values
                    .push(serde_json::to_value(block).expect("a block serializes"));
                self.visits.push("fields");
            }

            fn anchors<A: sim_periph::__private::AnchorSlots>(&mut self, slots: &A) {
                self.values
                    .push(serde_json::to_value(slots).expect("anchors serialize"));
                self.visits.push("anchors");
            }

            fn deferral(&mut self, deferral: &sim_periph::Deferral) {
                self.values
                    .push(serde_json::to_value(deferral).expect("a deferral serializes"));
                self.visits.push("deferral");
            }
        }

        /// The restore of a test snapshot, in visit order, and what each visit was.
        struct Load {
            values: std::vec::IntoIter<serde_json::Value>,
            visits: Vec<&'static str>,
        }

        impl Load {
            fn next<T: DeserializeOwned>(&mut self, visit: &'static str) -> T {
                self.visits.push(visit);
                serde_json::from_value(self.values.next().expect("a value per visit"))
                    .expect("it deserializes")
            }
        }

        impl ModelCellVisitor for Load {
            fn cell<T: PartialEq + Clone + Serialize + DeserializeOwned>(
                &mut self,
                cell: &mut State<T>,
            ) {
                **cell = self.next("cell");
            }

            fn array<T: PartialEq + Clone + Serialize + DeserializeOwned, const N: usize>(
                &mut self,
                cell: &mut State<[T; N]>,
            ) {
                let items: Vec<T> = self.next("array");
                assert_eq!(items.len(), N);
                for (slot, item) in cell.iter_mut().zip(items) {
                    *slot = item;
                }
            }

            fn stamp(&mut self, stamp: &mut Stamp) {
                *stamp = self.next("stamp");
            }

            fn noted<T: PartialEq + Clone + Serialize + DeserializeOwned>(
                &mut self,
                store: &mut sim_periph::model::noted::NotedLines<T>,
            ) {
                *store = self.next("noted");
            }

            fn stream<T: sim_periph::model::StreamItem>(
                &mut self,
                stream: &mut sim_periph::Stream<T>,
            ) {
                *stream = self.next("stream");
            }

            fn fields<B: RegisterBlock + Cells + Serialize + DeserializeOwned>(
                &mut self,
                block: &mut B,
            ) {
                *block = self.next("fields");
            }

            fn anchors<A: sim_periph::__private::AnchorSlots>(&mut self, slots: &mut A) {
                *slots = self.next("anchors");
            }

            fn deferral(&mut self, deferral: &mut sim_periph::Deferral) {
                *deferral = self.next("deferral");
            }
        }

        #[test]
        fn an_array_cell_of_40_round_trips_through_the_snapshot() {
            let mut m = Log::default().create();
            let one = Chan::try_from(1).expect("a channel");
            m.log(5, one);
            m.log(6, one);
            let mut save = Save::default();
            m.save_cells(&mut save);
            assert_eq!(
                save.visits,
                ["array", "cell", "stamp", "cell", "cell", "cell", "fields"],
                "declaration order, a group by index, then fields"
            );
            let mut restored = Log::default().create();
            let mut load = Load {
                values: save.values.into_iter(),
                visits: Vec::new(),
            };
            restored.visit_cells(&mut load);
            assert_eq!(load.visits, save.visits, "the save's cells, in its order");
            assert_eq!(restored.entries[..3], [5, 6, 0]);
            assert_eq!(*restored.next, 2);
            assert_eq!(*restored.seen, Some(Instant::from_ps(7)));
            assert!(restored.enabled());
            let per: Vec<u16> = restored.per.iter().map(|(_, c)| **c).collect();
            assert_eq!(per, [1, 12, 1], "the group's cells in index order");
        }
    }
}

/// The register list of `Serial`: `CR2` with `CLKEN`, `CPOL`, and the read-set `LBCL`, which require
/// `synchronous`, beside `STOP`; `CR3` with `SCEN` (a write method) and `GT` (a read method), which require
/// `smartcard`, beside `HDSEL`; `ACT` with an action and `ERR` with an error answer, which require nothing.
macro_rules! serial_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR2 @ 0x0 reset 0x3 {
                CLKEN @ 0 rw requires(synchronous = Present);
                CPOL @ 1 rw requires(synchronous = Present);
                LBCL @ 2 rw + rs requires(synchronous = Present);
                STOP @ 4:2 rw;
            }
            CR3 @ 0x4 reset 0x0 {
                SCEN @ 0 rw requires(smartcard = Present);
                HDSEL @ 3 rw;
                GT @ 8:8 rw requires(smartcard = Present);
            }
            ACT @ 0x8 reset 0x0 { N @ 0:8 ro; }
            ERR @ 0xC reset 0x0 { N @ 0:8 ro; }
        } }
    };
}

/// A serial port whose parameters decide which register fields exist (model.md "Parameters").
#[sim_regs_macro::model(regs = serial_regs)]
pub mod serial {
    use sim_periph::{BusError, State};

    /// Whether a part of the serial port exists.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// It exists.
        Present,
        /// It doesn't.
        Absent,
    }

    /// The serial port's description.
    pub struct Serial {
        synchronous: Feature,
        smartcard: Feature,
    }

    struct Model {
        scen_writes: State<u8>,
    }

    impl Model {
        #[read(ACT)]
        fn act(&mut self) -> u8 {
            *self.scen_writes += 1;
            *self.scen_writes
        }

        #[read(ERR)]
        fn err(&self) -> Result<u8, BusError> {
            Err(BusError::Denied)
        }

        #[read(CR3.GT)]
        fn gt(&self) -> u8 {
            0x55
        }

        #[write(CR3.SCEN)]
        fn scen(&mut self) {
            *self.scen_writes += 1;
        }
    }

    #[cfg(test)]
    impl Model {
        fn clock(&mut self) {
            *self.cr2.clken = true;
        }

        fn clken(&self) -> bool {
            *self.cr2.clken
        }

        fn lbcl(&self) -> bool {
            *self.cr2.lbcl
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::__private::MappedMemory;
        use sim_periph::model::{Description, Effects, ModelDef};
        use sim_periph::regs::Access;
        use sim_periph::{Mmio, ReadMemos, Response, Size};
        use sim_types::Instant;

        fn table() -> MappedMemory<Model> {
            <Model as ModelDef>::REGISTERS.expect("a model with registers has a table")
        }

        fn at(offset: u32) -> (Access, Mmio) {
            let located = (table().locate)(offset, Size::Word).expect("a register");
            (
                located.expect("a register"),
                Mmio::new(offset, Size::Word, Instant::ZERO),
            )
        }

        fn read(m: &mut Model, offset: u32) -> Response {
            let (acc, mmio) = at(offset);
            let mut warnings = Vec::new();
            (table().read)(
                m,
                acc,
                mmio,
                &mut ReadMemos::off(),
                &mut Effects::new(&mut warnings),
            )
        }

        fn write(m: &mut Model, offset: u32, value: u32) {
            let (acc, mmio) = at(offset);
            let mut warnings = Vec::new();
            let written = (table().write)(m, acc, mmio, value, &mut Effects::new(&mut warnings));
            assert_eq!(written, Ok(()));
        }

        /// The pure read and the peek of `offset`.
        fn quiet(m: &Model, offset: u32) -> (Option<Response>, Option<u32>) {
            let (acc, mmio) = at(offset);
            (
                (table().read_pure)(m, acc, mmio, &mut ReadMemos::off()),
                (table().peek)(m, acc, mmio),
            )
        }

        fn serial(feature: Feature) -> Model {
            Serial::builder()
                .synchronous(feature)
                .smartcard(feature)
                .build()
                .create()
        }

        #[test]
        fn an_absent_field_reads_0_from_the_build_and_after_a_reset() {
            let mut m = serial(Feature::Absent);
            assert_eq!(
                read(&mut m, 0x0),
                Ok(0),
                "CLKEN and CPOL reset to 1, absent"
            );
            write(&mut m, 0x0, 0x7);
            m.reset();
            assert_eq!(read(&mut m, 0x0), Ok(0));
            let mut m = serial(Feature::Present);
            assert_eq!(read(&mut m, 0x0), Ok(0x3));
            write(&mut m, 0x0, 0);
            m.reset();
            assert_eq!(read(&mut m, 0x0), Ok(0x3));
        }

        #[test]
        fn a_bus_write_of_an_absent_field_is_ignored() {
            let mut m = serial(Feature::Absent);
            write(&mut m, 0x0, 0xFF);
            assert_eq!(read(&mut m, 0x0), Ok(0x30), "STOP only");
            assert_eq!(
                quiet(&m, 0x0),
                (None, Some(0x30)),
                "a read-set register has no pure read"
            );
            assert!(!m.clken());
            let mut m = serial(Feature::Present);
            write(&mut m, 0x0, 0xFF);
            assert_eq!(read(&mut m, 0x0), Ok(0x37));
            assert_eq!(quiet(&m, 0x0), (None, Some(0x37)));
            assert!(m.clken());
        }

        /// A bus write of all ones to a plain storage register (no kept field, no register write method) leaves
        /// the stored bits of its absent fields 0: the block's word, not only the bus read.
        #[test]
        fn a_bus_write_keeps_the_stored_bits_of_an_absent_field_0() {
            use sim_periph::__private::{RegisterBlock, RegisterMethods};
            let mut m = serial(Feature::Absent);
            write(&mut m, 0x0, u32::MAX);
            assert_eq!(
                RegisterBlock::word(m.regs(), 0),
                0x30,
                "STOP only: CLKEN, CPOL, and LBCL stay 0"
            );
        }

        #[test]
        fn a_read_sets_no_absent_bit() {
            let mut m = serial(Feature::Absent);
            assert_eq!(read(&mut m, 0x0), Ok(0));
            assert!(!m.lbcl(), "the read-set bit of an absent field stays 0");
            let mut m = serial(Feature::Present);
            read(&mut m, 0x0).expect("a read");
            assert!(m.lbcl(), "the read set it");
        }

        #[test]
        fn the_model_writes_an_absent_field_to_no_effect() {
            let mut m = serial(Feature::Absent);
            m.clock();
            assert!(!m.clken(), "self.cr2.clken reads 0");
            let mut m = serial(Feature::Present);
            write(&mut m, 0x0, 0);
            m.clock();
            assert!(m.clken());
        }

        #[test]
        fn a_register_without_an_absent_field_reads_as_before() {
            for feature in [Feature::Absent, Feature::Present] {
                let mut m = serial(feature);
                assert_eq!(read(&mut m, 0x8), Ok(1), "the action ran");
                assert_eq!(read(&mut m, 0xC), Err(BusError::Denied));
                assert_eq!(
                    quiet(&m, 0x8),
                    (None, None),
                    "an action has no pure read nor peek"
                );
                assert_eq!(quiet(&m, 0xC), (Some(Err(BusError::Denied)), None));
            }
        }

        #[test]
        fn the_methods_of_an_absent_field_are_not_called() {
            let mut m = serial(Feature::Absent);
            write(&mut m, 0x4, 0xFFFF);
            assert_eq!(*m.scen_writes, 0, "no write method of an absent field");
            assert_eq!(read(&mut m, 0x4), Ok(0x8), "HDSEL only: GT reads 0");
            assert_eq!(quiet(&m, 0x4), (Some(Ok(0x8)), Some(0x8)));
            let mut m = serial(Feature::Present);
            write(&mut m, 0x4, 0xFFFF);
            assert_eq!(*m.scen_writes, 1);
            assert_eq!(read(&mut m, 0x4), Ok(0x5508));
            assert_eq!(quiet(&m, 0x4), (Some(Ok(0x5508)), Some(0x5508)));
        }
    }
}

/// The register list of `Bank`: `MODER`, whose reset value the parameter `port` chooses and whose `MODE` elements
/// from 4 on require `pins = Eight`; `IDR` with a read method on `ID[n]`, the same requirement; `CR` with `CLKEN`,
/// which exists where `sync` or `smart` is present.
macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            MODER @ 0x0 reset 0xFFFF reset(port = A) 0xABFF reset(port = B | port = C) 0x0FBF {
                MODE[8] @ 0:2 rw requires(pins = Eight) from 4;
            }
            CR @ 0x4 reset 0x2 { ON @ 0 rw; CLKEN @ 1 rw requires(sync = Present | smart = Present); }
            IDR @ 0x8 reset 0x0 { ID[8] @ 0 ro requires(pins = Eight) from 4; }
        } }
    };
}

/// A port whose parameters choose its reset values and which of its fields exist (model.md "Parameters").
#[sim_regs_macro::model(regs = bank_regs)]
pub mod bank {
    use sim_periph::State;

    /// Whether a part exists.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// It exists.
        Present,
        /// It doesn't.
        Absent,
    }

    /// The number of pins.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Pins {
        /// Pins 0 to 3.
        Four,
        /// Pins 0 to 7.
        Eight,
    }

    /// The instance a port is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Name {
        /// Port A.
        A,
        /// Port B.
        B,
        /// Port C.
        C,
        /// Port D.
        D,
    }

    /// The port's description.
    pub struct Bank {
        port: Name,
        pins: Pins,
        sync: Feature,
        smart: Feature,
    }

    struct Model {
        writes: State<u8>,
    }

    impl Model {
        #[read(IDR.ID[n])]
        fn id(&self, n: usize) -> bool {
            let _ = n;
            true
        }
    }

    #[cfg(test)]
    impl Model {
        fn set(&mut self, n: usize) {
            *self.moder.mode[n] = 3;
            *self.writes += 1;
        }

        fn clock(&mut self) {
            *self.cr.clken = true;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::__private::MappedMemory;
        use sim_periph::model::{Description, Effects, ModelDef};
        use sim_periph::{Mmio, ReadMemos, Response, Size};
        use sim_types::Instant;

        fn table() -> MappedMemory<Model> {
            <Model as ModelDef>::REGISTERS.expect("a model with registers has a table")
        }

        fn mmio(offset: u32) -> (sim_periph::regs::Access, Mmio) {
            let located = (table().locate)(offset, Size::Word).expect("a register");
            (
                located.expect("a register"),
                Mmio::new(offset, Size::Word, Instant::ZERO),
            )
        }

        fn read(m: &mut Model, offset: u32) -> Response {
            let (acc, mmio) = mmio(offset);
            let mut warnings = Vec::new();
            (table().read)(
                m,
                acc,
                mmio,
                &mut ReadMemos::off(),
                &mut Effects::new(&mut warnings),
            )
        }

        fn write(m: &mut Model, offset: u32, value: u32) {
            let (acc, mmio) = mmio(offset);
            let mut warnings = Vec::new();
            let written = (table().write)(m, acc, mmio, value, &mut Effects::new(&mut warnings));
            assert_eq!(written, Ok(()));
        }

        fn bank(port: Name, pins: Pins, sync: Feature, smart: Feature) -> Model {
            Bank::builder()
                .port(port)
                .pins(pins)
                .sync(sync)
                .smart(smart)
                .build()
                .create()
        }

        fn port(port: Name, pins: Pins) -> Model {
            bank(port, pins, Feature::Absent, Feature::Absent)
        }

        #[test]
        fn the_parameters_choose_the_reset_value_from_the_build_on() {
            let values = [
                (Name::A, 0xABFF),
                (Name::B, 0x0FBF),
                (Name::C, 0x0FBF),
                (Name::D, 0xFFFF),
            ];
            for (name, value) in values {
                let mut m = port(name, Pins::Eight);
                assert_eq!(read(&mut m, 0x0), Ok(value), "{name:?} at build");
                write(&mut m, 0x0, 0x1234);
                m.reset();
                assert_eq!(read(&mut m, 0x0), Ok(value), "{name:?} after a reset");
            }
            let mut m = port(Name::A, Pins::Four);
            assert_eq!(
                read(&mut m, 0x0),
                Ok(0xFF),
                "the absent elements of A's value stay 0"
            );
            assert_eq!(
                read(&mut m, 0x4),
                Ok(0),
                "CR keeps its one value, CLKEN absent"
            );
        }

        #[test]
        fn the_elements_before_from_exist_whatever_the_parameters() {
            let mut m = port(Name::D, Pins::Four);
            write(&mut m, 0x0, 0xFFFF);
            assert_eq!(
                read(&mut m, 0x0),
                Ok(0xFF),
                "a bus write of MODE4 to MODE7 is ignored"
            );
            write(&mut m, 0x0, 0);
            m.set(3);
            m.set(4);
            assert_eq!(
                read(&mut m, 0x0),
                Ok(0xC0),
                "the model writes MODE4 to no effect"
            );
            assert_eq!(*m.writes, 2);
            assert_eq!(
                read(&mut m, 0x8),
                Ok(0x0F),
                "ID4 to ID7 read 0, their method not called"
            );
            let mut m = port(Name::D, Pins::Eight);
            write(&mut m, 0x0, 0);
            m.set(4);
            assert_eq!(read(&mut m, 0x0), Ok(0x300));
            assert_eq!(read(&mut m, 0x8), Ok(0xFF));
        }

        #[test]
        fn a_field_exists_where_any_alternative_holds() {
            let cases = [
                (Feature::Absent, Feature::Absent, 0x0),
                (Feature::Present, Feature::Absent, 0x2),
                (Feature::Absent, Feature::Present, 0x2),
                (Feature::Present, Feature::Present, 0x2),
            ];
            for (sync, smart, clken) in cases {
                let mut m = bank(Name::D, Pins::Eight, sync, smart);
                assert_eq!(
                    read(&mut m, 0x4),
                    Ok(clken),
                    "{sync:?} {smart:?}: the reset value"
                );
                write(&mut m, 0x4, 0);
                m.clock();
                assert_eq!(
                    read(&mut m, 0x4),
                    Ok(clken),
                    "{sync:?} {smart:?}: the model's write"
                );
            }
        }
    }
}

/// The register list of `Tag`: register and field names that are Rust keywords in lower case.
macro_rules! tag_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            TYPE @ 0x0 reset 0x1 {
                FN @ 0 rw;
                LOOP @ 4:4 ro;
            }
            MATCH @ 0x4 reset 0x0 { TYPE @ 0:8 rw; }
        } }
    };
}

/// A model whose register and field paths are raw identifiers (`self.r#type.r#fn`).
#[sim_regs_macro::model(regs = tag_regs)]
pub mod tag {
    /// The tag's description.
    pub struct Tag {}

    struct Model {}

    impl Model {
        #[read(TYPE.LOOP)]
        fn kind(&self) -> u8 {
            u8::from(*self.r#type.r#fn) + 4
        }
    }

    #[cfg(test)]
    impl Model {
        fn set(&mut self, on: bool, value: u8) {
            *self.r#type.r#fn = on;
            *self.r#match.r#type = value;
        }

        fn get(&self) -> (bool, u8, u8) {
            (
                *self.r#type.r#fn,
                *self.r#match.r#type,
                self.r#type().r#loop(),
            )
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::model::Description;

        #[test]
        fn a_keyword_name_is_a_raw_identifier_in_its_path() {
            let mut m = Tag::default().create();
            assert_eq!(m.get(), (true, 0, 5), "reset values, through the view");
            m.set(false, 0x2A);
            assert_eq!(m.get(), (false, 0x2A, 4));
        }
    }
}

/// A model with reactions: each `#[on]` method runs through `ModelDef::react` with what the call hands it.
#[sim_regs_macro::model]
pub mod relay {
    use sim_periph::model::Effects;
    use sim_periph::time::Change;
    use sim_periph::{
        Each, Level, Polled, PortNumber, Sampled, Stamp, State, Step, Stream, Warning,
    };

    /// A line of the relay.
    pub type Line = PortNumber<0, 3>;

    /// The relay's description.
    pub struct Relay {}

    struct Model {
        pub edge: Sampled<Level>,
        pub vin: Polled<u16>,
        pub lines: Each<Line, Sampled<Level>>,
        pub bytes: Sampled<Stream<u8>>,
        edges: State<u32>,
        still: State<bool>,
        line: State<usize>,
        seen: State<usize>,
        ticks: State<u32>,
        armed: Stamp,
    }

    impl Model {
        #[on(edge)]
        fn edge(&mut self, change: &Change<Level>) {
            *self.edges += 1;
            *self.still = change.from() == change.to();
        }

        #[on(lines[n])]
        fn line_changed(&mut self, fx: &mut Effects<'_>, n: Line) {
            *self.line = n.number();
            fx.warn(Warning::Model {
                model: "relay",
                name: "line",
            });
        }

        #[on(bytes)]
        fn bytes(&mut self, items: &[u8]) {
            *self.seen += items.len();
        }

        #[on(Step::events(&self.armed))]
        fn tick(&mut self) {
            *self.ticks += 1;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::model::{Description, Dispatch, ModelDef, ReactionCall, ReactionInputs};
        use sim_periph::model::{
            InputStore, Kept, KeptReader, KeptStream, KeptVisitor, SampledGroup, StreamItem,
        };
        use sim_periph::{Bus, MemBus};

        /// A call by hand: the kept inputs as built, port `port`, and a bus of its own.
        struct Call {
            inputs: RelayInputs,
            port: usize,
            bus: MemBus,
        }

        impl ReactionInputs<Model> for Call {
            fn inputs(&self) -> &RelayInputs {
                &self.inputs
            }

            fn port(&self) -> usize {
                self.port
            }
        }

        impl ReactionCall<Model> for Call {
            fn bus(&mut self) -> &mut dyn Bus {
                &mut self.bus
            }

            fn due(&self) -> sim_periph::Instant {
                sim_periph::Instant::ZERO
            }
        }

        fn react(m: &mut Model, which: RelayReaction, port: usize) -> Vec<Warning> {
            let mut call = Call {
                inputs: RelayInputs::default(),
                port,
                bus: MemBus::default(),
            };
            let mut warnings = Vec::new();
            m.react(
                Dispatch {
                    which,
                    call: &mut call,
                },
                &mut Effects::new(&mut warnings),
            );
            warnings
        }

        #[test]
        fn each_reaction_runs_its_method_with_what_the_call_hands_it() {
            let mut m = Relay::default().create();
            assert_eq!(react(&mut m, RelayReaction::Edge, 0), []);
            assert_eq!(
                (*m.edges, *m.still),
                (1, true),
                "the kept change, none before a sampling"
            );
            let warnings = react(&mut m, RelayReaction::LineChanged, 2);
            assert_eq!(*m.line, 2, "the port's index");
            assert_eq!(
                warnings,
                [Warning::Model {
                    model: "relay",
                    name: "line"
                }],
                "the effects"
            );
            react(&mut m, RelayReaction::Bytes, 0);
            assert_eq!(*m.seen, 0, "the stream's items, none before a sampling");
            react(&mut m, RelayReaction::Tick, 0);
            assert_eq!((*m.ticks, *m.edges), (1, 1), "only its own method");
            assert!(!crate::masters::<Model>(), "no reaction takes the bus");
        }

        /// Records the input index of each slot and the ports of its group.
        #[derive(Default)]
        struct Slots(Vec<(usize, usize)>, usize);

        impl KeptVisitor for Slots {
            fn slot<G: SampledGroup>(&mut self, input: usize, _: &mut Kept<G>, _: &mut G) {
                self.0
                    .push((input, <G::Index as sim_periph::PortIndex>::COUNT));
            }

            fn stream<T: StreamItem>(
                &mut self,
                input: usize,
                _: &mut KeptStream<T>,
                _: &mut Sampled<sim_periph::Stream<T>>,
            ) {
                self.0.push((input, 1));
            }
        }

        impl KeptReader for Slots {
            fn slot<G: SampledGroup>(&mut self, _: &Kept<G>) {
                self.1 += 1;
            }

            fn stream<T: StreamItem>(&mut self, _: &KeptStream<T>) {
                self.1 += 1;
            }
        }

        #[test]
        fn each_sampled_input_has_a_kept_slot_at_its_index_among_the_inputs() {
            let mut m = Relay::default().create();
            let mut store = RelayInputs::default();
            let mut slots = Slots::default();
            store.visit(&mut m, &mut slots);
            store.read(&mut slots);
            assert_eq!(
                slots.0,
                [(0, 1), (2, 4), (3, 1)],
                "`edge` first, `vin` polled, `lines` third with four ports, the stream `bytes` fourth"
            );
            assert_eq!(slots.1, 3, "the read visits every slot");
        }

        #[test]
        fn the_reactions_are_in_source_order() {
            let order = [
                RelayReaction::Edge,
                RelayReaction::LineChanged,
                RelayReaction::Bytes,
                RelayReaction::Tick,
            ];
            let positions: Vec<u8> = order.iter().map(|&r| r as u8).collect();
            assert_eq!(positions, [0, 1, 2, 3]);
        }
    }
}

/// The register list of `Vault`: `CFG` with the 8 implemented bits of `LEVEL`, and `KEEP`, which survives the warm
/// reset; both reset values come from reset methods.
macro_rules! vault_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CFG @ 0x0 reset 0x0 {
                LEVEL @ 0:8 rw;
            }
            KEEP @ 0x4 reset 0x0 survives(Warm) {
                V @ 0:8 rw;
            }
        } }
    };
}

/// A vault whose registers take their reset values from its parameter `level` (model.md "Cells").
#[sim_regs_macro::model(regs = vault_regs)]
pub mod vault {
    use sim_regs_macro::ResetKind;

    #[derive(ResetKind)]
    /// The vault's reset kinds.
    pub enum Reset {
        /// Everything.
        Cold,
        /// All but `KEEP`.
        Warm,
    }

    /// The vault's description.
    pub struct Vault {
        level: u8,
    }

    struct Model {}

    impl Model {
        /// `CFG`: the level, beside bits the register doesn't implement.
        #[reset(CFG)]
        fn cfg_reset(&self) -> u32 {
            0xFFFF_FF00 | u32::from(*self.level)
        }

        #[reset(KEEP)]
        fn keep_reset(&self) -> u32 {
            u32::from(*self.level) + 1
        }
    }

    #[cfg(test)]
    impl Model {
        fn words(&self) -> (u8, u8) {
            (*self.cfg.level, *self.keep.v)
        }

        /// `CFG` as one word, every bit of it.
        fn cfg_word(&self) -> u32 {
            self.__word_cfg()
        }

        fn set(&mut self, value: u8) {
            *self.cfg.level = value;
            *self.keep.v = value;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::model::Description;

        #[test]
        fn a_reset_method_gives_the_reset_value() {
            let mut m = Vault::builder().level(5).build().create();
            assert_eq!(m.words(), (5, 6), "at the build");
            assert_eq!(m.cfg_word(), 0x05, "masked to LEVEL's bits");
            m.set(9);
            m.reset(Reset::Warm);
            assert_eq!(m.words(), (5, 9), "a warm reset keeps KEEP");
            m.reset(Reset::Cold);
            assert_eq!(m.words(), (5, 6));
            assert_eq!(Vault::builder().level(7).build().create().words(), (7, 8));
        }
    }
}

/// A bus master on one port: its reaction takes the hidden `bus` parameter and writes on its port (`bus.on(())`),
/// until the test masters' rewrite on transfer masters.
#[sim_regs_macro::model]
pub mod copier {
    use sim_periph::Each;
    use sim_periph::middleware::MasterPorts;
    use sim_periph::{Bus, Instant, MasterAccess, PortNumber, Sampled, Size, State};

    /// A channel of the copier.
    pub type Channel = PortNumber<0, 3>;

    /// The copier's description.
    pub struct Copier {}

    struct Model {
        pub go: Each<Channel, Sampled<bool>>,
        copied: State<u32>,
    }

    impl Model {
        #[on(go[n])]
        fn copy(&mut self, n: Channel, bus: &mut dyn Bus) {
            let access = MasterAccess {
                addr: sim_types::Addr::new(0x2000_0000),
                size: Size::Word,
                now: Instant::ZERO,
                attrs: sim_periph::access::NeutralAttrs::PRIVILEGED,
            };
            let value = u32::try_from(n.number()).unwrap_or(0) + *self.copied;
            if bus.on(()).write(access, value).is_ok() {
                *self.copied += 1;
            }
        }
    }

    impl MasterPorts for Model {
        type Port = ();
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use sim_periph::MemBus;
        use sim_periph::model::{
            Description, Dispatch, Effects, ModelDef, ReactionCall, ReactionInputs,
        };

        /// A call by hand: port 2 of the kept inputs as built, and a bus of its own.
        struct Call(CopierInputs, MemBus);

        impl ReactionInputs<Model> for Call {
            fn inputs(&self) -> &CopierInputs {
                &self.0
            }

            fn port(&self) -> usize {
                2
            }
        }

        impl ReactionCall<Model> for Call {
            fn bus(&mut self) -> &mut dyn Bus {
                &mut self.1
            }

            fn due(&self) -> sim_periph::Instant {
                sim_periph::Instant::ZERO
            }
        }

        #[test]
        fn a_reaction_that_names_the_bus_masters_it_through_the_call() {
            assert!(crate::masters::<Model>());
            let mut m = Copier::default().create();
            let mut call = Call(CopierInputs::default(), MemBus::default());
            let mut warnings = Vec::new();
            m.react(
                Dispatch {
                    which: CopierReaction::Copy,
                    call: &mut call,
                },
                &mut Effects::new(&mut warnings),
            );
            assert_eq!(*m.copied, 1);
            let accesses = call.1.accesses();
            assert_eq!(accesses.len(), 1, "the call's bus");
            assert_eq!(accesses[0].3, Some(2), "port 2's copy");
        }
    }
}

/// Whether a reaction of `M` takes the hidden bus (`ModelDef::BUS_MASTER`).
#[cfg(test)]
fn masters<M: sim_periph::model::ModelDef>() -> bool {
    M::BUS_MASTER
}
