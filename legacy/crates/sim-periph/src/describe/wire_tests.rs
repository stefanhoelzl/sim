use super::*;

/// A host that grants every range and records what reaches it.
#[derive(Default)]
struct Recording {
    order: u64,
    covered: usize,
    flips: usize,
    touched: Vec<(SlotId, u64)>,
    booked: Vec<(SlotId, HandlerEffects)>,
}

impl EntrySink for Recording {
    fn flip(&mut self, _: &EntryReaders) {
        self.flips += 1;
    }
}

impl RegisterHost for Recording {
    fn order(&mut self) -> &mut u64 {
        &mut self.order
    }

    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        self.covered += covered.len();
        granted.fill(true);
    }

    fn touch(&mut self, slot: SlotId, now: Instant) {
        self.touched.push((slot, now.as_ps()));
    }

    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        self.booked.push((slot, effects));
    }
}

#[test]
fn a_lent_host_forwards_the_order_the_grants_the_flips_and_the_bookings() {
    let mut host = Recording::default();
    let mut lent = Lent(&mut host);
    assert_eq!(format!("{lent:?}"), "Lent");
    *lent.order() += 3;
    let mut granted = [false];
    lent.defer(&[Covered::source(0..4)], &mut granted);
    lent.flip(&EntryReaders::default());
    let slot = SlotId::new(2);
    lent.touch(slot, Instant::from_ps(7));
    let effects = HandlerEffects {
        outputs: true,
        timer: None,
    };
    lent.after(slot, effects);
    assert_eq!(granted, [true], "the host's grant, not a refusal");
    assert_eq!(
        (host.order, host.covered, host.flips),
        (3, 1, 1),
        "the order, the range asked, the flip"
    );
    assert_eq!(host.touched, [(slot, 7)]);
    assert_eq!(host.booked, [(slot, effects)]);
}

/// A loop: each item `rx` samples comes back on `tx`, which is wired to `rx`, its own source.
#[sim_regs_macro::model]
mod echo {
    use crate::{Sampled, State, Stream};

    /// The loop's description.
    pub struct Echo {}

    struct Model {
        pub tx: Stream<u8>,
        pub rx: Sampled<Stream<u8>>,
        taken: State<u32>,
    }

    impl Model {
        #[on(rx)]
        fn echo(&mut self, items: &[u8]) {
            for &item in items {
                *self.taken += 1;
                self.tx.push(item);
            }
        }
    }

    /// The items `rx` took.
    pub(super) fn taken(model: &Model) -> u32 {
        *model.taken
    }

    /// Pushes `item` on `tx`.
    pub(super) fn push(model: &mut Model, item: u8) {
        model.tx.push(item);
    }
}

/// The model of the loop.
type EchoModel = <echo::Echo as crate::model::Description>::Model;

/// The loop's instance, its first item on `tx`, and its wire from `tx` to `rx`.
struct Looped {
    m: Box<dyn crate::Instance<crate::StandInHost>>,
    host: crate::StandInHost,
    wire: Wire<Stream<u8>, EchoModel, EchoModel>,
}

impl Looped {
    fn new() -> Self {
        use crate::model::Description;
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut model = echo::Echo::default().create();
        echo::push(&mut model, 7);
        let mut looped = Self {
            m: crate::instance_of::<EchoModel, crate::StandInHost>(row, model),
            host: crate::StandInHost::default(),
            wire: Wire::new(EchoModel::__stream_tx(), EchoModel::__input_rx()),
        };
        looped.m.consume(&mut |_| true);
        looped.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut looped.host,
        });
        looped.deliver(0);
        looped
    }

    /// The commit of instant `ps`: the wire delivers `tx` to `rx`, which asks for its sampling; then the instant
    /// ends.
    fn deliver(&mut self, ps: u64) {
        self.m.commit(&mut self.host);
        let instance: &mut dyn Any = &mut *self.m;
        let stored = self
            .wire
            .store((None, instance), Instant::from_ps(ps), &mut self.host);
        assert!(stored.timer, "the delivery asks for a sampling");
        self.m.end_instant(&mut self.host);
    }

    /// The instant `ps`: the sampling echoes the items, and the commit delivers them again.
    fn round(&mut self, ps: u64) {
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        assert_eq!(self.m.fire_timer(env), crate::Fire::Framework);
        self.deliver(ps);
    }

    fn taken(&self) -> u32 {
        let instance: &dyn Any = &*self.m;
        echo::taken(
            instance
                .downcast_ref::<crate::instance::InstanceOf<EchoModel>>()
                .expect("the loop")
                .model(),
        )
    }
}

