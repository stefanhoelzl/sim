use super::*;
use probe_rs::architecture::arm::dp::{self, SelectV1};

const DPIDR: RegisterAddress = RegisterAddress::DpRegister(dp::DPIDR::ADDRESS);
const SELECT: RegisterAddress = RegisterAddress::DpRegister(SelectV1::ADDRESS);
const RDBUFF: RegisterAddress = RegisterAddress::DpRegister(RdBuff::ADDRESS);
/// The AP's TAR and DRW.
const TAR: RegisterAddress = RegisterAddress::ApRegister(0x04);
const DRW: RegisterAddress = RegisterAddress::ApRegister(0x0C);

/// The two TX words of a transfer packet.
fn two(packet: Packet) -> [u32; 2] {
    <[u32; 2]>::try_from(packet.words()).expect("a transfer packet has two words")
}

#[test]
fn request_bytes_carry_start_apndp_rnw_a2_a3_parity_stop_and_park() {
    // The well-known request bytes of CMSIS-DAP and Arm IHI 0031H §B4.2: DPIDR read 0xA5, RDBUFF read 0xBD, DRW read
    // 0x9F.
    assert_eq!(Packet::read(DPIDR), Packet::Read { request: 0xA5 });
    assert_eq!(Packet::read(RDBUFF), Packet::Read { request: 0xBD });
    assert_eq!(Packet::read(DRW), Packet::Read { request: 0x9F });
    assert_eq!(
        Packet::write(SELECT, 7),
        Packet::Write {
            request: 0b1011_0001,
            data: 7
        }
    );
    assert_eq!(
        Packet::write(TAR, 0),
        Packet::Write {
            request: 0b1000_1011,
            data: 0
        }
    );
}

#[test]
fn a_transfer_packet_is_pc_request_pc_count_data_and_parity_from_bit_0() {
    let [low, high] = two(Packet::write(SELECT, 0x8000_0003));
    assert_eq!(low & 0x1F, u32::from(TRANSFER));
    assert_eq!(low >> 5 & 0xFF, 0xB1);
    assert_eq!(low >> 13 & 0x1F, u32::from(WRITE_TURN));
    assert_eq!(low >> 18 & 0x1FFF, 32);
    assert_eq!(low >> 31, 1, "data bit 0");
    assert_eq!(high & 0x7FFF_FFFF, 0x8000_0003 >> 1, "data bits 1 to 31");
    assert_eq!(high >> 31, 1, "three ones: odd parity");
    assert_eq!(Packet::write(SELECT, 0).len(), 2);
}

#[test]
fn a_read_packet_goes_to_the_data_phase_without_data() {
    let [low, high] = two(Packet::read(DPIDR));
    assert_eq!(low >> 13 & 0x1F, u32::from(DATA));
    assert_eq!((low >> 31, high), (0, 0), "a read sends no data");
    assert_eq!(Packet::read(DPIDR).len(), 2);
}

#[test]
fn a_pins_packet_is_one_word_of_pc_and_directions() {
    assert_eq!(
        Packet::Pins(Nrst::Asserted).words(),
        [u32::from(LEVELS) | 0b10_0001 << 5]
    );
    assert_eq!(
        Packet::Pins(Nrst::Released).words(),
        [u32::from(LEVELS) | 1 << 5]
    );
    assert_eq!(Packet::Pins(Nrst::Released).len(), 1);
}

/// The idle packet of exactly `cycles` idle cycles.
fn idle(cycles: u32) -> Packet {
    let idle = Idle::within(cycles).expect("the cycles fit one idle packet");
    assert_eq!(idle.cycles(), cycles);
    Packet::Idle(idle)
}

#[test]
fn an_idle_packet_is_one_word_of_pc_and_the_count() {
    for n in [1, 2, 14, 46, 8174, LONGEST_IDLE] {
        let idle = idle(n);
        assert_eq!(idle.words(), [u32::from(IDLE) | (n - 1) << 5], "{n}");
        assert_eq!(idle.len(), 1, "{n}");
    }
    assert_eq!(
        idle(LONGEST_IDLE).words()[0] >> 5,
        (1 << 27) - 1,
        "the count fills its 27 bits"
    );
}

#[test]
fn the_longest_idle_packet_within_cycles_is_that_long_up_to_2_to_the_27() {
    assert_eq!(Idle::within(0), None);
    assert_eq!(Idle::within(1).map(Idle::cycles), Some(1));
    assert_eq!(Idle::within(2048).map(Idle::cycles), Some(2048));
    assert_eq!(
        Idle::within(LONGEST_IDLE + 1).map(Idle::cycles),
        Some(LONGEST_IDLE)
    );
    assert_eq!(Idle::within(u32::MAX).map(Idle::cycles), Some(LONGEST_IDLE));
    assert!(Idle::within(14) < Idle::within(46));
}

#[test]
fn every_packet_takes_its_pio_cycles() {
    assert_eq!(Packet::write(SELECT, 1).cycles(), 196);
    assert_eq!(Packet::read(DPIDR).cycles(), 193);
    assert_eq!(Packet::Pins(Nrst::Asserted).cycles(), 3);
    assert_eq!(idle(46).cycles(), 4 * 46 + 4);
    assert_eq!(idle(LONGEST_IDLE).cycles(), (1 << 29) + 4);
}

#[test]
fn only_reads_and_writes_are_transfers() {
    assert!(Packet::read(DPIDR).is_transfer());
    assert!(Packet::write(SELECT, 1).is_transfer());
    assert!(!Packet::Pins(Nrst::Released).is_transfer());
    assert!(!idle(14).is_transfer());
}

