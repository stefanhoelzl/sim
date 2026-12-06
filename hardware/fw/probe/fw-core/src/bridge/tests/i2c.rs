//! The I2C bridge: the speed check, the per-op timeout and its tie rule, and the result of each failure.

use super::Rig;
use super::fake::{Clock, Event, Script, Seen};
use crate::bridge::i2c::timeout_us;
use crate::bridge::{I2cFailure, I2cSpeed, regs};
use fw_protocol::{Bytes, Hz, I2cAddr, Len, Nack, Op, OpResult};
use std::vec::Vec;

const ADDR: u8 = 0x50;

fn addr() -> I2cAddr {
    I2cAddr::try_from(ADDR).expect("0x50 is a 7-bit I2C address")
}

fn speed(hz: u32) -> I2cSpeed {
    I2cSpeed::try_from(Hz::new(hz)).expect("the speed is in the I2C range")
}

fn config(hz: u32) -> Op<'static> {
    Op::I2cConfig { speed: Hz::new(hz) }
}

/// An `I2cWrite` of one byte.
fn write() -> Op<'static> {
    Op::I2cWrite {
        addr: addr(),
        bytes: Bytes::try_from(&[0xA5][..]).expect("one byte fits a Bytes"),
    }
}

/// A rig with a session open and one scripted I2C op of `us` microseconds and `outcome`.
fn scripted(clock: &Clock, us: u64, outcome: Result<Vec<u8>, I2cFailure>) -> Rig<'_> {
    let mut rig = Rig::open(clock);
    rig.hw.i2c.push_back(Script { us, outcome });
    rig
}

#[test]
fn the_speed_check_refuses_the_drivers_minimum_minus_1_and_accepts_its_minimum() {
    // At 144 MHz: 1318 Hz gives a period of (144e6 + 659) / 1318 = 109256 clocks and a low count of 65553 > 0xFFFF;
    // 1319 Hz gives 109174 and 65504.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(config(1_318)), OpResult::InvalidSpeed);
    assert_eq!(rig.hw.take(), [], "the driver never sees it");
    assert_eq!(rig.one(config(1_319)), OpResult::Done);
    assert_eq!(rig.hw.take(), [Event::I2cConfigure(1_319)]);
}

#[test]
fn the_speed_check_accepts_the_drivers_maximum_and_refuses_one_hz_more() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(config(1_000_000)), OpResult::Done);
    assert_eq!(rig.hw.take(), [Event::I2cConfigure(1_000_000)]);
    assert_eq!(rig.one(config(1_000_001)), OpResult::InvalidSpeed);
    assert_eq!(
        rig.one(config(0)),
        OpResult::InvalidSpeed,
        "0 Hz would divide by zero"
    );
}

#[test]
fn the_speed_check_follows_the_drivers_counts_and_its_fast_mode_plus_clock() {
    // Both counts above 0xFFFF: 144 MHz / 800 Hz = 180000 clocks, 72000 high and 108000 low.
    assert!(!regs::i2c_accepts(144_000_000, 800));
    // Both counts below 8: 12 MHz / 1 MHz = 12 clocks, 5 high and 7 low.
    assert!(!regs::i2c_accepts(12_000_000, 999_999));
    // Fast mode plus needs a clk_peri above 32 MHz: 20 MHz / 1 MHz = 20 clocks, 12 low and 8 high.
    assert!(regs::i2c_accepts(20_000_000, 999_999));
    assert!(!regs::i2c_accepts(20_000_000, 1_000_000));
    assert!(regs::i2c_accepts(40_000_000, 1_000_000));
}

#[test]
fn the_low_count_may_reach_0xffff_and_not_one_more() {
    // At 1000 Hz: 109 225 000 Hz gives a period of (109 225 000 + 500) / 1000 = 109 225 clocks and a low count of
    // 109 225 x 3 / 5 = 65 535; 109 227 000 Hz gives 109 227 clocks and a low count of 327 681 / 5 = 65 536.
    assert!(regs::i2c_accepts(109_225_000, 1_000));
    assert!(!regs::i2c_accepts(109_227_000, 1_000));
}

#[test]
fn fast_mode_plus_needs_a_clk_peri_above_32_mhz_not_at_it() {
    assert!(!regs::i2c_accepts(32_000_000, 1_000_000), "at 32 MHz");
    assert!(regs::i2c_accepts(32_000_001, 1_000_000), "above 32 MHz");
}

#[test]
fn i2c1_runs_at_the_drivers_default_of_100_khz() {
    assert_eq!(speed(100_000), I2cSpeed::DEFAULT);
    assert_eq!(Hz::from(I2cSpeed::DEFAULT), Hz::new(100_000));
}

