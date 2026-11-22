//! GPDMA-070-request-line-select..GPDMA-076-inactive-no-requests: hardware requests and the acknowledge (crates/sim-periph-stm32/spec/gpdma/tests.md "Hardware requests and
//! acknowledge"; ESC-1: level sampling with `ack`).

use crate::fixture::*;

/// The data register of the USART-like source of `gpdma_073`.
const RDR: u32 = 0x4001_3824;

#[test]
fn gpdma_070_reqsel() {
    // REQSEL 126 and 127 never present a request, whatever the lines do.
    let mut fx = Fx::new("GPDMA-070-request-line-select");
    fx.at(1);
    fx.cfg(0, (0x000A_000A, 126, 16, S, D));
    fx.cfg(1, (0x000A_000A, 127, 16, S + 0x2000, D + 0x2000));
    fx.at(5);
    for n in 0..126 {
        fx.req(n, true);
    }
    fx.at(10);
    fx.w_all(&[(ch(0, CR), 0x101), (ch(1, CR), 0x101)]);
    fx.at(200);
    fx.no_acc("REQSEL 126 and 127 with every line high");

    // Positive: REQSEL 60 with its line high from @5 reads at @11.
    let mut fx = Fx::new("GPDMA-070-request-line-select");
    fx.at(1);
    fx.cfg(0, (0x000A_000A, 60, 16, S, D));
    fx.at(5);
    fx.req(60, true);
    fx.at(10);
    fx.w(ch(0, CR), 0x101);
    fx.at(11);
    assert_eq!(
        fx.acc().first().copied(),
        Some(rd(11, S)),
        "GPDMA-070-request-line-select: REQSEL 60 reads at @11"
    );
}

#[test]
fn gpdma_072_sampling() {
    // A line that rises at @20 is seen from @21.
    let mut fx = Fx::new("GPDMA-072-request-presence");
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    fx.acc_is(
        "request @20: read @21, write @22, then the prefetch read only",
        &[rd(21, S), wr(22, BSRR, 0xA000_0000), rd(23, S + 4)],
    );

    // A line already high before the enable is a present request.
    let mut fx = Fx::new("GPDMA-072-request-presence");
    fx.at(1);
    fx.tdma_cfg(1, 3);
    fx.at(5);
    fx.req(60, true);
    fx.at(10);
    fx.w(ch(1, CR), 0x101);
    fx.at(11);
    assert_eq!(
        fx.acc().first().copied(),
        Some(rd(11, S)),
        "GPDMA-072-request-presence: the line high at the enable"
    );
}

#[test]
fn gpdma_073_dreq0() {
    // The requester drops its line at each read of the data register.
    let mut fx = Fx::new("GPDMA-073-source-request");
    fx.poke(RDR, 0x5A);
    fx.run(0, (0x0008_0000, 0x18, 3, RDR, D), 10, 0x101);
    fx.droponread(24, RDR);
    for t in [20, 40, 60] {
        fx.at(t);
        fx.req(24, true);
    }
    fx.at(70);
    fx.acc_is(
        "one request, one item",
        &[
            rds(21, RDR, 1),
            wrs(22, D, 1, 0x5A),
            rds(41, RDR, 1),
            wrs(42, D + 1, 1, 0x5A),
            rds(61, RDR, 1),
            wrs(62, D + 2, 1, 0x5A),
        ],
    );
    fx.ack_is(24, &[22, 42, 62]);
    fx.irq_is(0, &[(62, true)]);

    // A held line (a FIFO with data): one item per request-gated read, the next read the slot after the write.
    let mut fx = Fx::new("GPDMA-073-source-request");
    fx.poke(RDR, 0x5A);
    fx.run(0, (0x0008_0000, 0x18, 3, RDR, D), 10, 0x101);
    fx.at(20);
    fx.req(24, true);
    fx.at(30);
    fx.acc_is(
        "held line",
        &[
            rds(21, RDR, 1),
            wrs(22, D, 1, 0x5A),
            rds(23, RDR, 1),
            wrs(24, D + 1, 1, 0x5A),
            rds(25, RDR, 1),
            wrs(26, D + 2, 1, 0x5A),
        ],
    );
}

#[test]
fn gpdma_074_dreq1_prefetch() {
    let mut fx = Fx::new("GPDMA-074-destination-request");
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    for t in [20, 40, 60] {
        fx.at(t);
        fx.req(60, true);
    }
    fx.at(70);
    fx.acc_is(
        "first read gated, one item prefetched, one write per request",
        &[
            rd(21, S),
            wr(22, BSRR, 0xA000_0000),
            rd(23, S + 4),
            wr(41, BSRR, 0xA000_0001),
            rd(42, S + 8),
            wr(61, BSRR, 0xA000_0002),
        ],
    );
    fx.ack_is(60, &[22, 41, 61]);
    fx.irq_is(1, &[(61, true)]);
}

#[test]
fn gpdma_075_ack() {
    // A software request never acknowledges.
    let mut fx = Fx::new("GPDMA-075-ack-pulse");
    fx.m2m(0, 4, 10);
    fx.at(20);
    fx.acc_is("SWREQ block", &m2m_acc(11, 4, S, D));
    fx.no_ack();

    // DREQ 0: the pulse comes with the write, not the read (gpdma_073).
    let mut fx = Fx::new("GPDMA-075-ack-pulse");
    fx.poke(RDR, 0x5A);
    fx.run(0, (0x0008_0000, 0x18, 3, RDR, D), 10, 0x101);
    fx.droponread(24, RDR);
    for t in [20, 40, 60] {
        fx.at(t);
        fx.req(24, true);
    }
    fx.at(70);
    fx.ack_is(24, &[22, 42, 62]);

    // A failed write gives no pulse (gpdma_096, DREQ variant).
    let mut fx = Fx::new("GPDMA-075-ack-pulse");
    fx.unmap(BSRR, BSRR + 4);
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(30);
    fx.acc_is("read made, write refused", &[rd(21, S)]);
    let sr = fx.r(ch(1, SR));
    fx.bits_are("DTEF of the refused write", sr, DTEF, DTEF);
    fx.no_ack();
}

#[test]
fn gpdma_076_disabled_keeps_request() {
    // The line was high long before the channel is enabled.
    let mut fx = Fx::new("GPDMA-076-inactive-no-requests");
    fx.at(1);
    fx.tdma_cfg(1, 1);
    fx.at(5);
    fx.req(60, true);
    fx.at(30);
    fx.no_acc("disabled channel");
    fx.w(ch(1, CR), 0x101);
    fx.at(40);
    fx.acc_is(
        "served after the enable",
        &[rd(31, S), wr(32, BSRR, 0xA000_0000)],
    );
    fx.ack_is(60, &[32]);

    // A suspended channel keeps the request too.
    let mut fx = Fx::new("GPDMA-076-inactive-no-requests");
    fx.tdma(1, 3, 10);
    fx.ackdrop(60);
    fx.at(20);
    fx.req(60, true);
    fx.at(25);
    fx.w(ch(1, CR), 0x105);
    fx.at(30);
    fx.req(60, true);
    fx.at(50);
    fx.w(ch(1, CR), 0x101);
    fx.at(60);
    fx.acc_is(
        "suspended @26, resumed @50",
        &[
            rd(21, S),
            wr(22, BSRR, 0xA000_0000),
            rd(23, S + 4),
            wr(51, BSRR, 0xA000_0001),
            rd(52, S + 8),
        ],
    );
    fx.ack_is(60, &[22, 51]);
}
