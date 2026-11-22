//! A `#[model]` model resets itself in an action (model.md "Reset"): `self.reset(kind)` writes the cells and restarts
//! the anchors at once, so a value the action loads after it stays, and right after the action the framework joins
//! every input that doesn't survive the kind again (ports.md "Joining"), so a level already high gives no edge. The
//! tests drive the model's instance ([`sim_periph::instance_of`]) and hand each wire's value to its port by hand.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// The register list of `Tamp`: `SET.V` writes `bkp` and `other`, `BKP` and `OTHER` read them, `CTL` arms the noted
/// and timeline reactions (`ARM`) and resets from a write (`SYS`, `BOTH`), `LOAD.V` resets and loads `other`,
/// `FIRE.AFTER` records the trigger's event that many ps later, a read of `RST` resets, and `COUNTS` reads `rises`,
/// `kept`, and `taken`.
macro_rules! tamp_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SET @ 0x0 reset 0x0 { V @ 0:16 rw; }
            BKP @ 0x4 reset 0x0 { V @ 0:16 ro; }
            OTHER @ 0x8 reset 0x0 { V @ 0:16 ro; }
            CTL @ 0xC reset 0x0 { ARM @ 0 rw; SYS @ 1 rw; BOTH @ 2 rw; }
            LOAD @ 0x10 reset 0x0 { V @ 0:16 rw; }
            FIRE @ 0x14 reset 0x0 { AFTER @ 0:16 rw; }
            RST @ 0x18 reset 0x0 { V @ 0:8 ro; }
            COUNTS @ 0x1C reset 0x0 { RISES @ 0:8 ro; KEPT @ 8:8 ro; TAKEN @ 16:8 ro; }
        } }
    };
}

/// The tamper and backup registers (TAMP) of model.md's example: a system reset from `sys_rst` keeps `bkp`, a backup
/// reset from `backup_rst` resets everything; `keep` is an input that survives a system reset, `irq` a noted line.
/// `rises`, `kept`, and `taken` count the reactions to `sys_rst`, `keep`, and `irq` across every reset.
#[sim_regs_macro::model(regs = tamp_regs)]
pub mod tamp {
    use sim_periph::model::noted::{Note, NoteChange};
    use sim_periph::time::LevelChange;
    use sim_periph::{FieldWrite, Level, Polled, Sampled, SimDuration, Stamp, State, Step};
    use sim_regs_macro::ResetKind;

