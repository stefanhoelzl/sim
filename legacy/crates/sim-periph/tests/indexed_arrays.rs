//! Register and field arrays with a declared index type, and the `bool` conversions of a 1-bit field enum, in a
//! `#[model]` model driven through its instance.

/// The register list of `Bank`: `CH[4]`, indexed by `Upper` (channels 12 to 15), with `ON`; `LINES` with the
/// field array `L[8]`, indexed by `Line`; `CR` with the 1-bit enumerated field `DIR`; `SEEN`, the numbers the
/// last write methods got; `GRP[2]` with the field array `B[4]`, indexed by `Bit`.
macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CH[4] @ 0x0 stride 0x4 index Upper reset 0x0 {
                ON @ 0 rw;
            }
            LINES @ 0x10 reset 0x0 {
                L[8] @ 0 rw index Line;
            }
            CR @ 0x14 reset 0x0 {
                DIR @ 0 rw values { In = 0, Out = 1 };
            }
            SEEN @ 0x18 reset 0x0 {
                CHANNEL @ 0:8 rw;
                LINE @ 8:8 rw;
            }
            GRP[2] @ 0x1C stride 0x4 reset 0x0 {
                B[4] @ 0 rw index Bit;
            }
        } }
    };
}

/// A bank whose write methods record the number of the element they get.
#[sim_regs_macro::model(regs = bank_regs)]
pub mod bank {
    use sim_periph::FieldWrite;
    use sim_periph::model::PortNumber;

    /// The channels of `CH`: element 0 is channel 12.
    pub type Upper = PortNumber<12, 15>;
    /// The lines of `LINES.L`.
    pub type Line = PortNumber<0, 7>;
    /// The bits of `GRP[g].B`.
    pub type Bit = PortNumber<0, 3>;

    /// The bank's description.
    pub struct Bank {}

    pub struct Model {}

    impl Model {
        #[write(CH[c].ON)]
        fn on(&mut self, req: FieldWrite<BankCh, bool>, c: Upper) {
            *self.ch[c].on = req.written();
            *self.seen.channel = u8::try_from(c.number()).unwrap_or(u8::MAX);
        }

        #[write(LINES.L[n])]
        fn line(&mut self, req: FieldWrite<BankLines, bool>, n: Line) {
            *self.lines.l[n] = req.written();
            *self.seen.line = u8::try_from(n.number()).unwrap_or(u8::MAX);
        }

        /// `CR.DIR` as `bool`, and written back negated from `bool`.
        fn flip(&mut self) -> bool {
            let out: bool = (*self.cr.dir).into();
            *self.cr.dir = (!out).into();
            out
        }

        /// The direction.
        fn dir(&self) -> CrDir {
            *self.cr.dir
        }

        /// Sets bit `b` of `GRP[g].B` through its path.
        fn set_bit(&mut self, g: usize, b: Bit) {
            *self.grp[g].b[b] = true;
        }

        /// Bit `b` of `GRP[g].B`, read through the element's view, which its index type indexes.
        fn bit_by_view(&self, g: usize, b: Bit) -> bool {
            let grp = &self.grp[g];
            *grp.b[b]
        }
    }

    /// The model's own code converts the field: the tests sit in a child module, which sees `Model`'s methods.
    #[cfg(test)]
    mod conversions {
        use super::{Bank, CrDir};
        use sim_periph::model::Description;

        #[test]
        fn a_1_bit_field_enum_converts_to_bool_and_back() {
            let mut m = Bank::default().create();
            assert_eq!(m.dir(), CrDir::In);
            assert!(!m.flip(), "`In`, encoding 0, is `false`");
            assert_eq!(m.dir(), CrDir::Out, "`true` is `Out`, encoding 1");
            assert!(m.flip(), "`Out` is `true`");
            assert_eq!(m.dir(), CrDir::In);
            assert!(bool::from(CrDir::Out) && !bool::from(CrDir::In));
            assert_eq!(
                (CrDir::from(true), CrDir::from(false)),
                (CrDir::Out, CrDir::In)
            );
        }

        /// An element's view indexes a field array by its declared index type, as the path does.
        #[test]
        fn an_element_view_indexes_a_field_array_by_its_index_type() {
            let mut m = Bank::default().create();
            let bit = |n| super::Bit::try_from(n).expect("a bit");
            m.set_bit(1, bit(2));
            assert!(m.bit_by_view(1, bit(2)), "the bit set");
            assert!(
                !m.bit_by_view(1, bit(3)) && !m.bit_by_view(0, bit(2)),
                "another bit or element"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::bank::Bank;
    type Model = <Bank as sim_periph::model::Description>::Model;
    use sim_periph::model::{Description, ModelDef};
    use sim_periph::{Env, Instance, Instant, Mmio, Size, StandInHost, instance_of};

    /// A bank in its instance and its host.
    fn bank() -> (Box<dyn Instance<StandInHost>>, StandInHost) {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let m = instance_of::<Model, StandInHost>(row, Bank::default().create());
        (m, StandInHost::default())
    }

    fn at(offset: u32) -> (sim_periph::regs::Access, Mmio) {
        let table = <Model as ModelDef>::REGISTERS.expect("a model with registers has a table");
        let located = (table.locate)(offset, Size::Word).expect("a register");
        let access = located.expect("a register");
        (access, Mmio::new(offset, Size::Word, Instant::ZERO))
    }

    fn env(host: &mut StandInHost) -> Env<'_, StandInHost> {
        Env {
            now: Instant::ZERO,
            host,
        }
    }

    /// Writes `value` to `offset` and reads `SEEN`: the channel and the line the methods got.
    fn seen_after(
        m: &mut dyn Instance<StandInHost>,
        host: &mut StandInHost,
        offset: u32,
        value: u32,
    ) -> (u32, u32) {
        let (access, mmio) = at(offset);
        m.write(access, mmio, value, &mut env(host))
            .expect("the write answers");
        let (access, mmio) = at(0x18);
        let seen = m
            .read(access, mmio, &mut env(host))
            .value
            .expect("the read answers");
        (seen & 0xFF, seen >> 8)
    }

    #[test]
    fn element_0_of_an_array_indexed_from_12_is_channel_12() {
        let (mut m, mut host) = bank();
        assert_eq!(seen_after(&mut *m, &mut host, 0x0, 1).0, 12, "element 0");
        assert_eq!(seen_after(&mut *m, &mut host, 0xC, 1).0, 15, "element 3");
    }

    #[test]
    fn a_field_array_method_takes_its_declared_index_type() {
        let (mut m, mut host) = bank();
        // One method call per element, in element order: each writes the line it gets.
        assert_eq!(
            seen_after(&mut *m, &mut host, 0x10, 1 << 5).1,
            7,
            "the last element"
        );
        let (access, mmio) = at(0x10);
        let lines = m.read(access, mmio, &mut env(&mut host)).value;
        assert_eq!(lines, Ok(1 << 5), "element 5 is line 5");
    }
}
