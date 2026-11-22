//! `#[on(timeline)]` triggers whose `when` guard filters each change, on an instance of a hand-written
//! [`ModelDef`] (the items `#[model]` generates for a guarded trigger, through [`Filtered`]): on a `Seek` timeline of
//! a `bool` only the passing changes get an entry (timelines.md "Triggers on timelines"), a filter no change passes
//! gets none however often the timeline changes, and on a timeline that can't seek every change gets an entry and only
//! a passing one runs the action.

use std::rc::Rc;

use sim_types::track::Row;

use crate::describe::PartState;
use crate::model::{
    CellReader, Description, Dispatch, Effects, GuardKind, ModelCellVisitor, ModelDef, PortTable,
    ReactionCall, ReactionDef, ReactionSource, Watch,
};
use crate::slot::Instance;
use crate::time::anchors::AnchorCommit;
use crate::timer::{ChangeFilter as _, Filtered, SeekFilter as _};
use crate::{
    Anchored, Bus, CatchUpRequest, Change, Clock, Counter, Deferral, Env, Fire, Instant,
    MappedMemory, Stamp, StandInHost, State, TimelineExt,
};

/// The description of [`Edges`].
struct EdgesPart {
    part: Rc<PartState>,
}

impl Description for EdgesPart {
    type Model = Edges;
    type Params = ();
    type Drives = ();
    const NAME: &'static str = "Edges";

    fn part(&self) -> &Rc<PartState> {
        &self.part
    }

    fn params(&self) -> &() {
        &()
    }

    fn create(&self) -> Edges {
        Edges {
            log: State::new(Vec::with_capacity(256)),
            now: Stamp::default(),
        }
    }

    fn extent(&self) -> Option<u32> {
        None
    }
}

/// Three triggers on `five`, true while a counter of 1 ns edges that wraps after 9 is 5: `falls` filters its
/// falls, `never` filters with a guard nothing passes, and `mapped` filters the falls of `five` mapped onto itself,
/// which can't seek. Each action logs (instant in ps, its letter).
struct Edges {
    log: State<Vec<(u64, char)>>,
    /// The instant of the last logged action.
    now: Stamp,
}

impl Edges {
    /// True while the counter is 5.
    fn five() -> impl crate::time::Seek<Value = bool> {
        Anchored::first(Counter::on(Clock::root().divide(1_000)).wrap(9)).reaches(5)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Falls,
    Never,
    Mapped,
}

/// A trigger that filters its changes.
const fn trigger(which: On) -> ReactionDef<Edges> {
    ReactionDef {
        source: ReactionSource::Timeline,
        which,
        guard: GuardKind::Filter,
    }
}

/// The `when` guard of `falls` and `mapped`.
fn falls(change: Change<bool>) -> bool {
    !change.to()
}

impl ModelDef for Edges {
    type Description = EdgesPart;
    type Reset = ();
    type Reaction = On;
    type Output = ();
    type Inputs = ();
    type Outputs = ();
    const REGISTERS: Option<MappedMemory<Self>> = None;
    const PORTS: PortTable<Self> = PortTable {
        inputs: &[],
        outputs: &[],
        streams: &[],
        reactions: &[trigger(On::Falls), trigger(On::Never), trigger(On::Mapped)],
    };

    fn react<C: ReactionCall<Self>>(&mut self, call: Dispatch<'_, On, C>, _: &mut Effects<'_>) {
        let letter = match call.which {
            On::Falls => 'f',
            On::Never => 'n',
            On::Mapped => 'm',
        };
        self.now.record();
        self.log.push((self.now.expect("recorded").as_ps(), letter));
    }