#[test]
fn a_stream_wired_to_its_own_source_delivers_its_items_and_allocates_nothing_in_steady_state() {
    let mut looped = Looped::new();
    for round in 1..=4 {
        looped.round(round);
    }
    assert_eq!(looped.taken(), 4, "the one item went round four times");
    assert_eq!(
        looped.m.stream_output(EchoModel::__stream_tx()).count(),
        5,
        "and came back each time"
    );
    let info = allocation_counter::measure(|| looped.round(5));
    assert_eq!(info.count_total, 0);
    assert_eq!(looped.taken(), 5);
}

#[test]
fn a_stream_wired_to_its_own_source_joins_by_counting_its_items() {
    use crate::model::Description;
    let row = sim_types::track::Row::try_from(1).expect("a row");
    let mut model = echo::Echo::default().create();
    echo::push(&mut model, 7);
    let mut looped = Looped {
        m: crate::instance_of::<EchoModel, crate::StandInHost>(row, model),
        host: crate::StandInHost::default(),
        wire: Wire::new(EchoModel::__stream_tx(), EchoModel::__input_rx()),
    };
    let instance: &mut dyn Any = &mut *looped.m;
    looped.wire.join(
        (None, instance),
        &mut Env {
            now: Instant::from_ps(5),
            host: &mut Lent(&mut Recording::default()),
        },
    );
    let instance: &mut dyn Any = &mut *looped.m;
    let stored = looped
        .wire
        .store((None, instance), Instant::from_ps(10), &mut looped.host);
    assert!(!stored.timer, "the joined item is counted, not delivered");
    assert_eq!(looped.taken(), 0);
}

/// A requester whose acknowledges come from its own stream `tx`: a noted stream input wired to its own source.
#[sim_regs_macro::model]
mod own_acks {
    use crate::model::noted::Note;
    use crate::model::{Ack, Requester};
    use crate::{State, Stream};

    /// The requester's description.
    pub struct OwnAcks {}

    struct Model {
        pub tx: Stream<Ack>,
        pub dma: Requester<bool>,
        acked: State<u32>,
    }

    impl Model {
        /// The request: never.
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub fn`, in a private test module"
        )]
        pub fn dma(&self) -> bool {
            false
        }

        #[on_noted(dma)]
        fn acknowledged(&mut self, note: Note<()>) {
            let _ = note;
            *self.acked += 1;
        }
    }

    /// The acknowledges taken.
    pub(super) fn acked(model: &Model) -> u32 {
        *model.acked
    }

    /// Acknowledges a beat on `tx`.
    pub(super) fn ack(model: &mut Model) {
        model.tx.push(Ack { last: false });
    }
}

#[test]
fn a_noted_stream_wired_to_its_own_source_notes_each_item() {
    use crate::model::Description;
    type Model = <own_acks::OwnAcks as Description>::Model;
    let row = sim_types::track::Row::try_from(1).expect("a row");
    let mut model = own_acks::OwnAcks::default().create();
    own_acks::ack(&mut model);
    own_acks::ack(&mut model);
    let mut m = crate::instance_of::<Model, crate::StandInHost>(row, model);
    let mut host = crate::StandInHost::default();
    m.start(&mut Env {
        now: Instant::ZERO,
        host: &mut host,
    });
    let wire =
        Wire::<Stream<crate::Ack>, Model, Model>::new(Model::__stream_tx(), Model::__input_dma());
    let instance: &mut dyn Any = &mut *m;
    let _ = wire.store((None, instance), Instant::from_ps(10), &mut host);
    let env = &mut Env {
        now: Instant::from_ps(20),
        host: &mut host,
    };
    assert_eq!(m.fire_timer(env), crate::Fire::Framework);
    let instance: &dyn Any = &*m;
    let model = instance
        .downcast_ref::<crate::instance::InstanceOf<Model>>()
        .expect("the requester")
        .model();
    assert_eq!(own_acks::acked(model), 2, "both acknowledges noted");
}
