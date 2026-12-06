use super::*;
use crate::swd::program::Divider;

/// The idle packet of exactly `cycles` idle cycles.
fn idle(cycles: u32) -> Idle {
    let idle = Idle::within(cycles).expect("the cycles fit one idle packet");
    assert_eq!(idle.cycles(), cycles);
    idle
}

/// d with the default setting at 9 MHz, whose clock limit is above it.
fn backoff() -> Backoff {
    let clock = Idle::clock_limit(Divider::new(9000).expect("9000 kHz is a divider"));
    Backoff::new(
        setting(2048).expect("2048 idle cycles are a setting"),
        clock,
    )
}

/// d after `n` WAITs in a row.
fn after_waits(n: usize) -> Backoff {
    let mut backoff = backoff();
    for _ in 0..n {
        backoff.waited();
    }
    backoff
}

#[test]
fn max_wait_idle_is_0_to_2_to_the_27() {
    assert_eq!(setting(0), Ok(None));
    for refused in [LONGEST_IDLE + 1, u32::MAX] {
        assert_eq!(setting(refused), Err(SwdError::WaitIdle(refused)));
    }
    for max in [1, 13, 14, 2048, 8175, LONGEST_IDLE] {
        assert_eq!(
            setting(max).map(|idle| idle.map(Idle::cycles)),
            Ok(Some(max))
        );
    }
}

#[test]
fn the_clock_limit_fits_an_idle_packet_a_write_and_its_trailing_idle_packet_in_250_ms() {
    // 2 kHz: 2000 PIO cycles, less the refill 1, the write 196, and the trailing idle packet 4 * 44 + 4, leaves 1623,
    // and an idle packet of 404 takes 1620.
    assert_eq!(Idle::clock_limit(Divider::SLOWEST).cycles(), 404);
    assert_eq!(
        Idle::clock_limit(Divider::new(1000).expect("1000 kHz is a divider")).cycles(),
        249_904
    );
    assert_eq!(
        Idle::clock_limit(Divider::new(36_000).expect("36000 kHz is a divider")).cycles(),
        8_999_904,
        "below the longest idle packet even at the fastest clock"
    );
}

#[test]
fn d_starts_at_0_and_doubles_from_32_with_each_wait() {
    assert_eq!(backoff().d, 0);
    assert_eq!(backoff().idle(), None);
    assert_eq!(after_waits(1).d, 32);
    assert_eq!(after_waits(1).idle(), Some(idle(32)), "an idle packet of d");
    assert_eq!(after_waits(2).d, 64);
    assert_eq!(after_waits(2).idle(), Some(idle(64)));
}

#[test]
fn d_stops_at_its_limit() {
    assert_eq!(after_waits(6).d, 1024);
    assert_eq!(after_waits(7).d, 2048);
    assert_eq!(after_waits(8).d, 2048, "the setting");
    assert_eq!(after_waits(12).idle(), Some(idle(2048)));
}

#[test]
fn d_doubles_on_waits_that_are_not_in_a_row() {
    let mut backoff = after_waits(1);
    backoff.ran(63);
    backoff.waited();
    assert_eq!(backoff.d, 64);
    backoff.ran(63);
    assert_eq!(backoff.d, 64, "the WAIT started the count again");
}

#[test]
fn d_halves_after_64_clean_transfer_packets_down_to_its_floor_32() {
    let mut backoff = after_waits(3);
    backoff.ran(63);
    assert_eq!(backoff.d, 128, "63 aren't enough");
    backoff.ran(1);
    assert_eq!(backoff.d, 64);
    backoff.ran(64);
    assert_eq!(backoff.d, 32);
    backoff.ran(64);
    assert_eq!(backoff.d, 32, "16 is below the floor");
    assert_eq!(backoff.idle(), Some(idle(32)));
    let mut backoff = after_waits(4);
    backoff.ran(130);
    assert_eq!(backoff.d, 64, "two halvings in one batch");
    backoff.ran(62);
    assert_eq!(backoff.d, 32, "the 2 left over count");
    let mut backoff = after_waits(12);
    backoff.ran(64);
    assert_eq!(backoff.d, 1024);
    backoff.ran(usize::MAX - 63);
    assert_eq!(backoff.d, 32, "the floor holds for any count");
}

#[test]
fn the_count_of_clean_transfer_packets_saturates() {
    let mut backoff = after_waits(12);
    backoff.ran(63);
    backoff.ran(usize::MAX);
    assert_eq!(backoff.d, 32, "usize::MAX on top of 63 left over");
}

#[test]
fn without_a_wait_d_stays_0() {
    let mut backoff = backoff();
    backoff.ran(usize::MAX);
    assert_eq!(backoff.d, 0);
    backoff.set_clock(Idle::clock_limit(Divider::SLOWEST));
    assert_eq!(backoff.idle(), None, "a new clock raises no floor");
}

#[test]
fn set_clock_lowers_d_to_the_new_limit() {
    let mut backoff = after_waits(12);
    backoff.set_clock(Idle::clock_limit(Divider::SLOWEST));
    assert_eq!(backoff.d, 404);
    backoff.waited();
    assert_eq!(backoff.d, 404, "the limit holds");
    backoff.set_clock(Idle::clock_limit(
        Divider::new(9000).expect("9000 kHz is a divider"),
    ));
    assert_eq!(backoff.d, 404, "a faster clock doesn't raise d");
}

#[test]
fn the_smaller_limit_holds() {
    let clock = Idle::clock_limit(Divider::new(9000).expect("9000 kHz is a divider"));
    let mut backoff = Backoff::new(setting(14).expect("14 idle cycles are a setting"), clock);
    backoff.waited();
    assert_eq!(backoff.d, 14, "the setting, below the first WAIT's 32");
    assert_eq!(backoff.idle(), Some(idle(14)));
    backoff.ran(63);
    assert_eq!(backoff.d, 14);
    backoff.ran(1);
    assert_eq!(backoff.d, 14, "the setting caps the floor too");
    let mut backoff = Backoff::new(
        setting(LONGEST_IDLE).expect("the longest idle is a setting"),
        Idle::clock_limit(Divider::SLOWEST),
    );
    for _ in 0..5 {
        backoff.waited();
    }
    assert_eq!(backoff.d, 404, "the clock limit");
    let mut backoff = Backoff::new(None, clock);
    backoff.waited();
    assert_eq!(backoff.d, 0, "max_wait_idle 0: no idle cycles");
}
