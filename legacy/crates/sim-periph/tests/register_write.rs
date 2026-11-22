//! One register write with several field methods (model.md "Read and write methods"): the methods see the
//! register's values from before the write, and the write's changes take effect together after the last one; a
//! method's writes to other registers and to `State` cells take effect at once and stay on an error. A register
//! write method (`#[write(REG)]`) sees its own stores.

/// The register list of `Pair`: `CR` with the method fields `A`, `B` and the storage fields `C`, `D`; `OTHER`,
/// plain storage, which `A`'s method writes too; `SEEN`, what `B`'s method read; `STATUS`, a read method of the
/// `State` cell `A`'s method marks; `HEAVY` with four method fields, each reading the others; `VIEW`, views of
/// `CR.B` and `CR.C`; `WR`, whose field method reads the written `Q`; `LOCKED`, a write-once field beside a field
/// method that refuses 0xF; `OPT`, whose `B` exists only with `wide`; `SEENX`, a view of `OTHER.X`; `WHOLE`, a
/// register method that keeps the low four bits; `BACK`, whose `A` method stores `B` and stores it back; `OWN`, a
/// register method that reads its own store.
macro_rules! pair_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 {
                A @ 0:4 rw;
                B @ 4:4 rw;
                C @ 8:4 rw;
                D @ 12:4 rw;
            }
            OTHER @ 0x4 reset 0x0 {
                X @ 0:8 rw;
            }
            SEEN @ 0x8 reset 0x0 {
                C @ 0:4 rw;
                A @ 4:4 rw;
                X @ 8:8 rw;
                WORD @ 16:16 rw;
            }
            STATUS @ 0xC reset 0x0 {
                MARKS @ 0:8 ro;
            }
            HEAVY @ 0x10 reset 0x0 {
                P @ 0:8 rw;
                Q @ 8:8 rw;
                R @ 16:8 rw;
                S @ 24:8 rw;
            }
            VIEW @ 0x14 reset 0x0 {
                B @ 0:4 ro;
                C @ 4:4 ro;
            }
            WR @ 0x18 reset 0x0 {
                P @ 0:4 rw;
                Q @ 4:4 rw;
            }
            LOCKED @ 0x1C reset 0x0 {
                K @ 0:4 rw + wonce;
                F @ 4:4 rw;
            }
            OPT @ 0x20 reset 0x0 {
                A @ 0:4 rw;
                B @ 4:4 rw requires(wide = Yes);
            }
            SEENX @ 0x24 reset 0x0 {
                X @ 0:8 ro;
            }
            WHOLE @ 0x28 reset 0x0 {
                V @ 0:8 rw;
            }
            BACK @ 0x2C reset 0x30 {
                A @ 0:4 rw;
                B @ 4:4 rw;
            }
            OWN @ 0x30 reset 0x0 {
                V @ 0:8 rw;
            }
        } }
    };
}

/// A pair of field methods on one register, and a field-heavy register.
#[sim_regs_macro::model(regs = pair_regs)]
pub mod pair {
    use sim_periph::{BusError, FieldWrite, State};

