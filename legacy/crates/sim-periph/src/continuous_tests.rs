//! The rules of `#[continuous]` methods that need the instance's own seams (timelines.md "Anchors and
//! continuation"), on a `#[model]` model in an [`InstanceOf`](super::InstanceOf): a read in the instant stores
//! nothing until the commit, and a write that turns an anchor red ends the writer's block. The rules that need no
//! seam of the instance run on the harness, in `sim-machine`'s `tests/periph/continuous.rs`.

use crate::host::Booking;
use crate::model::{Description, ModelDef};
use crate::{Env, Instance, Instant, Mmio, Served, Size, SlotId, StandInHost};

/// The registers of `Count`: `CNT` reads the counter at the read's instant and loads it; a `COPY` write copies the
/// counter's value at its instant.
macro_rules! count_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { CNT @ 0:16 rw; }
            COPY @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A counter of the root clock divided by 10.
#[sim_regs_macro::model(regs = count_regs)]
mod count {
    use crate::FieldWrite;
    use crate::model::Effects;
    use crate::time::{Clock, Counter};

    /// The counter's description.
    pub struct Count {}

    struct Model {}

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(Clock::root().divide(10))
        }

        #[read(CNT)]
        fn cnt_read(&mut self, fx: &mut Effects) -> u32 {
            fx.value(&self.cnt())
        }

        #[write(CNT.CNT)]
        fn cnt_written(&mut self, req: FieldWrite<CountCnt, u16>) {
            self.cnt_mut().load(req.written().into());
        }

        #[write(COPY.V)]
        fn copy(&mut self, fx: &mut Effects) {
            *self.copy.v = fx.value(&self.cnt());
        }
    }

    /// The stored anchors of `model`, as a snapshot holds them.
    pub(super) fn stored(model: &Model) -> serde_json::Value {
        serde_json::to_value(&model.__anchors).unwrap()
    }
}

/// The model of `Count`.
type CountModel = <count::Count as Description>::Model;

const CNT: u32 = 0x0;
const COPY: u32 = 0x4;

/// A word access of `offset` at `ps`, with its decoded register.
fn at(offset: u32, ps: u64) -> (crate::regs::Access, Mmio) {
    let located = (CountModel::REGISTERS.unwrap().locate)(offset, Size::Word).unwrap();
    let access = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
    (located.unwrap(), access)
}

/// The commit phase, the quiet point, and the end of the instant of `slot`, as the owner runs them after a handler.
fn quiet<H: crate::Host>(slot: &mut dyn Instance<H>) {
    let flips = &mut StandInHost::default();
    let _ = slot.commit(flips);
    let _ = slot.commit_clocks(&mut |_, _| {}, flips);
    slot.end_instant(flips);
}

/// The model of the instance in `slot`.
fn model_in<H: crate::Host>(slot: &dyn Instance<H>) -> &CountModel {
    (slot as &dyn std::any::Any)
        .downcast_ref::<super::InstanceOf<CountModel>>()
        .unwrap()
        .model()
}

/// A counter started at 0 through `env`, after its first instant.
fn started<H: crate::Host>(env: &mut Env<'_, H::Bus<'_>>) -> Box<dyn Instance<H>> {
    let row = SlotId::new(3).row();
    let mut slot = crate::instance_of::<CountModel, H>(row, count::Count::default().create());
    slot.start(env);
    quiet(&mut *slot);
    slot
}

#[test]
fn a_read_in_the_instant_stores_nothing_until_the_commit() {
    fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
        Env {
            now: Instant::from_ps(ps),
            host,
        }
    }
    let mut host = StandInHost::default();
    let mut slot = started::<StandInHost>(&mut env(&mut host, 0));
    let before = count::stored(model_in(&*slot));
    let (access, mmio) = at(CNT, 135);
    slot.write(access, mmio, 7, &mut env(&mut host, 135))
        .unwrap();
    let read: Served = slot.read(access, mmio, &mut env(&mut host, 135));
    assert_eq!(read.value, Ok(7), "the read sees the load");
    assert_eq!(count::stored(model_in(&*slot)), before, "no read stores");
    quiet(&mut *slot);
    assert_ne!(
        count::stored(model_in(&*slot)),
        before,
        "the commit stored the load"
    );
}

/// A register write that leaves a `#[continuous]` memo red books an effect that ends the writer's block (the model
/// has no trigger and no clock output): its anchors commit at the write's instant, before the writer runs on and
/// another access of it moves the instance's time.
#[test]
fn a_write_that_turns_an_anchor_red_ends_the_block() {
    let mut host = Booking::default();
    let mut slot = started::<Booking>(&mut host.env(0));
    for (reg, value, outputs) in [(COPY, 0, false), (CNT, 7, true)] {
        let (access, mmio) = at(reg, 55);
        host.booked.clear();
        slot.write(access, mmio, value, &mut host.env(55)).unwrap();
        let effects: Vec<_> = host
            .booked
            .iter()
            .map(|(_, effects)| effects.outputs)
            .collect();
        assert_eq!(effects, [outputs], "write of {reg:#x}");
    }
}
