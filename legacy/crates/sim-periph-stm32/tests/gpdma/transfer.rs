//! GPDMA-050-bus-slots..GPDMA-064-instant-timing: data transfer (crates/sim-periph-stm32/spec/gpdma/tests.md "Data transfer").

use crate::fixture::*;

/// The bench configuration `m2m` as a `run` tuple for `n` words.
fn m2m_cfg(n: u32) -> (u32, u32, u32, u32, u32) {
    (0x000A_000A, 0x200, 4 * n, S, D)
}

#[test]
fn gpdma_050_slots() {
    let mut fx = Fx::new("GPDMA-050-bus-slots");
    fx.at(1);
    fx.m2m_cfg_at(0, 4, S, D);
    fx.m2m_cfg_at(1, 4, S + 0x2000, D + 0x2000);
    fx.at(10);
    fx.w_all(&[(ch(0, CR), 0x101), (ch(1, CR), 0x101)]);
    fx.at(30);
    let times: Vec<u64> = fx.acc().iter().map(|a| a.ps).collect();
    let want: Vec<u64> = (11..=26).map(c).collect();
    assert_eq!(
        times, want,
        "GPDMA-050-bus-slots: access instants: one per slot, 16 slots from @11"
    );
}

#[test]
fn gpdma_051_fifo_rule() {
    // Byte items, DREQ: requests at @20 and @40 + 20 j (j = 0..6).
    let mut fx = Fx::new("GPDMA-051-slot-offers");
    fx.bytes_dreq(2);
    fx.ackdrop(25);
    fx.at(20);
    fx.req(25, true);
    for j in 0..7 {
        fx.at(40 + 20 * j);
        fx.req(25, true);
    }
    fx.at(170);
    let reads = [21, 23, 24, 25, 26, 42, 62, 82];
    let writes = [22, 41, 61, 81, 101, 121, 141, 161];
    fx.acc_is(
        "FIFO rule on byte items",
        &bytes_dreq_acc(&reads, &writes, 0x4001_3828),
    );
    fx.ack_is(25, &writes);
    fx.irq_is(2, &[(161, true)]);

    // SWREQ bytes: the write is offered before the read.
    let mut fx = Fx::new("GPDMA-051-slot-offers");
    fx.run(0, (0x0008_0008, 0x200, 4, S, D), 10, 0x101);
    fx.at(20);
    let items: Vec<Beat> = (0..4)
        .map(|k| (S + k, 1, D + k, 1, u32::from(src_byte(S + k))))
        .collect();
    fx.acc_is("SWREQ bytes alternate R, W", &beats(11, &items));
}

#[test]
fn gpdma_052_m2m_timing() {
    let mut fx = Fx::new("GPDMA-052-software-request");
    fx.m2m(0, 4, 10);
    fx.at(17);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("SR.TCF at @17", sr, TCF, 0);
    fx.at(18);
    fx.is(ch(0, SR), 0x301);
    fx.is(ch(0, CR), 0x100);
    fx.acc_is("four words", &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);

    // REQSEL and DREQ are ignored with SWREQ = 1.
    let mut fx = Fx::new("GPDMA-052-software-request");
    fx.run(0, (0x000A_000A, 0x200 | 0x43C, 16, S, D), 10, 0x101);
    fx.at(18);
    fx.acc_is("SWREQ with REQSEL and DREQ", &m2m_acc(11, 4, S, D));
    fx.irq_is(0, &[(18, true)]);

    // The S3-dma block: 1024 words.
    let mut fx = Fx::new("GPDMA-052-software-request");
    fx.m2m(0, 1024, 10);
    fx.at(2058);
    fx.acc_is("1024 words", &m2m_acc(11, 1024, S, D));
    fx.irq_is(0, &[(2058, true)]);
}

