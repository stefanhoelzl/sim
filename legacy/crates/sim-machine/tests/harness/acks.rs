//! The connectors of a group in a harness: the handle of one line records its acknowledges, as the handle of a
//! single connector does, and a cloned handle names the same ports.

use sim_machine::{Harness, Partner};
use sim_periph::model::{Ack, Handshake};
use sim_periph::{Freq, Instant, SimDuration};

use dmac::Dmac;

/// A DMA controller by request lines: each rise of a line's request is acknowledged on that line.
#[sim_regs_macro::model]
pub mod dmac {
    use sim_periph::model::noted::{Note, NoteChange};
    use sim_periph::model::{Ack, Handshake};
    use sim_periph::{Clock, Each, Polled, PortIndex, PortNumber};

    /// A request line.
    pub type Line = PortNumber<0, 3>;

    /// The controller's description.
    pub struct Dmac {}

    struct Model {
        #[sampled(clock = *self.hclk)]
        pub req: Each<Line, Handshake<bool>>,
        pub hclk: Polled<Clock>,
    }

    impl Model {
        #[on_noted(req)]
        fn requested(&mut self, note: Note<bool>) {
            let line = Line::from_index(note.line);
            if let (NoteChange::Level(true), Some(line)) = (note.change, line) {
                self.req.ack(line, Ack { last: true });
            }
        }
    }
}

#[test]
fn a_group_line_records_every_acknowledge_with_its_instant() {
    let dmac = Dmac::default();
    let (line, hclk) = (dmac.req(2), dmac.hclk());
    let mut h = Harness::default()
        .join(dmac)
        .build()
        .expect("the harness builds");
    h.clock(&hclk, Freq::hz(1_000_000).expect("a rate"));
    let partner = h.partner(&line);
    h.drive(partner.output(), true);
    h.advance(SimDuration::from_ps(3_000_000));
    h.drive(partner.output(), false);
    h.advance(SimDuration::from_ps(1_000_000));
    h.drive(partner.output(), true);
    h.advance(SimDuration::from_ps(3_000_000));
    let ack = Ack { last: true };
    assert_eq!(
        h.history(partner.input()),
        [
            (Instant::from_ps(1_000_000), ack),
            (Instant::from_ps(5_000_000), ack)
        ],
        "one acknowledge per rise, at the first edge of hclk after it (the rise at 4 us: 5 us)"
    );
}

#[test]
fn a_cloned_connector_handle_records_the_same_line() {
    let dmac = Dmac::default();
    let line = dmac.req(1);
    let (copy, hclk) = (line.clone(), dmac.hclk().clone());
    let mut h = Harness::default()
        .join(dmac)
        .build()
        .expect("the harness builds");
    h.clock(hclk, Freq::hz(1_000_000).expect("a rate"));
    let (theirs, ours) = (h.partner(&line), h.partner(copy));
    h.drive(ours.output().clone(), true);
    h.advance(SimDuration::from_ps(3_000_000));
    assert_eq!(h.history(theirs.input().clone()).len(), 1);
    assert_eq!(h.history(theirs.input()), h.history(ours.input()));
}

/// Drives the request of a line high for 3 us, then low for 1 us: one acknowledge.
fn request(h: &mut Harness, partner: &Partner<Dmac, Handshake<bool>>) {
    h.drive(partner.output(), true);
    h.advance(SimDuration::from_ps(3_000_000));
    h.drive(partner.output(), false);
    h.advance(SimDuration::from_ps(1_000_000));
}

/// A restore puts the recorder of the acknowledges back to the snapshot (the history and the count of items it
/// saw), so the acknowledges after it are recorded as in a run without the snapshot.
#[test]
fn a_restore_puts_the_acknowledge_history_back_and_records_the_run_from_there() {
    let run = |restored: bool| {
        let dmac = Dmac::default();
        let (line, hclk) = (dmac.req(0), dmac.hclk());
        let mut h = Harness::default()
            .join(dmac)
            .build()
            .expect("the harness builds");
        h.clock(&hclk, Freq::hz(1_000_000).expect("a rate"));
        let partner = h.partner(&line);
        request(&mut h, &partner);
        if restored {
            let snapshot = h.snapshot().expect("a snapshot");
            request(&mut h, &partner);
            h.restore(&snapshot).expect("the restore");
            assert_eq!(h.history(partner.input()).len(), 1, "back to the snapshot");
        }
        request(&mut h, &partner);
        request(&mut h, &partner);
        h.history(partner.input())
    };
    let straight = run(false);
    assert_eq!(straight.len(), 3, "one acknowledge per rise: {straight:?}");
    assert_eq!(run(true), straight);
}