/// Whether embassy-rp 0.10.0's `set_config_inner` accepts `speed` at `clk` (`i2c.rs` lines 411 to 462), transcribed
/// with every check, the SDA hold count included.
fn driver_accepts(clk: u32, speed: u32) -> bool {
    if speed > 1_000_000 {
        return false;
    }
    let period = (clk + speed / 2) / speed;
    let lcnt = period * 3 / 5;
    let hcnt = period - lcnt;
    if hcnt > 0xffff || lcnt > 0xffff || hcnt < 8 || lcnt < 8 {
        return false;
    }
    let hold = if speed < 1_000_000 {
        clk * 3 / 10_000_000 + 1
    } else if clk <= 32_000_000 {
        return false;
    } else {
        clk * 3 / 25_000_000 + 1
    };
    hold <= lcnt - 2
}

/// The speeds where the driver's answer at 144 MHz changes, and the ends of the range: the low count passes 0xFFFF
/// between 1318 and 1319 Hz, fast mode plus ends at 1 MHz; the high count's minimum of 8 and the hold count (at most
/// 44 against a low count of at least 84) never decide at this clock.
const SPEED_EDGES: [u32; 8] = [
    1,
    1_318,
    1_319,
    999_999,
    1_000_000,
    1_000_001,
    1_999_999,
    u32::MAX,
];

#[test]
fn the_speed_check_accepts_exactly_what_the_driver_accepts_at_each_edge() {
    let clk = crate::clocks::PERI_CLOCK.get();
    for speed in SPEED_EDGES {
        let ours = I2cSpeed::try_from(Hz::new(speed)).is_ok();
        assert_eq!(ours, driver_accepts(clk, speed), "{speed} Hz");
    }
}

#[test]
fn the_timeout_of_a_1_byte_op_is_twice_its_18_clocks_plus_10_ms() {
    assert_eq!(timeout_us(2, speed(100_000)), 2 * 180 + 10_000);
    assert_eq!(timeout_us(2, speed(400_000)), 2 * 45 + 10_000);
}

#[test]
fn the_timeout_of_a_long_op_grows_with_its_bytes() {
    // 4001 bytes x 9 clocks = 36009 clocks: 360090 us at 100 kHz, 90022.5 us at 400 kHz, rounded up.
    assert_eq!(timeout_us(4_001, speed(100_000)), 2 * 360_090 + 10_000);
    assert_eq!(timeout_us(4_001, speed(400_000)), 2 * 90_023 + 10_000);
}

#[test]
fn the_timeout_saturates_beyond_u32_microseconds() {
    assert_eq!(timeout_us(usize::MAX / 9_000_000, speed(1_319)), u32::MAX);
}

#[test]
fn an_op_that_finishes_1_us_before_its_timeout_answers_done() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 10_359, Ok(Vec::new()));
    assert_eq!(rig.one(write()), OpResult::Done);
    assert_eq!(
        rig.hw.take(),
        [Event::I2c(Seen::Write(ADDR, std::vec![0xA5]))]
    );
    assert_eq!(clock.now_us(), 10_359);
}

#[test]
fn an_op_that_finishes_at_its_timeout_wins_the_tie() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 10_360, Ok(Vec::new()));
    assert_eq!(rig.one(write()), OpResult::Done);
    assert_eq!(
        rig.hw.take(),
        [Event::I2c(Seen::Write(ADDR, std::vec![0xA5]))]
    );
}

#[test]
fn an_op_past_its_timeout_answers_timeout_and_resets_i2c1_at_the_configured_speed() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 2 * 45 + 10_000 + 1, Ok(Vec::new()));
    rig.one(config(400_000));
    rig.hw.take();
    assert_eq!(
        rig.one(write()),
        OpResult::Timeout {
            remaining: core::iter::empty().collect()
        }
    );
    assert_eq!(clock.now_us(), 2 * 45 + 10_000);
    assert_eq!(
        rig.hw.take(),
        [
            Event::I2c(Seen::Write(ADDR, std::vec![0xA5])),
            Event::I2cConfigure(400_000)
        ]
    );
    assert!(!clock.has_deadline(), "the abandoned op left no deadline");
}

#[test]
fn a_write_read_counts_both_address_bytes_in_its_timeout() {
    // One byte written and one read: 4 bytes x 9 clocks at 100 kHz is 360 us, so the timeout is 10720 us.
    let clock = Clock::default();
    let mut rig = scripted(&clock, 10_721, Ok(std::vec![0]));
    let op = Op::I2cWriteRead {
        addr: addr(),
        bytes: Bytes::try_from(&[1][..]).expect("one byte fits a Bytes"),
        len: Len::MIN,
    };
    assert!(matches!(rig.one(op), OpResult::Timeout { .. }));
    assert_eq!(clock.now_us(), 10_720);
}

