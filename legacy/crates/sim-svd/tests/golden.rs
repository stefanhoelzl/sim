//! Golden tests: the generator output for the demo fixture is exactly `fixtures/demo_v1.rs`, for the
//! register-array fixture exactly `fixtures/arrays_v1.rs`. The golden modules are also compiled here, so
//! their own self-tests run, and a `#[model]` module over each one's register list (`demo_regs!`, `dma_regs!`)
//! shows on the bus what the SVD and the overrides give: per-instance resets, array strides, and field modes.
//! Regenerate after an intended change: `target/debug/svd2regs tests/fixtures/<name>.svd
//! tests/fixtures/<name>.overrides.toml tests/fixtures/<name>_v1.rs` (from `crates/sim-svd`).

#[expect(
    unreachable_pub,
    reason = "generated register module (`svd2regs` golden fixture): its `pub` API is private inside a test crate"
)]
#[path = "fixtures/demo_v1.rs"]
mod demo_v1;

/// The register-array fixture (`dim` registers and a `dim` cluster).
#[expect(
    unreachable_pub,
    reason = "generated register module (`svd2regs` golden fixture): its `pub` API is private inside a test crate"
)]
#[path = "fixtures/arrays_v1.rs"]
mod arrays_v1;

/// The peripheral-window fixture (`svd2regs --map`).
#[expect(
    unreachable_pub,
    reason = "generated window module (`svd2regs --map` golden fixture): its `pub` API is private inside a test crate"
)]
#[path = "fixtures/windows_v1.rs"]
mod windows_v1;

use std::marker::PhantomData;

use sim_periph::model::ModelDef;
use sim_periph::regs::Access;
use sim_periph::{Env, Instance, Instant, Mmio, Size, StandInHost, instance_of};

