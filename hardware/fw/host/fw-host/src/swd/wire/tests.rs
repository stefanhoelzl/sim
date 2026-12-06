//! The SWD packet program on the interpreter against the fake target: the batch format, the bit order on the wire,
//! the turnarounds, the pins and idle packets, the drain after an acknowledgment other than OK, the resume, the SWJ
//! sequence, the setup from whatever the last bridge session left, the restart of attach, and the PIO cycles of each
//! packet kind.

use super::*;
use crate::program::FJOIN_RX;
use crate::swd::packet::{Answer, Idle, Nrst, levels};
use crate::swd::pio::FAIL;
use crate::swd::pio::FJOIN_TX;
use crate::swd::program::{
    CTRL_STOP, Divider, ENTRY, EXECCTRL, MOV_PINS_NULL, PINCTRL, PINS_CYCLES, READ_CYCLES,
    REFILL_CYCLES, Reg, SET_PINDIRS_OUT, SHIFTCTRL, SequenceLen, WRITE_CYCLES, ctrl, ctrl_restart,
    ctrl_run, restart, resume, sequence, setup,
};
use crate::swd::target::{Ack, Transfer, ran, with_parity};
use probe_rs::architecture::arm::dp::{self, DpRegister, SelectV1};
use probe_rs::architecture::arm::{DapError, RegisterAddress};

const DPIDR: RegisterAddress = RegisterAddress::DpRegister(dp::DPIDR::ADDRESS);
const SELECT: RegisterAddress = RegisterAddress::DpRegister(SelectV1::ADDRESS);
/// GPIO 17 to 22.
const OUT_PINS: u32 = 0x3F << SWDIO.get();
/// DPIDR of the STM32U575, with odd parity.
const ID: u32 = 0x0BE1_2477;

/// The setup of the driver on `pio`, then the state machine enabled.
fn set_up(pio: Pio) -> Wire {
    let mut wire = Wire::new(pio);
    for write in setup(Divider::new(1000).expect("1000 kHz is a divider"), 0) {
        wire.apply(&write);
    }
    wire.apply(&ctrl(ctrl_run(0)));
    wire.run(4);
    wire
}

/// The state machine set up from reset, with a fresh target.
fn ready() -> Wire {
    let mut wire = set_up(Pio::new());
    wire.target = Target::new();
    wire.samples.clear();
    wire
}

/// The driver's resume frame.
fn resumed(wire: &mut Wire) {
    wire.apply(&ctrl(CTRL_STOP));
    wire.force(&resume(), Pacing::HalfBit);
    wire.apply(&ctrl(ctrl_run(0)));
    wire.run(4);
}

/// The TX words of `packets`.
fn words(packets: &[Packet]) -> usize {
    packets.iter().map(|packet| packet.len()).sum()
}

/// `bits` as the host's SWDIO at edges, from bit 0 on.
fn driven(bits: u64, n: u32) -> Vec<Option<bool>> {
    (0..n).map(|i| Some(bits >> i & 1 == 1)).collect()
}

#[test]
fn a_write_sends_request_data_and_parity_and_idles_low() {
    let mut wire = ready();
    wire.send(&[Packet::write(SELECT, 0x8000_0003)]);
    assert_eq!(
        wire.target.log,
        [Transfer {
            request: 0xB1,
            ack: Ack::Ok,
            data: Some(with_parity(0x8000_0003)),
        }]
    );
    assert_eq!(wire.rx, ran(0x8000_0003), "the echo and its parity");
    let edges = &wire.target.edges;
    assert_eq!(
        edges[..8],
        driven(0xB1, 8),
        "the request from its start bit"
    );
    assert_eq!(
        edges[8..13],
        [None; 5],
        "turnaround, acknowledgment, turnaround"
    );
    assert_eq!(edges[13..46], driven(with_parity(0x8000_0003), 33));
    assert_eq!(
        edges[46..],
        [Some(false)],
        "an idle cycle with SWDIO driven low"
    );
    assert_eq!(wire.violations, [] as [String; 0]);
    assert_eq!(wire.swdio(), Some(false));
}