#[test]
fn gpdma_053_increments() {
    // SINC 0, DINC 1: every read at S.
    let mut fx = Fx::new("GPDMA-053-address-increment");
    fx.run(0, (0x000A_0002, 0x200, 16, S, D), 10, 0x101);
    fx.at(20);
    let items: Vec<Beat> = (0..4)
        .map(|k| (S, 4, D + 4 * k, 4, src_val(S, 4)))
        .collect();
    fx.acc_is("SINC = 0", &beats(11, &items));

    // SINC 1, DINC 0: every write at D.
    let mut fx = Fx::new("GPDMA-053-address-increment");
    fx.run(0, (0x0002_000A, 0x200, 16, S, D), 10, 0x101);
    fx.at(20);
    let items: Vec<Beat> = (0..4)
        .map(|k| (S + 4 * k, 4, D, 4, src_val(S + 4 * k, 4)))
        .collect();
    fx.acc_is("DINC = 0", &beats(11, &items));

    // Half-words: addresses step by 2.
    let mut fx = Fx::new("GPDMA-053-address-increment");
    fx.run(0, (0x0009_0009, 0x200, 8, S, D), 10, 0x101);
    fx.at(20);
    let items: Vec<Beat> = (0..4)
        .map(|k| (S + 2 * k, 2, D + 2 * k, 2, src_val(S + 2 * k, 2)))
        .collect();
    fx.acc_is("half-words", &beats(11, &items));
}

#[test]
fn gpdma_054_data() {
    // Bytes, half-words, words with equal widths: BNDT = 12 moves exactly 12 bytes.
    for (width, tr1) in [(1_u32, 0x0008_0008_u32), (2, 0x0009_0009), (4, 0x000A_000A)] {
        let mut fx = Fx::new("GPDMA-054-equal-width-copy");
        fx.run(0, (tr1, 0x200, 12, S, D), 10, 0x101);
        fx.at(40);
        let items: Vec<Beat> = (0..12 / width)
            .map(|k| {
                let o = k * width;
                (S + o, width, D + o, width, src_val(S + o, width))
            })
            .collect();
        fx.acc_is(&format!("{width}-byte items"), &beats(11, &items));
    }
}

#[test]
fn gpdma_055_conversions() {
    // Byte -> word: zero extension (PAM 00), sign extension (PAM 01).
    for (pam, want) in [(0_u32, 0x0000_0080_u32), (0x800, 0xFFFF_FF80)] {
        let mut fx = Fx::new("GPDMA-055-width-conversion");
        fx.poke(S, 0x0000_0080);
        fx.run(0, (0x000A_0008 | pam, 0x200, 1, S, D), 10, 0x101);
        fx.at(20);
        fx.acc_is("byte to word", &[rds(11, S, 1), wr(12, D, want)]);
    }
    // Word -> byte: the low (PAM 00) or the high (PAM 01) byte; DAR steps by 1, SAR by 4.
    for (pam, want) in [(0_u32, [0x78_u32, 0xDD]), (0x800, [0x12, 0xAA])] {
        let mut fx = Fx::new("GPDMA-055-width-conversion");
        fx.poke(S, 0x1234_5678);
        fx.poke(S + 4, 0xAABB_CCDD);
        fx.run(0, (0x0008_000A | pam, 0x200, 8, S, D), 10, 0x101);
        fx.at(20);
        fx.acc_is(
            "word to byte",
            &[
                rd(11, S),
                wrs(12, D, 1, want[0]),
                rd(13, S + 4),
                wrs(14, D + 1, 1, want[1]),
            ],
        );
    }
    // Half-word -> byte with PAM 01: the high byte.
    let mut fx = Fx::new("GPDMA-055-width-conversion");
    fx.poke(S, 0xCAFE_BEEF);
    fx.run(0, (0x0008_0809, 0x200, 4, S, D), 10, 0x101);
    fx.at(20);
    fx.acc_is(
        "half-word to byte",
        &[
            rds(11, S, 2),
            wrs(12, D, 1, 0xBE),
            rds(13, S + 2, 2),
            wrs(14, D + 1, 1, 0xCA),
        ],
    );
}

#[test]
fn gpdma_056_running_values() {
    let mut fx = Fx::new("GPDMA-056-bndt-countdown");
    fx.m2m(0, 4, 10);
    fx.at(11);
    fx.is(ch(0, BR1), 12);
    fx.is(ch(0, SAR), S + 4);
    fx.is(ch(0, DAR), D);
    fx.at(12);
    fx.is(ch(0, BR1), 12);
    fx.is(ch(0, DAR), D + 4);
    fx.at(13);
    fx.is(ch(0, BR1), 8);
    fx.is(ch(0, SAR), S + 8);
}