/// The generated source without doc-comment lines (`///`, `//!`): doc wording is not part of the golden
/// contract, so doc-only generator changes leave the goldens alone; everything else stays exact.
fn without_docs(src: &str) -> String {
    src.lines()
        .filter(|l| {
            let t = l.trim_start();
            !(t.starts_with("///") || t.starts_with("//!"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_same_code(got: &str, golden: &str) {
    assert_eq!(without_docs(got), without_docs(golden));
}

#[test]
fn doc_only_differences_pass() {
    assert_same_code(
        "//! a\n/// x\nfn f() {}\n",
        "//! b\n    /// y\n    /// z\nfn f() {}\n",
    );
}

#[test]
#[should_panic(expected = "assertion")]
fn code_differences_fail() {
    assert_same_code("/// x\nfn f() {}\n", "/// x\nfn g() {}\n");
}

#[test]
#[should_panic(expected = "assertion")]
fn plain_comment_differences_fail() {
    assert_same_code("// x\nfn f() {}\n", "// y\nfn f() {}\n");
}

#[test]
fn demo_block_matches_the_golden_module() {
    let got = sim_svd::generate(
        include_str!("fixtures/demo.svd"),
        include_str!("fixtures/demo.overrides.toml"),
        "`demo.svd` and `demo.overrides.toml`",
    )
    .unwrap();
    assert_same_code(&got, include_str!("fixtures/demo_v1.rs"));
}

#[test]
fn array_block_matches_the_golden_module() {
    let got = sim_svd::generate(
        include_str!("fixtures/arrays.svd"),
        include_str!("fixtures/arrays.overrides.toml"),
        "`arrays.svd` and `arrays.overrides.toml`",
    )
    .unwrap();
    assert_same_code(&got, include_str!("fixtures/arrays_v1.rs"));
}

#[test]
fn window_map_matches_the_golden_module() {
    let got = sim_svd::memory_map(include_str!("fixtures/windows.svd"), "`windows.svd`").unwrap();
    assert_same_code(&got, include_str!("fixtures/windows_v1.rs"));
}

#[test]
fn windows_come_from_base_address_and_address_block() {
    use sim_types::{Addr, Window};
    let window = |base, size| Window {
        base: Addr::new(base),
        size,
    };
    assert_eq!(windows_v1::UART0, window(0x4001_3800, 0x400));
    assert_eq!(
        windows_v1::SEC_UART0,
        window(0x5001_3800, 0x400),
        "the block of a derived peripheral is inherited"
    );
    assert_eq!(
        windows_v1::DBG,
        window(0xE004_4000, 0x14),
        "the constant name is upper case"
    );
}

/// A model of type `M` in its instance with a stand-in host: word accesses by offset, decoded by the model's
/// register table.
struct Bus<M> {
    instance: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    model: PhantomData<M>,
}

impl<M: ModelDef + Send> Bus<M> {
    fn new(model: M) -> Self {
        let Ok(row) = sim_types::track::Row::try_from(1) else {
            panic!("row 1 is a row")
        };
        Self {
            instance: instance_of::<M, StandInHost>(row, model),
            host: StandInHost::default(),
            model: PhantomData,
        }
    }

    /// The register access of a word at `offset`, `None` where no register is.
    #[track_caller]
    fn at(offset: u32) -> Option<Access> {
        let Some(table) = M::REGISTERS else {
            panic!("a model with registers has a table")
        };
        match (table.locate)(offset, Size::Word) {
            Ok(located) => located,
            Err(e) => panic!("no word access at {offset:#x}: {e:?}"),
        }
    }

    #[track_caller]
    fn register(offset: u32) -> (Access, Mmio) {
        let Some(at) = Self::at(offset) else {
            panic!("no register at {offset:#x}")
        };
        (at, Mmio::new(offset, Size::Word, Instant::ZERO))
    }

    #[track_caller]
    fn write(&mut self, offset: u32, value: u32) {
        let (at, access) = Self::register(offset);
        let mut env = Env {
            now: Instant::ZERO,
            host: &mut self.host,
        };
        assert_eq!(self.instance.write(at, access, value, &mut env), Ok(()));
    }

    #[track_caller]
    fn read(&mut self, offset: u32) -> u32 {
        let (at, access) = Self::register(offset);
        let mut env = Env {
            now: Instant::ZERO,
            host: &mut self.host,
        };
        match self.instance.read(at, access, &mut env).value {
            Ok(value) => value,
            Err(e) => panic!("the read at {offset:#x} fails: {e:?}"),
        }
    }
}

/// A model module over the array fixture's register list: `dim` registers and a `dim` cluster at their strides,
/// with the reset value of `PRIO` the parameter `controller` chooses.
#[sim_regs_macro::model(regs = crate::dma_regs)]
pub mod dma_model {
    /// Which controller the part is: `PRIO` resets to 0x3 in `One`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Controller {
        /// `DMA0`.
        Zero,
        /// `DMA1`.
        One,
    }

    /// The DMA's description.
    pub struct DmaModel {
        #[default(Controller::Zero)]
        controller: Controller,
    }

    struct Model {}

    impl Model {
        /// Sets the transfer-complete flags of channel `c`, `CH_SR.TCF` and `CH_FCR.TCF`, as the hardware does:
        /// through the hidden word write, as no model code sets a read-only or a write-1-to-clear field.
        fn complete(&mut self, c: usize) {
            self.__set_word_ch_sr(c, 0x3);
            self.__set_word_ch_fcr(c, 0x1);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{Controller, DmaModel};
        use sim_periph::model::Description;

        type Bus = crate::Bus<<DmaModel as Description>::Model>;

        #[test]
        fn array_elements_are_registers_at_their_stride() {
            let mut d0 = Bus::new(DmaModel::default().create());
            let mut d1 = Bus::new(
                DmaModel::builder()
                    .controller(Controller::One)
                    .build()
                    .create(),
            );
            assert_eq!(
                (d0.read(0x10), d1.read(0x10)),
                (0, 3),
                "per-instance reset of PRIO[3]"
            );
            d0.write(0x0C, 0xFF);
            assert_eq!(
                (d0.read(0x08), d0.read(0x0C), d0.read(0x10)),
                (0, 0xF, 0),
                "PRIO[2] at 0x4 + 2 * 4, its 4-bit LEVEL"
            );
            d0.write(0x20, 0x1234);
            assert_eq!(
                (d0.read(0x18), d0.read(0x20)),
                (0, 0x1234),
                "CXDAR[1] at 0x18 + 0x8"
            );
            assert_eq!(Bus::at(0x1C), None, "a gap between the CXDAR elements");
        }

        #[test]
        fn channel_group_arrays_share_the_group_stride() {
            let mut d0 = Bus::new(DmaModel::default().create());
            d0.write(0x60, 0x3);
            assert_eq!(
                (d0.read(0x40), d0.read(0x60)),
                (0, 0x3),
                "CH_CR[2] at 0x40 + 2 * 0x10"
            );
            assert_eq!(
                (d0.read(0x44), d0.read(0x54), d0.read(0x64)),
                (0x2, 0x2, 0x2),
                "CH_SR of every channel: IDLE"
            );
            d0.write(0x48, 0x1);
            d0.write(0x68, 0x1);
            assert_eq!(
                (d0.read(0x48), d0.read(0x68)),
                (0, 0),
                "CH_FCR.TCF w1c on every element: a written 1 sets nothing"
            );
            assert_eq!(Bus::at(0x4C), None, "a gap after the channel group");
        }

        /// The modes of a channel group array's fields hold on every element: `CH_SR.TCF` clears on read,
        /// `CH_FCR.TCF` on a written 1.
        #[test]
        fn channel_group_fields_keep_their_modes_on_every_element() {
            let mut m = DmaModel::default().create();
            m.complete(1);
            m.complete(2);
            let mut d0 = Bus::new(m);
            assert_eq!(
                (d0.read(0x54), d0.read(0x64)),
                (0x3, 0x3),
                "CH_SR[1] and [2]: TCF set, IDLE"
            );
            assert_eq!(
                (d0.read(0x54), d0.read(0x64)),
                (0x2, 0x2),
                "TCF ro + rc: the read cleared it"
            );
            assert_eq!(d0.read(0x58), 0x1, "CH_FCR[1].TCF set");
            d0.write(0x58, 0x0);
            assert_eq!(d0.read(0x58), 0x1, "TCF w1c: a written 0 keeps it");
            d0.write(0x58, 0x1);
            d0.write(0x68, 0x1);
            assert_eq!(
                (d0.read(0x58), d0.read(0x68)),
                (0, 0),
                "TCF w1c: a written 1 clears it on every element"
            );
        }
    }
}

/// A model module over the demo fixture's register list: the list `svd2regs` emits is one `#[model]` reads, with
/// the parameter `CTRL.TAG` requires, the reset value of `STATUS` the parameter `unit` chooses, and the reset
/// kinds `DR` and `FLAGS.TGL` survive.
#[sim_regs_macro::model(regs = crate::demo_regs)]
pub mod demo_model {
    use sim_regs_macro::ResetKind;

    /// Whether the part tags.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Tagging {
        /// The part tags.
        Present,
        /// It doesn't.
        Absent,
    }

    /// Which instance the part is: `STATUS` resets to 0x3 in `One`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Unit {
        /// `DEMO0`.
        Zero,
        /// `DEMO1`.
        One,
        /// `DEMO2`.
        Two,
    }

    /// The demo's reset kinds.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset: `DR` and `FLAGS.TGL` survive it.
        System,
        /// The backup domain reset: `FLAGS.TGL` survives it.
        Backup,
    }

    /// The demo's description.
    pub struct DemoModel {
        #[default(Tagging::Present)]
        tagging: Tagging,
        #[default(Unit::Zero)]
        unit: Unit,
    }

    struct Model {}

    impl Model {
        fn ready_err(&self) -> (StatusReady, bool) {
            (*self.status.ready, *self.status.err)
        }

        fn tag(&mut self, tag: u8) -> u8 {
            *self.ctrl.tag = tag;
            *self.ctrl.tag
        }

        fn keep(&mut self, kind: Reset) -> (u32, u8) {
            *self.dr.data = 7;
            *self.flags.tgl = 3;
            self.reset(kind);
            (*self.dr.data, *self.flags.tgl)
        }

        fn configure(&mut self) -> (bool, u8, CtrlSpeed, u8) {
            *self.ctrl.en = true;
            *self.ctrl.presc = 9;
            *self.flags.ovf = false;
            (
                *self.ctrl.en,
                *self.ctrl.presc,
                *self.ctrl.speed,
                *self.ctrl.mode,
            )
        }

        /// Sets `FLAGS.OVF` and `FLAGS.ZC`, a w1c and a w0c flag the hardware sets: through the hidden word write,
        /// as no model code sets a write-1-to-clear field.
        fn set_flags(&mut self) {
            self.__set_word_flags(0x11);
        }

        /// `STATUS.BUSY` mirrors `CMD.GO`, so the bus shows the cell of the write-only field.
        #[read(STATUS.BUSY)]
        fn busy(&self) -> bool {
            *self.cmd.go
        }

        /// `STATUS.FILL_LEVEL` mirrors `CMD.ABORT`, so the bus shows the cell of the write-only field.
        #[read(STATUS.FILL_LEVEL)]
        fn fill_level(&self) -> u8 {
            u8::from(*self.cmd.abort)
        }
    }

    #[test]
    fn the_emitted_list_gives_field_cells() {
        use sim_periph::model::Description;
        let mut m = DemoModel::default().create();
        assert_eq!(
            m.configure(),
            (true, 9, CtrlSpeed::Low, 0),
            "a value enum where every pattern has a value"
        );
    }

    #[test]
    fn the_emitted_list_gives_requires_and_survives() {
        use sim_periph::model::Description;
        let mut m = DemoModel::default().create();
        assert_eq!(m.tag(5), 5);
        assert_eq!(m.keep(Reset::System), (7, 3), "DR and FLAGS.TGL survive it");
        assert_eq!(m.keep(Reset::Backup), (0, 3), "FLAGS.TGL only");
        let mut m = DemoModel::builder()
            .tagging(Tagging::Absent)
            .build()
            .create();
        assert_eq!(m.tag(5), 0, "no TAG field without tagging");
        assert_eq!(m.ready_err(), (StatusReady::Idle, false), "STATUS of DEMO0");
        let m = DemoModel::builder().unit(Unit::One).build().create();
        assert_eq!(
            m.ready_err(),
            (StatusReady::Idle, true),
            "the parameter chooses STATUS of DEMO1"
        );
    }

    #[cfg(test)]
    mod bus {
        use super::{DemoModel, Unit};
        use sim_periph::model::Description;

        type Bus = crate::Bus<<DemoModel as Description>::Model>;

        #[test]
        fn overrides_shape_the_instances() {
            let mut d0 = Bus::new(DemoModel::default().create());
            assert_eq!(d0.read(0x0), 0x100, "SVD reset value: PRESC 1");
            d0.write(0x0, 0xFFFF_FFFF);
            assert_eq!(d0.read(0x0) & 0xF00, 0xF00, "PRESC, kept for DEMO0");
            d0.write(0xC, 0x1234_5678);
            assert_eq!(d0.read(0xC), 0x1234_5678, "DR, renamed from DATA");
            let mut d1 = Bus::new(DemoModel::builder().unit(Unit::One).build().create());
            assert_eq!(d1.read(0x4), 0x3, "STATUS reset of DEMO1");
            assert_eq!(d1.read(0x4), 0x1, "ERR clears on read");
        }

        #[test]
        fn field_modes_reach_the_bus() {
            let mut m = DemoModel::default().create();
            m.set_flags();
            let mut r = Bus::new(m);
            assert_eq!(r.read(0x8) & 0x11, 0x11, "OVF and ZC set");
            r.write(0x8, 0x0000_0011);
            assert_eq!(
                r.read(0x8) & 0x11,
                0x10,
                "OVF w1c: a written 1 clears it; ZC w0c kept by the written 1"
            );
            r.write(0x8, 0x1);
            assert_eq!(
                r.read(0x8) & 0x11,
                0,
                "OVF w1c: a written 1 sets nothing; ZC w0c: a written 0 clears it"
            );
            r.write(0x14, 0x3);
            assert_eq!(r.read(0x14), 0, "CMD write-only");
            assert_eq!(
                r.read(0x4) & 0xFF04,
                0x0004,
                "the cells: GO wo stores the written 1, ABORT wo + w1c is cleared by it"
            );
            r.write(0x18, 0x7);
            r.write(0x18, 0x0);
            assert_eq!(r.read(0x18), 0x7, "EXTRA write-once");
            let mut fresh = Bus::new(DemoModel::default().create());
            assert_eq!(fresh.read(0x18), 0x5, "a new block: reset value");
        }
    }
}