#[test]
fn a_read_samples_data_and_parity_and_turns_the_line_around() {
    let mut wire = ready();
    wire.target.reads.push_back(ID);
    let read = Packet::read(DPIDR);
    assert_eq!(read.cycles(), READ_CYCLES);
    assert_eq!(wire.send(&[read]), lone(read));
    assert_eq!(wire.rx, ran(ID));
    assert_eq!(
        Packet::read(DPIDR).answer(wire.rx[0], wire.rx[1]),
        Some(Answer::Done(ID))
    );
    assert_eq!(wire.target.log[0].request, 0xA5);
    let edges = &wire.target.edges;
    assert_eq!(edges[..8], driven(0xA5, 8));
    assert_eq!(
        edges[8..],
        [None; 38],
        "the turnaround, ack, data, parity, and the turnaround"
    );
    assert_eq!(wire.violations, [] as [String; 0]);
}

#[test]
fn after_a_read_swdio_stays_released_until_the_next_packet_drives_it() {
    let mut wire = ready();
    wire.send(&[Packet::read(DPIDR)]);
    assert_eq!(wire.swdio(), None);
    wire.send(&[Packet::write(SELECT, 0)]);
    assert_eq!(wire.target.log.len(), 2);
    assert_eq!(wire.violations, [] as [String; 0]);
}

#[test]
fn a_read_with_a_wrong_parity_answers_the_parity_error() {
    let mut wire = ready();
    wire.target.bad_parity = true;
    wire.target.reads.push_back(ID);
    wire.send(&[Packet::read(DPIDR)]);
    assert_eq!(wire.rx, [ran(ID)[0], 0], "the parity bit 0");
    assert_eq!(
        Packet::read(DPIDR).answer(wire.rx[0], wire.rx[1]),
        Some(Answer::Parity)
    );
}

#[test]
fn back_to_back_packets_run_in_order() {
    let mut wire = ready();
    wire.target.reads.extend([1, 2]);
    let packets = [
        Packet::read(DPIDR),
        Packet::write(SELECT, 3),
        Packet::read(DPIDR),
    ];
    wire.send(&packets);
    assert_eq!(wire.rx, [ran(1), ran(3), ran(2)].concat());
    let data = wire.target.log.iter().map(|t| t.data).collect::<Vec<_>>();
    assert_eq!(
        data,
        [
            Some(with_parity(1)),
            Some(with_parity(3)),
            Some(with_parity(2))
        ]
    );
    assert_eq!(wire.violations, [] as [String; 0]);
}

#[test]
fn every_tx_word_answers_one_rx_word_after_a_failed_acknowledgment() {
    for (ack, bits) in [
        (Ack::Fault, 0b100),
        (Ack::Wait, 0b010),
        (Ack::Silent, 0b111),
    ] {
        for failed in 0..3 {
            let mut wire = ready();
            wire.target.acks = (0..failed).map(|_| Ack::Ok).chain([ack]).collect();
            let packets = [
                Packet::Pins(Nrst::Released),
                Packet::read(DPIDR),
                Packet::write(SELECT, 5),
                Packet::read(DPIDR),
            ];
            wire.send(&packets);
            assert_eq!(
                wire.rx.len(),
                words(&packets),
                "{ack:?} at transfer {failed}"
            );
            let at = 1 + 2 * failed;
            assert_eq!(
                wire.rx[at..at + 2],
                [bits << 29, u32::MAX],
                "{ack:?} at transfer {failed}"
            );
            assert!(
                wire.rx[at + 2..].iter().all(|&word| word == u32::MAX),
                "the rest not run"
            );
            assert_eq!(wire.pio.pc, FAIL, "the drain waits for the next word");
            assert_eq!(
                wire.violations,
                [] as [String; 0],
                "{ack:?} at transfer {failed}"
            );
        }
    }
}

#[test]
fn the_resume_after_a_drain_clocks_one_turnaround_and_the_next_batch_runs_as_sent() {
    for ack in [Ack::Fault, Ack::Wait] {
        let mut wire = ready();
        wire.target.acks.push_back(ack);
        wire.send(&[Packet::write(SELECT, 1), Packet::write(SELECT, 2)]);
        assert!(!wire.swclk());
        let edges = wire.target.edges.len();
        resumed(&mut wire);
        assert_eq!(
            wire.target.edges[edges..],
            [None],
            "one SWCLK cycle with SWDIO released"
        );
        assert_eq!(wire.pio.isr, 0, "the drain's ones are gone");
        wire.rx.clear();
        wire.send(&[Packet::write(SELECT, 1), Packet::write(SELECT, 2)]);
        assert_eq!(wire.rx, [ran(1), ran(2)].concat());
        let data = wire.target.log[1..]
            .iter()
            .map(|t| t.data)
            .collect::<Vec<_>>();
        assert_eq!(data, [Some(with_parity(1)), Some(with_parity(2))]);
        assert_eq!(wire.violations, [] as [String; 0], "{ack:?}");
    }
}