#[test]
fn only_an_ap_access_has_a_trailing_idle_packet() {
    let trailing = Some(Packet::Idle(Idle::TRAILING));
    assert_eq!(Packet::read(DRW).trailing_idle(), trailing);
    assert_eq!(Packet::write(TAR, 1).trailing_idle(), trailing);
    for packet in [
        Packet::read(RDBUFF),
        Packet::write(SELECT, 1),
        Packet::Pins(Nrst::Released),
        idle(14),
    ] {
        assert_eq!(packet.trailing_idle(), None, "{packet:?}");
    }
    assert_eq!(Idle::TRAILING.cycles(), 44);
}

#[test]
fn an_ap_access_a_dp_write_and_the_rdbuff_read_follow_an_ap_access_reads_and_writes_alike() {
    let (read, write) = (Packet::read(DRW), Packet::write(DRW, 1));
    let rdbuff = Packet::read(RDBUFF);
    for before in [read, write] {
        assert!(read.follows_ap_access(before), "{before:?}");
        assert!(write.follows_ap_access(before), "{before:?}");
        assert!(
            rdbuff.follows_ap_access(before),
            "the read of RDBUFF after {before:?}"
        );
        assert!(
            Packet::write(SELECT, 1).follows_ap_access(before),
            "a DP write after {before:?}"
        );
        assert!(
            !Packet::read(DPIDR).follows_ap_access(before),
            "another DP read after {before:?}"
        );
    }
}

#[test]
fn no_packet_follows_an_ap_access_after_a_dp_access_the_pins_or_an_idle_packet() {
    let (read, write) = (Packet::read(DRW), Packet::write(DRW, 1));
    let rdbuff = Packet::read(RDBUFF);
    for before in [
        Packet::write(SELECT, 1),
        Packet::read(DPIDR),
        Packet::Pins(Nrst::Released),
        idle(14),
    ] {
        assert!(!read.follows_ap_access(before), "{before:?}");
        assert!(!write.follows_ap_access(before), "{before:?}");
        assert!(!rdbuff.follows_ap_access(before), "{before:?}");
        assert!(
            !Packet::write(SELECT, 2).follows_ap_access(before),
            "a DP write after {before:?}"
        );
    }
}

/// The RX words of a transfer that ran with the OK acknowledgment, `data`, and the parity bit `parity`.
fn ran(data: u32, parity: u32) -> (u32, u32) {
    (0b001 | data << 3, (data >> 29) << 28 | parity << 31)
}

#[test]
fn a_transfer_answers_its_data_and_a_read_its_parity_check() {
    let read = Packet::read(DPIDR);
    let (a, b) = ran(0x0BE1_2477, 1);
    assert_eq!(
        read.answer(a, b),
        Some(Answer::Done(0x0BE1_2477)),
        "15 ones: odd parity"
    );
    assert_eq!(read.answer(a, 0), Some(Answer::Parity));
    let (a, b) = ran(3, 0);
    assert_eq!(read.answer(a, b), Some(Answer::Done(3)), "even parity");
    assert_eq!(read.answer(a, 1 << 31), Some(Answer::Parity));
    let write = Packet::write(SELECT, 1);
    let (a, b) = ran(1, 0);
    assert_eq!(
        write.answer(a, b),
        Some(Answer::Done(1)),
        "a write's echo has no check"
    );
}

#[test]
fn a_transfer_answers_data_bits_0_to_28_from_a_and_29_to_31_from_b() {
    let read = Packet::read(DPIDR);
    for data in [
        0,
        1,
        1 << 28,
        1 << 29,
        1 << 31,
        0xE000_0000,
        0xDEAD_BEEF,
        u32::MAX,
    ] {
        let (a, b) = ran(data, data.count_ones() % 2);
        assert_eq!(read.answer(a, b), Some(Answer::Done(data)), "{data:#x}");
        assert_eq!(
            b & 0x0FFF_FFFF,
            0,
            "{data:#x}: B's bits 0 to 27 are 0, so bit 0 isn't \"not run\""
        );
    }
    let (a, b) = ran(0xE000_0000, 0);
    assert_eq!(
        read.answer(a, b),
        Some(Answer::Parity),
        "the parity counts B's three data bits"
    );
}

#[test]
fn a_failed_packet_answers_its_acknowledgment_in_wire_order() {
    let read = Packet::read(DPIDR);
    assert_eq!(
        read.answer(0b010 << 29, u32::MAX),
        Some(Answer::Failed(DapError::WaitResponse))
    );
    assert_eq!(
        read.answer(0b100 << 29, u32::MAX),
        Some(Answer::Failed(DapError::FaultResponse))
    );
    let write = Packet::write(SELECT, 1);
    assert_eq!(
        write.answer(0b111 << 29, u32::MAX),
        Some(Answer::Failed(DapError::NoAcknowledge))
    );
    assert_eq!(
        write.answer(0, u32::MAX),
        Some(Answer::Failed(DapError::Protocol(WireProtocol::Swd)))
    );
    assert_eq!(
        write.answer(u32::MAX, u32::MAX),
        Some(Answer::Failed(DapError::NoAcknowledge)),
        "a drained packet reads as no acknowledgment"
    );
}

#[test]
fn a_pins_packet_answers_the_levels_of_swdio_and_nrst_and_an_idle_packet_nothing() {
    let pins = Packet::Pins(Nrst::Released);
    assert_eq!(pins.answer(1 << 5, 0), Some(Answer::Done(1 << 5)));
    assert_eq!(levels(0), (false, false));
    assert_eq!(levels(1), (true, false));
    assert_eq!(levels(1 << 5), (false, true));
    assert_eq!(levels(0x3F), (true, true));
    assert_eq!(
        levels(!0x21),
        (false, false),
        "the other GPIOs of the answer don't count"
    );
    assert_eq!(idle(14).answer(0, 0), None);
}