#[test]
fn a_read_counts_its_address_byte_in_its_timeout() {
    // One byte read and its address byte: 2 bytes x 9 clocks at 100 kHz is 180 us, so the timeout is 10360 us.
    let read = Op::I2cRead {
        addr: addr(),
        len: Len::MIN,
    };
    let clock = Clock::default();
    let mut rig = scripted(&clock, 10_361, Ok(std::vec![7]));
    assert!(matches!(rig.one(read), OpResult::Timeout { .. }));
    assert_eq!(clock.now_us(), 10_360);
    let clock = Clock::default();
    let mut rig = scripted(&clock, 10_360, Ok(std::vec![7]));
    assert_eq!(rig.one(read), OpResult::Data(&[7]));
}

#[test]
fn a_read_answers_the_bytes_the_target_sent() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 100, Ok(std::vec![1, 2, 3]));
    let op = Op::I2cRead {
        addr: addr(),
        len: Len::try_from(3).expect("3 is a length"),
    };
    assert_eq!(rig.one(op), OpResult::Data(&[1, 2, 3]));
    assert_eq!(rig.hw.take(), [Event::I2c(Seen::Read(ADDR, 3))]);
}

#[test]
fn a_write_read_writes_its_bytes_then_answers_the_bytes_read() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 100, Ok(std::vec![9, 8]));
    let op = Op::I2cWriteRead {
        addr: addr(),
        bytes: Bytes::try_from(&[0x10][..]).expect("one byte fits a Bytes"),
        len: Len::try_from(2).expect("2 is a length"),
    };
    assert_eq!(rig.one(op), OpResult::Data(&[9, 8]));
    assert_eq!(
        rig.hw.take(),
        [Event::I2c(Seen::WriteRead(ADDR, std::vec![0x10], 2))]
    );
}

#[test]
fn an_address_nack_answers_nack_address_without_a_reset() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 100, Err(I2cFailure::AddressNack));
    let op = Op::I2cRead {
        addr: addr(),
        len: Len::MIN,
    };
    assert_eq!(rig.one(op), OpResult::Nack(Nack::Address));
    assert_eq!(rig.hw.take(), [Event::I2c(Seen::Read(ADDR, 1))]);
}

#[test]
fn an_abort_with_abrt_txdata_noack_answers_nack_data_without_a_reset() {
    let clock = Clock::default();
    let source = regs::ABRT_TXDATA_NOACK | 1 << 7;
    let mut rig = scripted(&clock, 100, Err(I2cFailure::Abort { source }));
    assert_eq!(rig.one(write()), OpResult::Nack(Nack::Data));
    assert_eq!(rig.hw.take().len(), 1, "no I2cConfigure");
}

#[test]
fn an_abort_without_abrt_txdata_noack_answers_aborted_and_resets_i2c1_at_the_configured_speed() {
    let clock = Clock::default();
    let source = 1 << 7;
    let mut rig = scripted(&clock, 100, Err(I2cFailure::Abort { source }));
    assert_eq!(rig.one(config(400_000)), OpResult::Done);
    rig.hw.take();
    assert_eq!(rig.one(write()), OpResult::Aborted { source });
    assert_eq!(rig.hw.take()[1..], [Event::I2cConfigure(400_000)]);
}

#[test]
fn a_refusal_answers_refused_without_a_reset() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 0, Err(I2cFailure::Refused));
    assert_eq!(rig.one(write()), OpResult::Refused);
    assert_eq!(rig.hw.take().len(), 1, "no I2cConfigure");
}

#[test]
fn a_lost_arbitration_answers_arbitration_lost_without_a_reset() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 100, Err(I2cFailure::ArbitrationLoss));
    assert_eq!(rig.one(write()), OpResult::ArbitrationLost);
    assert_eq!(rig.hw.take().len(), 1, "no I2cConfigure");
}

#[test]
fn a_failed_read_answers_its_failure_and_no_data() {
    let clock = Clock::default();
    let mut rig = scripted(&clock, 100, Err(I2cFailure::AddressNack));
    let read = Op::I2cRead {
        addr: addr(),
        len: Len::try_from(4).expect("4 is a length"),
    };
    assert_eq!(
        rig.run(&[read, Op::StopAll]),
        [OpResult::Nack(Nack::Address), OpResult::Skipped]
    );
}