#[test]
fn a_pins_packet_sets_nrst_and_answers_the_levels_without_a_clock() {
    let mut wire = ready();
    wire.send(&[Packet::Pins(Nrst::Asserted)]);
    assert_eq!(wire.pio.dirs >> NRST.get() & 1, 1, "NRST pulled low");
    assert_eq!(wire.pio.levels >> NRST.get() & 1, 0);
    assert_eq!(
        levels(wire.rx[0]),
        (false, false),
        "SWDIO driven low, NRST low"
    );
    wire.send(&[Packet::write(SELECT, 1)]);
    assert_eq!(
        wire.pio.dirs >> NRST.get() & 1,
        1,
        "a transfer leaves NRST asserted"
    );
    wire.send(&[Packet::Pins(Nrst::Released)]);
    assert_eq!(wire.pio.dirs >> NRST.get() & 1, 0);
    assert_eq!(levels(wire.rx[3]), (false, true), "the pull-up raises NRST");
    assert_eq!(wire.target.edges.len(), 47, "only the write clocked");
    assert_eq!(wire.violations, [] as [String; 0]);
}

#[test]
fn a_sequence_clocks_every_bit_low_then_high_and_holds_swclk_high_to_the_end() {
    let mut wire = ready();
    let line_reset = (1 << 51) - 1;
    wire.apply(&ctrl(CTRL_STOP));
    wire.force(
        &sequence(
            SequenceLen::try_from(64).expect("64 is a sequence length"),
            line_reset,
        ),
        Pacing::HalfBit,
    );
    let samples = wire
        .samples
        .iter()
        .map(|sample| sample.swclk)
        .collect::<Vec<_>>();
    assert_eq!(
        samples.len(),
        3 * 130,
        "each forced instruction and the two cycles after it"
    );
    assert_eq!(
        samples[..3],
        [false; 3],
        "SWCLK low while SWDIO goes driven"
    );
    assert_eq!(
        bits(&wire.samples),
        driven(line_reset, 64),
        "SWDIO driven first, then each bit"
    );
    assert_eq!(
        samples[3 + 6 * 64..],
        [true; 3],
        "the jump to the entry keeps SWCLK high"
    );
    wire.apply(&ctrl(ctrl_run(0)));
    wire.run(1);
    assert!(!wire.swclk(), "the entry's side-set drives SWCLK low");
    assert_eq!(wire.target.edges, driven(line_reset, 64));
    wire.send(&[Packet::write(SELECT, 1)]);
    assert_eq!(wire.target.log.last().map(|t| t.request), Some(0xB1));
    assert_eq!(wire.violations, [] as [String; 0]);
}

/// SWDIO in the samples of a sequence, one level per bit, where each bit is three samples with SWCLK low, then three
/// with it high, and every sample of the bit holds the same SWDIO; SWDIO driven from the first forced instruction on.
fn bits(samples: &[Sample]) -> Vec<Option<bool>> {
    assert!(
        samples[..3].iter().all(|sample| sample.swdio.is_some()),
        "SWDIO driven first"
    );
    samples[3..samples.len() - 3]
        .chunks(6)
        .map(|bit| {
            let swclk = bit.iter().map(|sample| sample.swclk).collect::<Vec<_>>();
            assert_eq!(swclk, [false, false, false, true, true, true]);
            assert!(
                bit.iter().all(|sample| sample.swdio == bit[0].swdio),
                "{bit:?}"
            );
            bit[0].swdio
        })
        .collect()
}