    /// The reset kinds of the TAMP.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
        /// The backup domain reset.
        Backup,
    }

    /// The TAMP's description.
    pub struct Tamp {}

    struct Model {
        pub sys_rst: Sampled<Level>,
        pub backup_rst: Sampled<Level>,
        #[survives(System)]
        pub keep: Sampled<Level>,
        #[noted]
        pub irq: Polled<Level>,
        #[survives(System)]
        bkp: State<u16>,
        other: State<u16>,
        armed: State<bool>,
        fire: Stamp,
        #[survives(System, Backup)]
        rises: State<u8>,
        #[survives(System, Backup)]
        kept: State<u8>,
        #[survives(System, Backup)]
        taken: State<u8>,
    }

    impl Model {
        #[on(sys_rst, when = change.is_rising())]
        fn system_reset(&mut self) {
            *self.rises += 1;
            self.reset(Reset::System);
        }

        #[on(backup_rst, when = change.is_rising())]
        fn backup_reset(&mut self) {
            self.reset(Reset::Backup);
        }

        #[on(keep, when = change.is_rising())]
        fn keep_rose(&mut self) {
            *self.kept += 1;
        }

        #[on(Step::events(&self.fire))]
        fn fired(&mut self) {
            if *self.armed {
                self.reset(Reset::Backup);
            }
        }

        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            *self.taken += 1;
            if *self.armed && note.change == NoteChange::Level(Level::High) {
                self.reset(Reset::System);
            }
        }

        #[write(SET.V)]
        fn set(&mut self, req: FieldWrite<TampSet, u16>) {
            let value = req.written();
            *self.bkp = value;
            *self.other = value;
        }

        #[read(BKP.V)]
        fn bkp_value(&self) -> u16 {
            *self.bkp
        }

        #[read(OTHER.V)]
        fn other_value(&self) -> u16 {
            *self.other
        }

        #[write(CTL.ARM)]
        fn arm(&mut self, req: FieldWrite<TampCtl, bool>) {
            *self.armed = req.written();
        }

        #[write(CTL.SYS)]
        fn system(&mut self, req: FieldWrite<TampCtl, bool>) {
            if req.written() {
                self.reset(Reset::System);
            }
        }

        #[write(CTL.BOTH)]
        fn both(&mut self, req: FieldWrite<TampCtl, bool>) {
            if req.written() {
                self.reset(Reset::System);
                self.reset(Reset::Backup);
            }
        }

        #[write(LOAD.V)]
        fn load(&mut self, req: FieldWrite<TampLoad, u16>) {
            self.reset(Reset::Backup);
            *self.other = req.written();
        }

        #[write(FIRE.AFTER)]
        fn fire_after(&mut self, req: FieldWrite<TampFire, u16>) {
            self.fire
                .record_after(SimDuration::from_ps(req.written().into()));
        }

        #[read(RST.V)]
        fn read_reset(&mut self) -> u8 {
            self.reset(Reset::System);
            0
        }

        #[read(COUNTS.RISES)]
        fn rises(&self) -> u8 {
            *self.rises
        }

        #[read(COUNTS.KEPT)]
        fn kept(&self) -> u8 {
            *self.kept
        }

        #[read(COUNTS.TAKEN)]
        fn taken(&self) -> u8 {
            *self.taken
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::Level;
        use sim_periph::model::ModelInput;

        /// `sys_rst`, input 0.
        pub const SYS_RST: ModelInput<Model, Level> = Model::__input_sys_rst();
        /// `backup_rst`, input 1.
        pub const BACKUP_RST: ModelInput<Model, Level> = Model::__input_backup_rst();
        /// `keep`, input 2.
        pub const KEEP: ModelInput<Model, Level> = Model::__input_keep();
        /// `irq`, input 3.
        pub const IRQ: ModelInput<Model, Level> = Model::__input_irq();
    }
}

use sim_periph::model::{Description, InputValue, ModelDef, ModelInput};
use sim_periph::{Env, Fire, Instance, Instant, Level, Mmio, Size, StandInHost};
use tamp::Tamp;
use tamp::ports::{BACKUP_RST, IRQ, KEEP, SYS_RST};
type Model = <Tamp as sim_periph::model::Description>::Model;