#[test]
fn gpdma_057_completion() {
    let mut fx = Fx::new("GPDMA-057-block-completion");
    fx.m2m(0, 4, 10);
    fx.at(18);
    fx.is(ch(0, BR1), 0);
    fx.is(ch(0, SAR), S + 16);
    fx.is(ch(0, DAR), D + 16);
    fx.is(ch(0, TR1), 0x000A_000A);
    fx.is(ch(0, TR2), 0x200);
    fx.is(ch(0, LLR), 0);
    fx.is(ch(0, CR), 0x100);
    fx.is(ch(0, SR), 0x301);
}

#[test]
fn gpdma_058_htf() {
    for (n, htf_at) in [(4_u32, 14_u64), (3, 14), (1, 12)] {
        let mut fx = Fx::new("GPDMA-058-half-transfer");
        fx.at(1);
        fx.m2m_cfg(0, n);
        fx.at(10);
        fx.w(ch(0, CR), 0x201);
        fx.at(htf_at - 1);
        let sr = fx.r(ch(0, SR));
        fx.bits_are("SR.HTF before the half", sr, HTF | TCF, 0);
        fx.at(htf_at);
        let sr = fx.r(ch(0, SR));
        let tc = if n == 1 { TCF } else { 0 };
        fx.bits_are("SR.HTF at the half", sr, HTF | TCF, HTF | tc);
        fx.irq_is(0, &[(htf_at, true)]);
    }
}

#[test]
fn gpdma_059_tcem() {
    for tcem in 0..4_u32 {
        let mut fx = Fx::new("GPDMA-059-tcem-single-lli");
        fx.run(0, (0x000A_000A, 0x200 | tcem << 30, 16, S, D), 10, 0x301);
        fx.at(13);
        let sr = fx.r(ch(0, SR));
        fx.bits_are("flags before the half", sr, HTF | TCF, 0);
        fx.at(14);
        let sr = fx.r(ch(0, SR));
        fx.bits_are("HTF at @14", sr, HTF | TCF, HTF);
        fx.at(17);
        let sr = fx.r(ch(0, SR));
        fx.bits_are("TCF before @18", sr, TCF, 0);
        fx.at(18);
        let sr = fx.r(ch(0, SR));
        fx.bits_are("TCF at @18", sr, HTF | TCF, HTF | TCF);
    }
}

#[test]
fn gpdma_060_max_block() {
    // 0xFFFC bytes of words.
    let mut fx = Fx::new("GPDMA-060-max-block-size");
    fx.m2m(0, 0x3FFF, 10);
    fx.at(10 + 32766);
    let acc = fx.acc();
    assert_eq!(
        acc.len(),
        2 * 0x3FFF,
        "GPDMA-060-max-block-size: access count of 0xFFFC bytes"
    );
    let last = acc.last().copied();
    assert_eq!(
        last.map(|a| (a.ps, a.w, a.addr, a.size)),
        Some((c(10 + 32766), true, D + 4 * 0x3FFE, 4)),
        "GPDMA-060-max-block-size: last write of 0xFFFC bytes"
    );
    fx.irq_is(0, &[(10 + 32766, true)]);

    // 0xFFFF bytes of bytes.
    let mut fx = Fx::new("GPDMA-060-max-block-size");
    fx.run(0, (0x0008_0008, 0x200, 0xFFFF, S, D), 10, 0x101);
    fx.at(10 + 131_070);
    let acc = fx.acc();
    assert_eq!(
        acc.len(),
        2 * 0xFFFF,
        "GPDMA-060-max-block-size: access count of 0xFFFF bytes"
    );
    let last = acc.last().copied();
    assert_eq!(
        last.map(|a| (a.ps, a.w, a.addr, a.size)),
        Some((c(10 + 131_070), true, D + 0xFFFE, 1)),
        "GPDMA-060-max-block-size: last write of 0xFFFF bytes"
    );
    fx.irq_is(0, &[(10 + 131_070, true)]);
}