/// A state machine as a last bridge session may leave it: all latches high, `SIDE_EN` 0 with `SIDE_PINDIR` 1 and
/// `OUT_STICKY` 1, another program counter, an OSR whose count is 0, and words in both FIFOs.
fn stale() -> Pio {
    let mut pio = Pio::new();
    pio.levels = u32::MAX;
    pio.dirs = u32::MAX;
    pio.execctrl = 1 << 29 | 1 << 17 | 0x1F << 12;
    pio.pc = 22;
    pio.osr = u32::MAX;
    pio.osr_count = 0;
    pio.isr = 0x1234;
    pio.isr_count = 7;
    pio.tx.extend([1, 2, 3, 4]);
    pio.rx.extend([5, 6, 7, 8]);
    pio
}

#[test]
fn the_setup_from_a_stale_state_machine_leaves_it_ready_at_the_entry() {
    let mut wire = set_up(stale());
    assert_eq!(
        (
            wire.pio.dirs >> SWCLK.get() & 1,
            wire.pio.levels >> SWCLK.get() & 1
        ),
        (1, 0),
        "SWCLK low and driven"
    );
    assert_eq!(
        (wire.pio.levels | wire.pio.dirs) & OUT_PINS,
        0,
        "GPIO 17 to 22 low and input"
    );
    assert!(wire.pio.tx.is_empty() && wire.pio.rx.is_empty() && wire.rx.is_empty());
    assert_eq!((wire.pio.pc, wire.pio.y), (ENTRY, 4));
    assert_eq!(
        (wire.pio.execctrl, wire.pio.shiftctrl, wire.pio.pinctrl),
        (EXECCTRL, SHIFTCTRL, PINCTRL)
    );
    assert_eq!(wire.pio.clkdiv, 36 << 16);
    wire.target = Target::new();
    wire.violations.clear();
    wire.send(&[Packet::write(SELECT, 0x55)]);
    assert_eq!(
        wire.target.log[0].data,
        Some(with_parity(0x55)),
        "the first packet runs as sent"
    );
    assert_eq!(wire.violations, [] as [String; 0]);
}

#[test]
fn a_change_of_either_fifo_join_flushes_both_fifos() {
    for join in [FJOIN_RX, FJOIN_TX] {
        let mut wire = ready();
        for value in [SHIFTCTRL | join, SHIFTCTRL] {
            wire.pio.tx.extend([1, 2]);
            wire.pio.rx.extend([3]);
            wire.apply(&Write::Reg(Reg::ShiftCtrl, vec![value]));
            assert!(
                wire.pio.tx.is_empty() && wire.pio.rx.is_empty(),
                "{join:#x}: {value:#x} flushes both FIFOs"
            );
        }
        wire.pio.tx.extend([1, 2]);
        wire.apply(&Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL]));
        assert_eq!(wire.pio.tx.len(), 2, "the same value keeps the FIFOs");
    }
}

#[test]
fn forced_instructions_under_a_stale_execctrl_would_release_swclk() {
    let mut writes = setup(Divider::new(1000).expect("1000 kHz is a divider"), 0);
    let execctrl = writes.remove(1);
    writes.insert(6, execctrl);
    let mut wire = Wire::new(stale());
    for write in &writes {
        wire.apply(write);
    }
    assert_eq!(
        wire.pio.dirs >> SWCLK.get() & 1,
        0,
        "the side-set of `set pindirs, 1` set SWCLK's direction to 0"
    );
}

#[test]
fn the_wire_reports_the_hosts_breaks_of_the_protocol() {
    let mut wire = ready();
    // SWDIO driven high, SWCLK high, then SWDIO low while SWCLK stays high.
    wire.force(
        &sequence(SequenceLen::try_from(1).expect("1 is a sequence length"), 1)[..3],
        Pacing::Now,
    );
    wire.force(&[MOV_PINS_NULL], Pacing::Now);
    wire.target.drive = Some(true);
    wire.force(&[SET_PINDIRS_OUT], Pacing::Now);
    wire.target.drive = None;
    wire.pio.levels |= 1 << NRST.get();
    wire.pio.dirs |= 1 << NRST.get();
    wire.force(&[SET_PINDIRS_OUT], Pacing::Now);
    assert_eq!(
        wire.violations,
        [
            "sample 3: SWDIO changed while SWCLK is high",
            "sample 4: the host drives SWDIO while the target does",
            "sample 5: NRST driven high",
        ]
    );
}