    #[expect(
        clippy::needless_borrow,
        reason = "the call as `#[model]` emits it: the borrow lets method resolution choose the search where the \
                  timeline can seek"
    )]
    fn trigger(&self, which: On, at: Instant) -> Option<Watch> {
        let five = Self::five();
        Some(match which {
            On::Falls => (&Filtered(&five)).watch(at, falls),
            On::Never => (&Filtered(&five)).watch(at, |_: Change<bool>| false),
            On::Mapped => (&Filtered(&five.map(|v| v))).watch(at, falls),
        })
    }

    fn reset_cells(&mut self, (): ()) {}

    fn visit_cells<V: ModelCellVisitor>(&mut self, v: &mut V) {
        v.cell(&mut self.log);
        v.stamp(&mut self.now);
    }

    fn save_cells<V: CellReader>(&self, v: &mut V) {
        v.cell(&self.log);
        v.stamp(&self.now);
    }

    type Anchors = ();
    const CONTINUOUS: usize = 0;

    fn commit_anchors(&mut self, _: &mut AnchorCommit<'_>) {}

    const CLOCK_OUTPUTS: &'static [Option<usize>] = &[];

    fn continuous_clock(&self, _: usize) -> Option<Anchored<Clock>> {
        None
    }

    fn visit_clocks(&self, _: impl FnMut(usize, &Anchored<Clock>)) {}

    fn deferral(&mut self) -> Option<&mut Deferral> {
        None
    }

    fn on_catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {}
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// An instance of [`Edges`] run up to `end` ps, instant by instant as its owner runs it (every entry due fires,
/// then the commit, until the commit moves no entry); what each entry returned, and the instance.
fn run(end: u64) -> (Vec<Fire>, Box<dyn Instance<StandInHost>>) {
    let row = Row::try_from(1).expect("a row");
    let model = EdgesPart {
        part: PartState::new(),
    }
    .create();
    let mut m = super::instance_of::<Edges, StandInHost>(row, model);
    let mut host = StandInHost::default();
    m.start(&mut env(&mut host, 0));
    let mut fired = Vec::new();
    let mut at = 0;
    loop {
        loop {
            let fire = m.fire_timer(&mut env(&mut host, at));
            if fire == Fire::Nothing {
                break;
            }
            fired.push(fire);
        }
        if m.commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
            .moved
        {
            continue;
        }
        match m.next_timer() {
            Some((next, _)) if next.as_ps() <= end => at = next.as_ps(),
            _ => return (fired, m),
        }
    }
}

/// The falls of [`Edges::five`] after 0 up to `end` ps: the counter of 1 ns edges is 5 from 5 ns to 6 ns of each
/// 10 ns wrap, so `five` falls at 6 ns, 16 ns, 26 ns, and so on.
fn falls_of_five(end: u64) -> Vec<u64> {
    (6_000..=end).step_by(10_000).collect()
}

fn log(m: &dyn Instance<StandInHost>, letter: char) -> Vec<u64> {
    let edges = (m as &dyn std::any::Any)
        .downcast_ref::<super::InstanceOf<Edges>>()
        .expect("edges");
    let log = edges.model().log.iter();
    log.filter(|(_, l)| *l == letter)
        .map(|(at, _)| *at)
        .collect()
}

/// The entries of the run that ran trigger `index`.
fn ran(fired: &[Fire], index: usize) -> usize {
    fired.iter().filter(|f| **f == Fire::Trigger(index)).count()
}

#[test]
fn a_filter_on_a_seek_timeline_schedules_only_the_changes_that_pass() {
    let end = 100_000;
    let (fired, m) = run(end);
    let falls = falls_of_five(end);
    assert_eq!(log(&*m, 'f'), falls);
    assert_eq!(
        ran(&fired, 0),
        falls.len(),
        "an entry per fall, none per rise"
    );
}

#[test]
fn a_filter_no_change_passes_schedules_nothing_however_often_the_timeline_changes() {
    let end = 5_000_000;
    let (fired, m) = run(end);
    assert_eq!(
        falls_of_five(end).len() * 2,
        1_000,
        "1 000 changes of the timeline"
    );
    assert_eq!((ran(&fired, 1), log(&*m, 'n').len()), (0, 0));
    let edges = (&*m as &dyn std::any::Any)
        .downcast_ref::<super::InstanceOf<Edges>>()
        .expect("edges");
    assert_eq!(edges.tracked.timers().timeline_entry(1), None, "no entry");
}

#[test]
fn a_filter_on_a_timeline_that_cannot_seek_runs_only_for_the_changes_that_pass() {
    let end = 100_000;
    let (fired, m) = run(end);
    assert_eq!(log(&*m, 'm'), falls_of_five(end));
    assert_eq!(
        ran(&fired, 2),
        10,
        "a rise's entry moves on at the open, it runs no action"
    );
}

#[test]
fn an_entry_the_open_moves_on_leaves_the_commit_at_its_instant() {
    let row = Row::try_from(1).expect("a row");
    let model = EdgesPart {
        part: PartState::new(),
    }
    .create();
    let mut m = super::instance_of::<Edges, StandInHost>(row, model);
    let mut host = StandInHost::default();
    m.start(&mut env(&mut host, 0));
    let commit = |m: &mut Box<dyn Instance<StandInHost>>| {
        m.commit_clocks(&mut |_, _| {}, &mut StandInHost::default())
            .moved
    };
    assert!(commit(&mut m));
    let next = |m: &mut Box<dyn Instance<StandInHost>>| m.next_timer().map(|(at, _)| at.as_ps());
    for wrap in 0..20 {
        let rise = wrap * 10_000 + 5_000;
        assert_eq!(next(&mut m), Some(rise), "mapped's rise");
        let fired = m.fire_timer(&mut env(&mut host, rise));
        assert_eq!(fired, Fire::Nothing, "it passes no filter");
        assert_eq!(next(&mut m), Some(rise + 1_000), "moved on at the open");
        assert!(
            !commit(&mut m),
            "the commit of the rise keeps it there ({wrap})"
        );
        assert_eq!(next(&mut m), Some(rise + 1_000));
        while m.fire_timer(&mut env(&mut host, rise + 1_000)) != Fire::Nothing {}
        while commit(&mut m) {}
    }
}