const SET: u32 = 0x0;
const BKP: u32 = 0x4;
const OTHER: u32 = 0x8;
const CTL: u32 = 0xC;
const LOAD: u32 = 0x10;
const FIRE: u32 = 0x14;
const RST: u32 = 0x18;
const COUNTS: u32 = 0x1C;
/// `CTL.ARM`, `CTL.SYS`, and `CTL.BOTH`.
const ARM: u32 = 1;
const SYS: u32 = 2;
const BOTH: u32 = 4;

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// The TAMP's instance, started at 0, with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Tamp::default().create()),
            host: StandInHost::default(),
        };
        rig.m.move_to(std::num::NonZeroU32::MIN, 1);
        rig.m.start(&mut env(&mut rig.host, 0));
        rig
    }

    /// The model's next entry at `ps`.
    fn entry(&mut self, ps: u64) -> Fire {
        self.m.fire_timer(&mut env(&mut self.host, ps))
    }

    /// The wire of `port` changes to `value` at `ps`.
    fn store<V: InputValue>(&mut self, port: ModelInput<Model, V>, value: V, ps: u64) {
        let at = Instant::from_ps(ps);
        self.m.store_input(port, (value, at), &mut self.host);
    }

    /// Every entry due up to `ps` runs at its instant, then the commit of that instant; the instants that ran.
    fn run_to(&mut self, ps: u64) -> Vec<u64> {
        let mut ran = Vec::new();
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            let at = at.as_ps();
            while self.entry(at) != Fire::Nothing {}
            self.commit();
            ran.push(at);
        }
        ran
    }

    /// The commit of the instant: the triggers scheduled.
    fn commit(&mut self) {
        let mut host = StandInHost::default();
        self.m.commit_clocks(&mut |_, _| {}, &mut host);
    }

    /// The register access at `offset` and `ps`.
    fn at(offset: u32, ps: u64) -> (sim_periph::regs::Access, Mmio) {
        let table = <Model as ModelDef>::REGISTERS.expect("registers");
        let located = (table.locate)(offset, Size::Word).expect("a register");
        let access = located.expect("a register");
        (access, Mmio::new(offset, Size::Word, Instant::from_ps(ps)))
    }

    fn write(&mut self, offset: u32, value: u32, ps: u64) {
        let (access, mmio) = Self::at(offset, ps);
        let env = &mut env(&mut self.host, ps);
        self.m
            .write(access, mmio, value, env)
            .expect("the write answers");
        self.commit();
    }

    fn read(&mut self, offset: u32, ps: u64) -> u32 {
        let (access, mmio) = Self::at(offset, ps);
        let env = &mut env(&mut self.host, ps);
        self.m
            .read(access, mmio, env)
            .value
            .expect("the read answers")
    }

    /// `bkp` and `other` at `ps`.
    fn cells(&mut self, ps: u64) -> (u32, u32) {
        (self.read(BKP, ps), self.read(OTHER, ps))
    }

    /// `rises`, `kept`, and `taken` at `ps`.
    fn counts(&mut self, ps: u64) -> (u32, u32, u32) {
        let counts = self.read(COUNTS, ps);
        (counts & 0xFF, (counts >> 8) & 0xFF, counts >> 16)
    }

    /// The wire of `port` rises at `ps`, and its sampling runs.
    fn rise(&mut self, port: ModelInput<Model, Level>, ps: u64) {
        self.store(port, Level::High, ps);
        self.run_to(ps + 1_000);
    }
}

#[test]
fn a_system_reset_keeps_bkp_and_a_backup_reset_resets_everything() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    assert_eq!(rig.cells(10), (7, 7));
    rig.rise(SYS_RST, 100);
    assert_eq!(rig.cells(2_000), (7, 0), "`bkp` survives the system reset");
    assert_eq!(
        rig.counts(2_000),
        (1, 0, 1),
        "one rise of `sys_rst`; the reset noted `irq`'s low level again, which the next entry took"
    );
    rig.write(SET, 9, 3_000);
    rig.rise(BACKUP_RST, 4_000);
    assert_eq!(
        rig.cells(6_000),
        (0, 0),
        "the backup reset resets everything"
    );
}

#[test]
fn a_level_already_high_gives_no_edge_after_the_rejoin() {
    let mut rig = Rig::new();
    rig.rise(BACKUP_RST, 100);
    rig.write(SET, 7, 2_000);
    rig.rise(SYS_RST, 3_000);
    rig.run_to(10_000);
    assert_eq!(
        rig.cells(10_000),
        (7, 0),
        "`backup_rst` joined high at the system reset: no backup reset"
    );
    assert_eq!(
        rig.counts(10_000).0,
        1,
        "`sys_rst` joined high: no second rise"
    );
    rig.store(SYS_RST, Level::Low, 11_000);
    rig.run_to(12_000);
    rig.rise(SYS_RST, 13_000);
    assert_eq!(rig.counts(15_000).0, 2, "a rise after the join reacts");
}

#[test]
fn a_reset_from_a_write_runs_its_cells_at_once_so_a_value_loaded_after_it_stays() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.write(LOAD, 5, 20);
    assert_eq!(rig.cells(20), (0, 5), "the backup reset, then the load");
}