#[test]
fn the_target_reports_a_released_host_bit_and_a_driven_turnaround() {
    let mut target = Target::new();
    target.rising(None);
    for bit in driven(0xA5, 8) {
        target.rising(bit);
    }
    target.rising(Some(true));
    assert_eq!(
        target.violations,
        [
            "edge 1: SWDIO released in a bit the host drives",
            "edge 10: SWDIO driven in a turnaround",
        ]
    );
}

#[test]
fn the_failed_packet_answers_decode_as_the_drivers_errors() {
    let mut wire = ready();
    wire.target.acks.push_back(Ack::Wait);
    wire.send(&[Packet::read(DPIDR)]);
    assert_eq!(
        Packet::read(DPIDR).answer(wire.rx[0], wire.rx[1]),
        Some(Answer::Failed(DapError::WaitResponse))
    );
}

#[test]
fn the_restart_of_attach_leaves_nrst_asserted() {
    let mut wire = ready();
    wire.send(&[Packet::Pins(Nrst::Asserted)]);
    wire.apply(&ctrl(ctrl_run(0) | ctrl_restart(0)));
    wire.force(&restart(), Pacing::Now);
    wire.run(4);
    assert_eq!(wire.pio.dirs >> NRST.get() & 1, 1, "NRST still pulled low");
    assert_eq!(wire.pio.pc, ENTRY);
    wire.send(&[Packet::write(SELECT, 1)]);
    assert_eq!(wire.target.log[0].data, Some(with_parity(1)));
    assert_eq!(wire.violations, [] as [String; 0]);
}

/// The idle packet of exactly `cycles` idle cycles.
fn idle(cycles: u32) -> Packet {
    let idle = Idle::within(cycles).expect("the cycles fit one idle packet");
    assert_eq!(idle.cycles(), cycles);
    Packet::Idle(idle)
}

/// The PIO cycles `Wire::send` counts for `packet` alone: the entry's refill, the packet, and the next entry's stall.
fn lone(packet: Packet) -> usize {
    usize::try_from(REFILL_CYCLES + packet.cycles() + 1)
        .expect("a lone packet's cycles fit a usize")
}

/// Sends a write and checks that it runs as sent and that neither side broke the protocol.
fn the_next_write_runs(wire: &mut Wire, context: &str) {
    wire.send(&[Packet::write(SELECT, 9)]);
    assert_eq!(
        wire.target.log.last(),
        Some(&Transfer {
            request: 0xB1,
            ack: Ack::Ok,
            data: Some(with_parity(9)),
        }),
        "{context}"
    );
    assert_eq!(wire.violations, [] as [String; 0], "{context}");
    assert_eq!(wire.target.violations, [] as [String; 0], "{context}");
}

#[test]
fn an_idle_packet_clocks_its_cycles_with_swdio_low_in_one_word_each_way() {
    for n in [1, 2, 14, 31, 32, 33, 46, 2030, 70_000] {
        let mut wire = ready();
        let packet = idle(n);
        assert_eq!(wire.send(&[packet]), lone(packet), "{n}");
        assert_eq!(packet.cycles(), 4 * n + 4);
        assert_eq!(
            wire.target.edges,
            vec![Some(false); usize::try_from(n).expect("n idle cycles fit a usize")],
            "{n}: n idle cycles, SWDIO driven low"
        );
        assert_eq!(wire.rx.len(), 1, "{n}");
        assert_eq!(
            (wire.pio.pc, wire.pio.osr_count, wire.pio.isr_count),
            (ENTRY, 32, 0),
            "{n}: the entry waits on an empty OSR and an empty ISR"
        );
        the_next_write_runs(&mut wire, &format!("after {n}"));
    }
}

#[test]
fn an_idle_packet_after_a_read_drives_swdio_low_without_a_start_bit() {
    let mut wire = ready();
    wire.target.reads.push_back(ID);
    wire.send(&[Packet::read(DPIDR), idle(14), Packet::read(DPIDR)]);
    let edges = &wire.target.edges;
    assert_eq!(
        edges[46..60],
        [Some(false); 14],
        "after the read's turnaround"
    );
    assert_eq!(edges[60..68], driven(0xA5, 8));
    assert_eq!(wire.target.log.len(), 2);
    assert_eq!(wire.rx[..2], ran(ID));
    assert_eq!(wire.rx.len(), 5);
    assert_eq!(wire.violations, [] as [String; 0]);
    assert_eq!(wire.target.violations, [] as [String; 0]);
}