#[test]
fn gpdma_061_ch12() {
    let mut fx = Fx::new("GPDMA-061-large-fifo-channels");
    fx.m2m(12, 4, 10);
    fx.at(18);
    fx.acc_is("channel 12 as channel 0", &m2m_acc(11, 4, S, D));
    fx.irq_is(12, &[(18, true)]);

    // The 32-byte FIFO prefetches 8 bytes before the second request.
    let mut fx = Fx::new("GPDMA-061-large-fifo-channels");
    fx.bytes_dreq(12);
    fx.ackdrop(25);
    fx.at(20);
    fx.req(25, true);
    fx.at(39);
    let reads = [21, 23, 24, 25, 26, 27, 28, 29];
    fx.acc_is(
        "channel 12 prefetches 8 bytes",
        &bytes_dreq_acc(&reads, &[22], 0x4001_3828),
    );
}

#[test]
fn gpdma_062_reuse() {
    // After a completed block.
    let mut fx = Fx::new("GPDMA-062-restart-after-end");
    fx.m2m(0, 4, 10);
    fx.at(29);
    fx.w(ch(0, FCR), 0x7F00);
    fx.at(30);
    fx.w(ch(0, BR1), 8);
    fx.at(31);
    fx.w(ch(0, SAR), S);
    fx.at(32);
    fx.w(ch(0, DAR), D + 0x100);
    fx.at(33);
    fx.w(ch(0, CR), 0x101);
    fx.at(40);
    let mut want = m2m_acc(11, 4, S, D);
    want.extend(m2m_acc(34, 2, S, D + 0x100));
    fx.acc_is("a second block after completion", &want);
    fx.irq_is(0, &[(18, true), (29, false), (37, true)]);

    // After a data transfer error, without RESET.
    let mut fx = Fx::new("GPDMA-062-restart-after-end");
    fx.unmap(S + 8, S + 12);
    fx.run(0, m2m_cfg(4), 10, 0x401);
    fx.at(15);
    let sr = fx.r(ch(0, SR));
    fx.bits_are("DTEF at @15", sr, DTEF, DTEF);
    fx.at(29);
    fx.w(ch(0, FCR), 0x7F00);
    fx.at(30);
    fx.w(ch(0, BR1), 8);
    fx.at(31);
    fx.w(ch(0, SAR), S + 16);
    fx.at(32);
    fx.w(ch(0, DAR), D);
    fx.at(33);
    fx.w(ch(0, CR), 0x101);
    fx.at(40);
    let mut want = m2m_acc(11, 2, S, D);
    want.extend(m2m_acc(34, 2, S + 16, D));
    fx.acc_is("a second block after a data transfer error", &want);
    fx.irq_is(0, &[(15, true), (29, false), (37, true)]);
}

#[test]
fn gpdma_064_equivalence() {
    let n: u64 = 64;
    let mut fx = Fx::new("GPDMA-064-instant-timing");
    fx.m2m(0, n32(n), 10);
    for t in 10..=140_u64 {
        fx.at(t);
        let u = t - 10;
        let reads_done = u.div_ceil(2).min(n);
        let writes_done = (u / 2).min(n);
        let ks = [(u / 2).saturating_sub(1) % n, (u / 2) % n];
        let words = ks.map(|k| fx.cpu_read(D + 4 * n32(k)));
        let sr = fx.r(ch(0, SR));
        let br1 = fx.r(ch(0, BR1));
        let sar = fx.r(ch(0, SAR));
        let dar = fx.r(ch(0, DAR));
        for (k, word) in ks.into_iter().zip(words) {
            let want_word = if k < writes_done {
                src_val(S + 4 * n32(k), 4)
            } else {
                0
            };
            fx.value_is(&format!("destination word {k}"), word, want_word);
        }
        fx.value_is("BR1", br1, 4 * n32(n - reads_done));
        fx.value_is("SAR", sar, S + 4 * n32(reads_done));
        fx.value_is("DAR", dar, D + 4 * n32(writes_done));
        let want_sr = if writes_done == n {
            TCF | HTF | IDLEF
        } else {
            let htf = if writes_done >= n / 2 { HTF } else { 0 };
            let fifol = n32(reads_done - writes_done);
            fifol << 16 | htf
        };
        fx.value_is("SR", sr, want_sr);
    }
    let model: Vec<A> = fx.acc().into_iter().filter(|a| a.w || a.addr < D).collect();
    assert_eq!(
        model,
        m2m_acc(11, n32(n), S, D),
        "GPDMA-064-instant-timing: the GPDMA's accesses with CPU reads in between"
    );
}
