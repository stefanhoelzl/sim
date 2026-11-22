//! The offers of a channel waiting for its destination's request (`DREQ` = 1, no request present), from
//! GPDMA-051-slot-offers and GPDMA-074-destination-request: before its first source read it offers none, after
//! it the reads that fit the FIFO's half.

use super::*;
use crate::gpdma::cfg::DREQ;
use crate::gpdma::{Gpdma, Model};
use sim_periph::model::Description as _;

/// A model whose channel `x` reads `sw` = 2^`sdw_log2` bytes per source read, waits for the destination's request
/// (`SWREQ` = 0, `DREQ` = 1, no request line high), was enabled with `bndt0` bytes, has `bndt` left and `queued`
/// items in its FIFO. A model outside a machine: `run` reads only these.
fn waiting(x: usize, sdw_log2: u32, (bndt0, bndt): (u32, u32), queued: u32) -> (Model, Channel) {
    let x = Channel::from_index(x).expect("a channel");
    let mut g = Gpdma::default().create();
    g.__set_word_gpdma_cxtr1(x, sdw_log2);
    g.__set_word_gpdma_cxtr2(x, DREQ);
    g.set_bndt(x, bndt);
    g.channels[x].bndt0 = bndt0;
    for item in 0..queued {
        g.channels[x].fifo.push(item);
    }
    (g, x)
}

/// The offers of channel `x` of `waiting`.
fn offers(x: usize, sdw_log2: u32, bndt: (u32, u32), queued: u32) -> Offers {
    let (g, x) = waiting(x, sdw_log2, bndt, queued);
    g.run(x).offers
}

/// GPDMA-074-destination-request: before the first source read (`BNDT` = `BNDT0`) the channel waits for the
/// request with its read too.
#[test]
fn a_destination_request_channel_offers_no_read_before_its_first() {
    assert_eq!(offers(0, 0, (10, 10), 0), Offers::Reads(0));
}

/// GPDMA-051-slot-offers, GPDMA-074-destination-request: after its first source read (`BNDT` < `BNDT0`) the
/// channel reads while bytes remain and the FIFO level stays at most `H - sw`: min(BNDT / sw, H / sw - queued).
#[test]
fn after_its_first_read_it_offers_the_reads_that_fit_half_the_fifo() {
    // Channel 0: H = 4 bytes, sw = 1, 9 bytes left, 1 queued: min(9, 4 - 1) = 3.
    assert_eq!(offers(0, 0, (10, 9), 1), Offers::Reads(3));
    // Channel 12: H = 16 bytes, sw = 4, 60 bytes left, 1 queued: min(15, 4 - 1) = 3.
    assert_eq!(offers(12, 2, (64, 60), 1), Offers::Reads(3));
    // Channel 12: 8 bytes left, none queued: min(2, 4) = 2.
    assert_eq!(offers(12, 2, (64, 8), 0), Offers::Reads(2));
}
