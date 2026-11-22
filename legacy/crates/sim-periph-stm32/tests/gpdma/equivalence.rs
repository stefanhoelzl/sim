//! Equivalence tests of GPDMA1 (testing.md "Equivalence tests"; GPDMA-064-instant-timing): the scripts of
//! `gpdma_072_sampling` and `gpdma_075_ack`, and a software-request block read in its middle, run on the default
//! build, whose catch-ups may make their deferred slots in bulk, and on the reference configuration
//! (`.per_beat()`), and show the same in both: every register read, every access of the GPDMA (instant, address,
//! size, value), the acknowledges, the interrupt lines and the warnings. Not requirement tests of the spec pipeline:
//! they check the batched build against the reference one.

use crate::fixture::*;

/// The request lines the scripts drive.
const LINES: [usize; 2] = [24, 60];

/// What a script showed.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    reads: Vec<u32>,
    accesses: Vec<A>,
    acks: Vec<Vec<u64>>,
    irq: Vec<Vec<(u64, bool)>>,
    warnings: usize,
}

/// Runs `script` on the default build and on the reference configuration and asserts both show the same; the
/// script returns its register reads.
#[track_caller]
fn same(id: &'static str, script: fn(&mut Fx) -> Vec<u32>) {
    let batched = seen(Fx::new(id), script);
    let per_beat = seen(Fx::per_beat(id), script);
    assert!(
        !batched.accesses.is_empty(),
        "{id}: the script makes accesses"
    );
    assert_eq!(batched, per_beat, "{id}: batched build against .per_beat()");
}

/// What `script` shows on `fx`.
fn seen(mut fx: Fx, script: fn(&mut Fx) -> Vec<u32>) -> Seen {
    let reads = script(&mut fx);
    Seen {
        reads,
        accesses: fx.acc(),
        acks: LINES.iter().map(|&n| fx.ack(n)).collect(),
        irq: (0..2).map(|x| fx.irq(x)).collect(),
        warnings: fx.nwarn(),
    }
}

/// `gpdma_072_sampling`, its first case: a line that rises at @20.
fn rise_at_20(fx: &mut Fx) -> Vec<u32> {
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    vec![fx.r(ch(1, SR)), fx.r(ch(1, BR1))]
}

/// `gpdma_072_sampling`, its second case: a line high before the enable.
fn high_before_enable(fx: &mut Fx) -> Vec<u32> {
    fx.at(1);
    fx.tdma_cfg(1, 3);
    fx.at(5);
    fx.req(60, true);
    fx.at(10);
    fx.w(ch(1, CR), 0x101);
    fx.at(11);
    vec![fx.r(ch(1, BR1))]
}

/// `gpdma_075_ack`, its first case: a software-request block.
fn software_block(fx: &mut Fx) -> Vec<u32> {
    fx.m2m(0, 4, 10);
    fx.at(20);
    vec![fx.r(ch(0, SR))]
}

/// `gpdma_075_ack`, its second case: a source request dropped at each read of the data register.
fn source_request(fx: &mut Fx) -> Vec<u32> {
    const RDR: u32 = 0x4001_3824;
    fx.poke(RDR, 0x5A);
    fx.run(0, (0x0008_0000, 0x18, 3, RDR, D), 10, 0x101);
    fx.droponread(24, RDR);
    for t in [20, 40, 60] {
        fx.at(t);
        fx.req(24, true);
    }
    fx.at(70);
    vec![fx.r(ch(0, SR))]
}

/// `gpdma_075_ack`, its third case: a refused write.
fn refused_write(fx: &mut Fx) -> Vec<u32> {
    fx.unmap(BSRR, BSRR + 4);
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    vec![fx.r(ch(1, SR))]
}

/// A software-request block of 64 words whose registers are read in its middle and after its end, so that the
/// catch-ups of the reads have several slots to make.
fn block_read_in_its_middle(fx: &mut Fx) -> Vec<u32> {
    fx.m2m(0, 64, 10);
    let mut reads = Vec::new();
    for t in [17, 40, 41, 90, 200] {
        fx.at(t);
        reads.extend([BR1, SAR, DAR, SR].map(|off| fx.r(ch(0, off))));
        reads.push(fx.r(MISR));
    }
    reads
}

#[test]
fn gpdma_072_sampling_is_the_same_per_beat() {
    same("GPDMA-072-request-presence", rise_at_20);
    same("GPDMA-072-request-presence", high_before_enable);
}

#[test]
fn gpdma_075_ack_is_the_same_per_beat() {
    same("GPDMA-075-ack-pulse", software_block);
    same("GPDMA-075-ack-pulse", source_request);
    same("GPDMA-075-ack-pulse", refused_write);
}

#[test]
fn a_block_read_in_its_middle_is_the_same_per_beat() {
    same("GPDMA-064-instant-timing", block_read_in_its_middle);
}