#[test]
fn an_idle_packet_after_a_drain_holds_swdio_low_though_the_latch_held_the_park_bit() {
    let mut wire = ready();
    wire.target.acks.push_back(Ack::Wait);
    wire.send(&[Packet::write(SELECT, 1)]);
    assert_eq!(
        wire.pio.levels >> SWDIO.get() & 1,
        1,
        "the park bit is in the latch"
    );
    resumed(&mut wire);
    let edges = wire.target.edges.len();
    wire.send(&[idle(2)]);
    assert_eq!(wire.target.edges[edges..], [Some(false); 2]);
    the_next_write_runs(&mut wire, "after the drain");
}

#[test]
fn an_idle_packet_after_a_sequence_of_ones_holds_swdio_low() {
    let mut wire = ready();
    wire.apply(&ctrl(CTRL_STOP));
    wire.force(
        &sequence(
            SequenceLen::try_from(8).expect("8 is a sequence length"),
            0xFF,
        ),
        Pacing::HalfBit,
    );
    wire.apply(&ctrl(ctrl_run(0)));
    wire.send(&[idle(2)]);
    assert_eq!(wire.target.edges[8..], [Some(false); 2]);
    the_next_write_runs(&mut wire, "after the sequence");
}

#[test]
fn after_a_wait_an_idle_packet_and_the_same_request_run_as_sent() {
    let mut wire = ready();
    wire.target.acks.push_back(Ack::Wait);
    wire.send(&[Packet::write(SELECT, 1)]);
    let edges = wire.target.edges.len();
    resumed(&mut wire);
    wire.rx.clear();
    wire.send(&[idle(46), Packet::write(SELECT, 1)]);
    let after = &wire.target.edges[edges..];
    assert_eq!(after[0], None, "the resume's turnaround");
    assert_eq!(
        after[1..47],
        [Some(false); 46],
        "no start bit after the drain"
    );
    assert_eq!(after[47..55], driven(0xB1, 8), "the same request again");
    assert_eq!(
        wire.target.log,
        [
            Transfer {
                request: 0xB1,
                ack: Ack::Wait,
                data: None,
            },
            Transfer {
                request: 0xB1,
                ack: Ack::Ok,
                data: Some(with_parity(1)),
            },
        ]
    );
    assert_eq!(wire.rx.len(), 3);
    assert_eq!(wire.rx[1..], ran(1));
    assert_eq!(wire.violations, [] as [String; 0]);
    assert_eq!(wire.target.violations, [] as [String; 0]);
}

#[test]
fn a_fault_after_a_wait_and_its_idle_packet_drains_the_rest() {
    let mut wire = ready();
    wire.target.acks.extend([Ack::Wait, Ack::Fault]);
    wire.send(&[Packet::write(SELECT, 1)]);
    resumed(&mut wire);
    wire.rx.clear();
    let packets = [idle(46), Packet::write(SELECT, 1), Packet::write(SELECT, 2)];
    wire.send(&packets);
    assert_eq!(wire.rx.len(), words(&packets));
    assert_eq!(wire.rx[1..3], [0b100 << 29, u32::MAX]);
    assert_eq!(
        Packet::write(SELECT, 1).answer(wire.rx[1], wire.rx[2]),
        Some(Answer::Failed(DapError::FaultResponse))
    );
    assert!(
        wire.rx[3..].iter().all(|&word| word == u32::MAX),
        "the rest not run"
    );
    assert_eq!(wire.pio.pc, FAIL);
    resumed(&mut wire);
    wire.rx.clear();
    wire.send(&[idle(14), Packet::write(SELECT, 2)]);
    assert_eq!(wire.rx[1..], ran(2));
    assert_eq!(
        wire.target.log.last().map(|t| t.data),
        Some(Some(with_parity(2)))
    );
    assert_eq!(wire.violations, [] as [String; 0]);
    assert_eq!(wire.target.violations, [] as [String; 0]);
}

/// A batch of three transfers between a pins packet and idle packets, and the first RX word of each transfer.
fn mixed_batch() -> ([Packet; 8], [usize; 3]) {
    let packets = [
        Packet::Pins(Nrst::Released),
        idle(5),
        Packet::read(DPIDR),
        idle(100),
        Packet::write(SELECT, 5),
        idle(1),
        Packet::read(DPIDR),
        idle(7),
    ];
    (packets, [2, 5, 8])
}

