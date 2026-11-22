//! GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues: arbitration (crates/sim-periph-stm32/spec/gpdma/tests.md "Arbitration"). Channel x copies from `src(x)` to `dst(x)`, so
//! an access names the channel that made it; the values are not compared (the memory behind `src(x)` is not
//! preloaded for x > 0).

use crate::fixture::*;

fn src(x: u32) -> u32 {
    S + 0x2000 * x
}

fn dst(x: u32) -> u32 {
    D + 0x2000 * x
}

/// The channel that owns `addr` (sources at even 4 KB regions, destinations at odd ones).
fn owner(addr: u32) -> usize {
    (((addr - S) >> 12) / 2) as usize
}

/// (instant in cycles, write?, address) of every access.
fn shape(acc: &[A]) -> Vec<(u64, bool, u32)> {
    acc.iter().map(|a| (a.ps / C_PS, a.w, a.addr)).collect()
}

/// The channels granted at `@from..=@to`, one per slot.
fn grants(fx: &mut Fx, from: u64, to: u64) -> Vec<usize> {
    let acc = fx.acc_in(from, to);
    let times: Vec<u64> = acc.iter().map(|a| a.ps / C_PS).collect();
    let want: Vec<u64> = (from..=to).collect();
    assert_eq!(times, want, "{}: one grant in every slot", fx.id());
    acc.iter().map(|a| owner(a.addr)).collect()
}

fn count(grants: &[usize], x: usize) -> usize {
    grants.iter().filter(|&&g| g == x).count()
}

/// Channels `x` copying `n` words each from `@1` with `crs` = (x, CR preset, enable CR), all enabled in one instant
/// at `@10`.
fn start(fx: &mut Fx, n: u32, chans: &[(u32, u32, u32)]) {
    fx.at(1);
    for &(x, preset, _) in chans {
        fx.m2m_cfg_at(x, n, src(x), dst(x));
        if preset != 0 {
            fx.w(ch(x, CR), preset);
        }
    }
    fx.at(10);
    let writes: Vec<(u32, u32)> = chans.iter().map(|&(x, _, cr)| (ch(x, CR), cr)).collect();
    fx.w_all(&writes);
}

#[test]
fn gpdma_080_one_grant() {
    let want = vec![
        (11, false, src(0)),
        (12, false, src(1)),
        (13, true, dst(0)),
        (14, true, dst(1)),
        (15, false, src(0) + 4),
        (16, false, src(1) + 4),
        (17, true, dst(0) + 4),
        (18, true, dst(1) + 4),
    ];
    let mut fx = Fx::new("GPDMA-080-arbitration-grant");
    start(&mut fx, 2, &[(0, 0, 0x101), (1, 0, 0x101)]);
    fx.at(30);
    let got = fx.acc();
    assert_eq!(
        shape(&got),
        want,
        "GPDMA-080-arbitration-grant: one access per slot, alternating"
    );
    fx.irq_is(0, &[(17, true)]);
    fx.irq_is(1, &[(18, true)]);

    // A waiting DREQ channel changes nothing.
    let mut fx = Fx::new("GPDMA-080-arbitration-grant");
    fx.at(1);
    fx.m2m_cfg_at(0, 2, src(0), dst(0));
    fx.m2m_cfg_at(1, 2, src(1), dst(1));
    fx.tdma_cfg(2, 1);
    fx.at(10);
    fx.w_all(&[(ch(0, CR), 0x101), (ch(1, CR), 0x101), (ch(2, CR), 0x101)]);
    fx.at(30);
    let got = fx.acc();
    assert_eq!(
        shape(&got),
        want,
        "GPDMA-080-arbitration-grant: with a waiting channel 2"
    );
}

#[test]
fn gpdma_081_prio3() {
    let mut fx = Fx::new("GPDMA-081-high-priority-wins");
    start(&mut fx, 2, &[(0, 0, 0x101), (1, 0x00C0_0000, 0x00C0_0101)]);
    fx.at(30);
    let got = fx.acc();
    let want = vec![
        (11, false, src(1)),
        (12, true, dst(1)),
        (13, false, src(1) + 4),
        (14, true, dst(1) + 4),
        (15, false, src(0)),
        (16, true, dst(0)),
        (17, false, src(0) + 4),
        (18, true, dst(0) + 4),
    ];
    assert_eq!(
        shape(&got),
        want,
        "GPDMA-081-high-priority-wins: PRIO 11 first"
    );
    fx.irq_is(1, &[(14, true)]);
    fx.irq_is(0, &[(18, true)]);
}

#[test]
fn gpdma_082_round_robin() {
    let mut fx = Fx::new("GPDMA-082-round-robin");
    let all = 0x00C0_0000;
    start(
        &mut fx,
        1,
        &[
            (0, all, all | 0x101),
            (1, all, all | 0x101),
            (2, all, all | 0x101),
        ],
    );
    fx.at(30);
    let got = fx.acc();
    let want = vec![
        (11, false, src(0)),
        (12, false, src(1)),
        (13, false, src(2)),
        (14, true, dst(0)),
        (15, true, dst(1)),
        (16, true, dst(2)),
    ];
    assert_eq!(
        shape(&got),
        want,
        "GPDMA-082-round-robin: round robin within PRIO 11"
    );
}

#[test]
fn gpdma_083_weighted() {
    // PRIO 00 against PRIO 01: 1 of every 4 slots, then 3.
    let mut fx = Fx::new("GPDMA-083-low-priority-queues");
    start(
        &mut fx,
        400,
        &[(0, 0, 0x101), (1, 0x0040_0000, 0x0040_0101)],
    );
    fx.at(410);
    let g = grants(&mut fx, 11, 410);
    assert_eq!(
        g[..8],
        [0, 1, 1, 1, 0, 1, 1, 1],
        "GPDMA-083-low-priority-queues: first grants"
    );
    assert_eq!(
        (count(&g, 0), count(&g, 1)),
        (100, 300),
        "GPDMA-083-low-priority-queues: 00 against 01 over 400 slots"
    );

    // PRIO 00 against PRIO 10: 1 of every 6.
    let mut fx = Fx::new("GPDMA-083-low-priority-queues");
    start(
        &mut fx,
        400,
        &[(0, 0, 0x101), (1, 0x0080_0000, 0x0080_0101)],
    );
    fx.at(610);
    let g = grants(&mut fx, 11, 610);
    assert_eq!(
        (count(&g, 0), count(&g, 1)),
        (100, 500),
        "GPDMA-083-low-priority-queues: 00 against 10 over 600 slots"
    );

    // Three channels: 2, 5 and 11 of every 18.
    let mut fx = Fx::new("GPDMA-083-low-priority-queues");
    start(
        &mut fx,
        400,
        &[
            (0, 0, 0x101),
            (1, 0x0040_0000, 0x0040_0101),
            (2, 0x0080_0000, 0x0080_0101),
        ],
    );
    fx.at(190);
    let g = grants(&mut fx, 11, 190);
    assert_eq!(
        (count(&g, 0), count(&g, 1), count(&g, 2)),
        (20, 50, 110),
        "GPDMA-083-low-priority-queues: 00, 01, 10 over 180 slots"
    );
}