    /// Whether `OPT.B` exists.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Wide {
        /// It does.
        Yes,
        /// It doesn't.
        No,
    }

    /// The pair's description.
    pub struct Pair {
        #[default(Wide::No)]
        wide: Wide,
    }

    pub struct Model {
        marks: State<u8>,
    }

    impl Model {
        #[write(CR.A)]
        fn a(&mut self, req: FieldWrite<PairCr, u8>) {
            let a = req.written();
            *self.seen.c = *self.cr.c;
            *self.cr.a = a;
            *self.other.x = a + 1;
            *self.marks = self.marks.wrapping_add(1);
        }

        #[write(CR.B)]
        fn b(&mut self, req: FieldWrite<PairCr, u8>) -> Result<(), BusError> {
            let b = req.written();
            *self.seen.a = *self.cr.a;
            *self.seen.x = *self.other.x;
            *self.seen.word = u16::from(*self.cr.a)
                | u16::from(*self.cr.b) << 4
                | u16::from(*self.cr.c) << 8
                | u16::from(*self.cr.d) << 12;
            if b == 0xF {
                return Err(BusError::Denied);
            }
            *self.cr.b = b;
            Ok(())
        }

        #[read(STATUS.MARKS)]
        fn marks(&self) -> u8 {
            *self.marks
        }

        #[write(WR.P)]
        fn wp(&mut self, req: FieldWrite<PairWr, u8>) {
            *self.wr.p = req.written().wrapping_add(req.register().q()) & 0xF;
        }

        #[write(LOCKED.F)]
        fn locked_f(&mut self, req: FieldWrite<PairLocked, u8>) -> Result<(), BusError> {
            let f = req.written();
            if f == 0xF {
                return Err(BusError::Denied);
            }
            *self.locked.f = f;
            Ok(())
        }

        #[write(WHOLE)]
        fn whole(&mut self, req: PairWholeWrite) {
            *self.whole.v = req.written().bits().to_le_bytes()[0] & 0xF;
        }

        #[read(SEENX.X)]
        fn seen_x(&self) -> u8 {
            *self.other.x
        }

        #[read(VIEW.B)]
        fn view_b(&self) -> u8 {
            *self.cr.b
        }

        #[read(VIEW.C)]
        fn view_c(&self) -> u8 {
            *self.cr.c
        }

        /// A plain field write, outside a register write.
        fn set_x(&mut self, x: u8) {
            *self.other.x = x;
        }

        /// `OTHER.X`.
        fn x(&self) -> u8 {
            *self.other.x
        }

        #[write(HEAVY.P)]
        fn p(&mut self, req: FieldWrite<PairHeavy, u8>) {
            *self.heavy.p = req.written().wrapping_add(*self.heavy.q);
        }

        #[write(HEAVY.Q)]
        fn q(&mut self, req: FieldWrite<PairHeavy, u8>) {
            *self.heavy.q = req.written().wrapping_add(*self.heavy.r);
        }

        #[write(HEAVY.R)]
        fn r(&mut self, req: FieldWrite<PairHeavy, u8>) {
            *self.heavy.r = req.written().wrapping_add(*self.heavy.p);
        }

        #[write(HEAVY.S)]
        fn s(&mut self, req: FieldWrite<PairHeavy, u8>) {
            *self.heavy.s = req.written() ^ *self.heavy.p;
        }

        /// Stores `B` twice: 0xF, then the value it held before the write.
        #[write(BACK.A)]
        fn back_a(&mut self, req: FieldWrite<PairBack, u8>) {
            let b = *self.back.b;
            *self.back.b = 0xF;
            *self.back.b = b;
            *self.back.a = req.written();
        }

        /// Stores `V`, then copies what it reads of `V` into `OTHER.X`.
        #[write(OWN)]
        fn own(&mut self, req: PairOwnWrite) {
            *self.own.v = req.written().bits().to_le_bytes()[0];
            *self.other.x = *self.own.v;
        }
    }

    /// Model code outside a bus write: the tests sit in a child module, which sees `Model`'s methods.
    #[cfg(test)]
    mod plain {
        use super::Pair;
        use sim_periph::model::Description;

        #[test]
        fn plain_field_writes_take_effect_at_once() {
            let mut m = Pair::default().create();
            for n in 0_u8..=255 {
                for _ in 0..64 {
                    m.set_x(n);
                    assert_eq!(m.x(), n);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pair::Pair;
    type Model = <Pair as sim_periph::model::Description>::Model;
    use sim_periph::model::{Description, ModelDef};
    use sim_periph::{BusError, Env, Instance, Instant, Mmio, Size, StandInHost, instance_of};

    const CR: u32 = 0x0;
    const OTHER: u32 = 0x4;
    const SEEN: u32 = 0x8;
    const STATUS: u32 = 0xC;
    const HEAVY: u32 = 0x10;
    const VIEW: u32 = 0x14;
    const WR: u32 = 0x18;
    const LOCKED: u32 = 0x1C;
    const OPT: u32 = 0x20;
    const SEENX: u32 = 0x24;
    const WHOLE: u32 = 0x28;
    const BACK: u32 = 0x2C;
    const OWN: u32 = 0x30;

    /// A pair in its instance and its host.
    struct Bench {
        m: Box<dyn Instance<StandInHost>>,
        host: StandInHost,
    }

    impl Bench {
        fn new() -> Self {
            let row = sim_types::track::Row::try_from(1).expect("a row");
            Self {
                m: instance_of::<Model, StandInHost>(row, Pair::default().create()),
                host: StandInHost::default(),
            }
        }

        fn at(offset: u32) -> (sim_periph::regs::Access, Mmio) {
            let table = <Model as ModelDef>::REGISTERS.expect("a model with registers has a table");
            let located = (table.locate)(offset, Size::Word).expect("a register");
            let access = located.expect("a register");
            (access, Mmio::new(offset, Size::Word, Instant::ZERO))
        }

        fn write(&mut self, offset: u32, value: u32) -> Result<(), BusError> {
            let (access, mmio) = Self::at(offset);
            let mut env = Env {
                now: Instant::ZERO,
                host: &mut self.host,
            };
            self.m.write(access, mmio, value, &mut env)
        }

        fn read(&mut self, offset: u32) -> u32 {
            let (access, mmio) = Self::at(offset);
            let mut env = Env {
                now: Instant::ZERO,
                host: &mut self.host,
            };
            self.m
                .read(access, mmio, &mut env)
                .value
                .expect("the read answers")
        }
    }

    #[test]
    fn a_field_method_reads_the_other_fields_from_before_the_write() {
        let mut b = Bench::new();
        assert_eq!(b.write(CR, 0x4321), Ok(()));
        let seen = b.read(SEEN);
        assert_eq!(
            seen & 0xF,
            0,
            "`A` saw the storage field `C` before the write"
        );
        assert_eq!(seen >> 4 & 0xF, 0, "`B` saw `A` before the write");
        assert_eq!(b.write(CR, 0x8765), Ok(()));
        let seen = b.read(SEEN);
        assert_eq!(seen & 0xF, 3, "`C` of the first write");
        assert_eq!(seen >> 4 & 0xF, 1, "`A` of the first write");
    }

    /// A method that stores a field and then stores its old value back leaves the field at its old value: the
    /// last store of a field wins, also where it equals the value before the write.
    #[test]
    fn a_field_stored_back_to_its_old_value_keeps_it() {
        let mut b = Bench::new();
        assert_eq!(b.write(BACK, 0x77), Ok(()));
        assert_eq!(b.read(BACK), 0x37, "`B` 3 as before the write, `A` 7");
    }

    #[test]
    fn a_method_reads_its_own_register_as_before_the_write() {
        let mut b = Bench::new();
        assert_eq!(b.write(CR, 0x4321), Ok(()));
        assert_eq!(b.read(SEEN) >> 16, 0, "the word before the first write");
        assert_eq!(b.write(CR, 0x8765), Ok(()));
        assert_eq!(
            b.read(SEEN) >> 16,
            0x4321,
            "the word before the second write"
        );
    }

    #[test]
    fn after_the_write_every_change_is_visible() {
        let mut b = Bench::new();
        assert_eq!(b.write(CR, 0x4321), Ok(()));
        assert_eq!(
            b.read(CR),
            0x4321,
            "the method fields and the storage fields"
        );
        assert_eq!(b.read(OTHER), 2, "`A`'s write of another register");
    }

    #[test]
    fn another_register_s_field_is_written_at_once_and_stays_on_an_error() {
        let mut b = Bench::new();
        assert_eq!(b.write(CR, 0x4321), Ok(()));
        assert_eq!(
            b.write(CR, 0x87F5),
            Err(BusError::Denied),
            "`B`'s method answers the error"
        );
        assert_eq!(b.read(SEEN) >> 8 & 0xFF, 6, "`B` read `A`'s new `OTHER.X`");
        assert_eq!(b.read(OTHER), 6, "`OTHER` keeps it");
        assert_eq!(
            b.read(CR),
            0x4321,
            "the written register is as before the write"
        );
    }

    #[test]
    fn a_state_cell_is_written_at_once_and_stays_on_an_error() {
        let mut b = Bench::new();
        assert_eq!(b.write(CR, 0x00F1), Err(BusError::Denied));
        assert_eq!(b.read(STATUS), 1, "`A` marked its cell");
        assert_eq!(b.read(CR), 0, "the register as before");
    }

    #[test]
    fn a_view_of_the_written_register_reads_the_write_s_changes() {
        let mut b = Bench::new();
        assert_eq!(b.read(VIEW), 0, "the views before the write");
        assert_eq!(b.write(CR, 0x0321), Ok(()));
        assert_eq!(b.read(VIEW), 0x32, "`B` from its method, `C` from storage");
        assert_eq!(b.write(CR, 0x05F1), Err(BusError::Denied));
        assert_eq!(b.read(VIEW), 0x32, "a write that failed changed nothing");
        assert_eq!(b.write(CR, 0x0021), Ok(()));
        assert_eq!(b.read(VIEW), 0x02, "`C` back to 0");
    }

    #[test]
    fn a_write_method_reads_the_written_value_of_another_field() {
        let mut b = Bench::new();
        assert_eq!(b.write(WR, 0x21), Ok(()));
        assert_eq!(b.read(WR), 0x23, "`P` = 1 + the written `Q`, 2; `Q` stored");
    }

    #[test]
    fn a_write_that_fails_leaves_the_write_once_locks_as_before() {
        let mut b = Bench::new();
        assert_eq!(b.write(LOCKED, 0xF3), Err(BusError::Denied));
        assert_eq!(b.read(LOCKED), 0, "the register as before");
        assert_eq!(b.write(LOCKED, 0x05), Ok(()));
        assert_eq!(
            b.read(LOCKED),
            0x05,
            "`K` was not locked by the write that failed"
        );
        assert_eq!(b.write(LOCKED, 0x07), Ok(()));
        assert_eq!(b.read(LOCKED), 0x05, "the write that succeeded locked it");
    }

    #[test]
    fn a_write_without_field_methods_leaves_an_absent_field_0() {
        let mut b = Bench::new();
        assert_eq!(b.write(OPT, 0xFF), Ok(()));
        assert_eq!(b.read(OPT), 0x0F, "`B` is absent without `wide`");
    }

    #[test]
    fn a_view_of_another_register_reads_a_method_s_plain_write() {
        let mut b = Bench::new();
        assert_eq!(b.read(SEENX), 0, "the view before");
        assert_eq!(b.write(CR, 0x0003), Ok(()));
        assert_eq!(
            b.read(SEENX),
            4,
            "`A`'s method stored `OTHER.X` = 4 at once; the view's memo went red"
        );
        assert_eq!(b.write(CR, 0x0005), Ok(()));
        assert_eq!(b.read(SEENX), 6);
    }

    #[test]
    fn a_register_write_method_stores_what_it_writes() {
        let mut b = Bench::new();
        assert_eq!(b.write(WHOLE, 0xAB), Ok(()));
        assert_eq!(b.read(WHOLE), 0xB, "the method, not the field modes");
    }

    /// A register write method sees its own stores: they take effect at once.
    #[test]
    fn a_register_write_method_reads_its_own_store() {
        let mut b = Bench::new();
        assert_eq!(b.write(OWN, 0x5A), Ok(()));
        assert_eq!(b.read(OTHER), 0x5A, "the method read the `V` it stored");
        assert_eq!(b.read(OWN), 0x5A);
    }

    #[test]
    fn a_write_without_field_methods_stores_through_the_field_modes() {
        let mut b = Bench::new();
        assert_eq!(b.write(OTHER, 0x1234_5655), Ok(()));
        assert_eq!(b.read(OTHER), 0x55, "only `X`'s bits");
    }

    #[test]
    fn repeated_writes_of_two_field_methods_keep_the_last_values() {
        let mut b = Bench::new();
        for n in 0_u32..1000 {
            assert_eq!(b.write(CR, n & 0xFFEF), Ok(()));
        }
        assert_eq!(b.read(CR), 0x3E7 & 0xFFEF);
    }

    #[test]
    fn repeated_writes_without_field_methods_keep_the_last_value() {
        let mut b = Bench::new();
        for n in 0_u32..1000 {
            assert_eq!(b.write(OTHER, n), Ok(()));
        }
        assert_eq!(b.read(OTHER), 0x3E7 & 0xFF);
    }

    /// One field-heavy write of `HEAVY`: each method reads the other fields as before the write.
    fn heavy(old: [u8; 4], data: [u8; 4]) -> u32 {
        let [p, q, r, _] = old;
        let [dp, dq, dr, ds] = data;
        u32::from_le_bytes([
            dp.wrapping_add(q),
            dq.wrapping_add(r),
            dr.wrapping_add(p),
            ds ^ p,
        ])
    }

    #[test]
    fn a_field_heavy_write_merges_each_method_s_changes() {
        let mut b = Bench::new();
        let mut expected = 0_u32;
        for n in 0_u32..1000 {
            let data = n.wrapping_mul(0x9E37_79B9);
            assert_eq!(b.write(HEAVY, data), Ok(()));
            expected = heavy(expected.to_le_bytes(), data.to_le_bytes());
        }
        assert_eq!(b.read(HEAVY), expected);
    }
}