#[test]
fn every_tx_word_answers_one_rx_word_with_pins_and_idle_packets() {
    let (packets, at) = mixed_batch();
    let transfers = [packets[2], packets[4], packets[6]];
    for ack in [Ack::Fault, Ack::Wait, Ack::Silent] {
        for failed in 0..3 {
            let mut wire = ready();
            wire.target.acks = (0..failed).map(|_| Ack::Ok).chain([ack]).collect();
            wire.send(&packets);
            assert_eq!(wire.rx.len(), words(&packets), "{ack:?} at {failed}");
            let at = at[failed];
            let answer = transfers[failed].answer(wire.rx[at], wire.rx[at + 1]);
            assert!(
                matches!(answer, Some(Answer::Failed(_))),
                "{ack:?} at {failed}: {answer:?}"
            );
            assert!(
                wire.rx[at + 1..].iter().all(|&w| w == u32::MAX),
                "the rest not run"
            );
            assert_eq!(wire.pio.pc, FAIL);
            assert_eq!(wire.violations, [] as [String; 0]);
        }
    }
}

#[test]
fn transfers_answer_their_data_through_packet_answer() {
    let mut wire = ready();
    wire.target.reads.extend([0xDEAD_BEEF, 0xFFFF_FFFF, 0]);
    let packets = [
        Packet::read(DPIDR),
        Packet::write(SELECT, 0x8000_0003),
        Packet::read(DPIDR),
        Packet::write(SELECT, 0),
        Packet::read(DPIDR),
    ];
    wire.send(&packets);
    let answers = wire
        .rx
        .as_chunks::<2>()
        .0
        .iter()
        .zip(packets)
        .map(|(&[a, b], packet)| packet.answer(a, b))
        .collect::<Vec<_>>();
    assert_eq!(
        answers,
        [0xDEAD_BEEF, 0x8000_0003, 0xFFFF_FFFF, 0, 0].map(|v| Some(Answer::Done(v)))
    );
}

/// The PIO cycles of `packet` back to back: two copies less one; `prepare` scripts the target for one.
fn steady(packet: Packet, prepare: impl Fn(&mut Wire)) -> u32 {
    let mut one = ready();
    prepare(&mut one);
    let single = one.send(&[packet]);
    let mut two = ready();
    prepare(&mut two);
    prepare(&mut two);
    u32::try_from(two.send(&[packet, packet]) - single).expect("a packet's cycles fit a u32")
}

#[test]
fn every_packet_takes_its_pio_cycles_back_to_back() {
    let read = steady(Packet::read(DPIDR), |w| w.target.reads.push_back(ID));
    assert_eq!(read, READ_CYCLES);
    assert_eq!(steady(Packet::write(SELECT, 5), |_| ()), WRITE_CYCLES);
    let pins = Packet::Pins(Nrst::Released);
    assert_eq!(steady(pins, |_| ()), PINS_CYCLES);
    for n in [1, 46, 2030] {
        assert_eq!(steady(idle(n), |_| ()), idle(n).cycles(), "{n}");
    }
}

#[test]
fn a_lone_packet_takes_the_refill_its_cycles_and_the_next_entry() {
    for packet in [
        Packet::Pins(Nrst::Released),
        Packet::write(SELECT, 1),
        Packet::write(SELECT, 0x8000_0003),
        idle(3),
    ] {
        let mut wire = ready();
        assert_eq!(wire.send(&[packet]), lone(packet), "{packet:?}");
    }
}

#[test]
#[should_panic(expected = "a modeled SHIFTCTRL")]
fn the_interpreter_runs_under_no_shiftctrl_but_the_setups() {
    let mut wire = ready();
    wire.apply(&Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL | 1 << 30]));
    wire.run(1);
}

#[test]
#[should_panic(expected = "a modeled EXECCTRL")]
fn the_interpreter_runs_under_no_execctrl_field_it_doesnt_model() {
    let mut wire = ready();
    wire.apply(&Write::Reg(Reg::ExecCtrl, vec![EXECCTRL | 1 << 17]));
    wire.run(1);
}
