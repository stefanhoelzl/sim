//! memory-access.md "Invalidation": a deferred writer's grant changes flip the readers of its grant cell (the CPU's
//! page view and the writers' per-master entries read every writer's grant cell), and the flips drop what read the
//! writer's grants.

use sim_profile::Counter;

use crate::models::Script;
use crate::support::*;

/// memory-access.md "Invalidation": the copier program (the core reads the words a deferred writer
/// copies, so its grants change while the CPU's pages depend on it): the grant changes flipped the readers of the
/// writer's grant cell and made learned pages slow.
#[test]
fn grant_changes_of_a_deferred_writer_drop_what_read_them() {
    let mut c = copier_testbed(COPIER_TEST, Script::default(), &copier_source());
    c.t.m.run_for(ns(617 * 50)).unwrap();
    let c = c.t.m.profiler().counts();
    assert!(
        c[Counter::CacheFlips] > 0 && c[Counter::CacheSlowed] > 0,
        "{c:?}"
    );
}