#[test]
fn a_reset_from_a_write_rejoins_so_a_rise_in_flight_gives_no_reaction() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.store(SYS_RST, Level::High, 100);
    rig.write(CTL, SYS, 100);
    assert_eq!(rig.cells(100), (7, 0), "the system reset of the write");
    rig.run_to(10_000);
    assert_eq!(
        rig.counts(10_000).0,
        0,
        "`sys_rst` joined high at the reset"
    );
}

#[test]
fn a_reset_from_a_read_action_rejoins_too() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.store(SYS_RST, Level::High, 100);
    assert_eq!(rig.read(RST, 100), 0);
    assert_eq!(rig.cells(100), (7, 0), "the system reset of the read");
    rig.run_to(10_000);
    assert_eq!(
        rig.counts(10_000).0,
        0,
        "`sys_rst` joined high at the reset"
    );
}

#[test]
fn an_input_that_survives_the_kind_keeps_its_change_in_flight() {
    let mut rig = Rig::new();
    rig.store(KEEP, Level::High, 100);
    rig.write(CTL, SYS, 100);
    rig.run_to(10_000);
    assert_eq!(
        rig.counts(10_000).1,
        1,
        "`keep` survives a system reset: its rise reacts"
    );
}

#[test]
fn two_resets_in_one_action_rejoin_every_input_that_survives_not_both() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.store(KEEP, Level::High, 100);
    rig.write(CTL, BOTH, 100);
    assert_eq!(rig.cells(100), (0, 0), "both resets wrote their cells");
    rig.run_to(10_000);
    assert_eq!(
        rig.counts(10_000).1,
        0,
        "`keep` doesn't survive the backup reset: it joined high, no reaction"
    );
}

#[test]
fn a_reset_from_a_noted_reaction_notes_the_line_again() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.write(CTL, ARM, 20);
    rig.store(IRQ, Level::High, 100);
    assert_eq!(rig.entry(200), Fire::Framework);
    assert_eq!(
        rig.cells(200),
        (7, 0),
        "the noted reaction reset the system"
    );
    assert_eq!(rig.counts(200).2, 1);
    assert_eq!(
        rig.entry(300),
        Fire::Framework,
        "the reset noted the high line again"
    );
    assert_eq!(rig.counts(300).2, 2, "taken again, unarmed: no reset");
    rig.run_to(10_000);
    assert_eq!(rig.counts(10_000).2, 2, "nothing noted any more");
}

#[test]
fn a_reset_from_the_overflow_wake_of_a_noted_line_notes_it_again() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.write(CTL, ARM, 20);
    for (ps, level) in [
        (100, Level::High),
        (110, Level::Low),
        (120, Level::High),
        (130, Level::Low),
    ] {
        rig.store(IRQ, level, ps);
    }
    assert_eq!(rig.counts(140).2, 0, "four changes fill the line's buffer");
    rig.store(IRQ, Level::High, 150);
    assert_eq!(
        rig.counts(150).2,
        4,
        "the fifth took the four buffered first"
    );
    assert_eq!(rig.cells(150), (7, 0), "the first high reset the system");
    assert_eq!(rig.entry(200), Fire::Framework);
    assert_eq!(
        rig.counts(200).2,
        6,
        "the low the reset noted again, then the fifth change"
    );
}

#[test]
fn a_reset_from_a_trigger_runs_after_its_action() {
    let mut rig = Rig::new();
    rig.write(SET, 7, 10);
    rig.write(FIRE, 100, 20);
    rig.run_to(1_000);
    assert_eq!(
        rig.cells(1_000),
        (7, 7),
        "unarmed: the trigger resets nothing"
    );
    rig.write(CTL, ARM, 1_100);
    rig.write(FIRE, 100, 1_150);
    rig.run_to(1_249);
    rig.store(SYS_RST, Level::High, 1_250);
    assert_eq!(rig.run_to(5_000).first(), Some(&1_250), "the trigger first");
    assert_eq!(rig.cells(5_000), (0, 0), "the trigger's backup reset");
    assert_eq!(rig.counts(5_000).0, 0, "`sys_rst` joined high at the reset");
}
