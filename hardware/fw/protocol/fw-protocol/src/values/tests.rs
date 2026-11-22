use super::*;
use crate::Timers;
use core::fmt::Debug;
use std::string::ToString;

/// That `T` takes `min` and `max`, refuses the numbers just outside them where they exist, and gives the number back.
fn bounds<R, T>(min: R, max: R, below: Option<R>, above: Option<R>)
where
    R: Copy + Debug + PartialEq + From<T>,
    T: TryFrom<R, Error = OutOfRange> + Copy + Debug,
{
    for raw in [min, max] {
        assert_eq!(T::try_from(raw).map(R::from), Ok(raw));
    }
    for raw in below.into_iter().chain(above) {
        assert_eq!(T::try_from(raw).map(R::from), Err(OutOfRange), "{raw:?}");
    }
}

#[test]
fn a_pin_is_0_to_47() {
    bounds::<u8, Pin>(0, 47, None, Some(48));
    assert_eq!((Pin::MIN.get(), Pin::MAX.get()), (0, 47));
}

#[test]
fn a_named_pin_is_its_number_up_to_47() {
    assert_eq!(Pin::new::<0>(), Pin::MIN);
    assert_eq!(Pin::new::<47>(), Pin::MAX);
    assert_eq!(Pin::new::<16>().get(), 16);
}

#[test]
fn an_i2c_address_is_0_to_0x7f() {
    bounds::<u8, I2cAddr>(0, 0x7F, None, Some(0x80));
    assert_eq!((I2cAddr::MIN.get(), I2cAddr::MAX.get()), (0, 0x7F));
}

#[test]
fn a_channel_is_0_to_15() {
    bounds::<u8, Channel>(0, 15, None, Some(16));
}

#[test]
fn a_timer_is_0_to_3() {
    bounds::<u8, Timer>(0, 3, None, Some(4));
}

#[test]
fn a_state_machine_is_0_to_3() {
    bounds::<u8, Sm>(0, 3, None, Some(4));
}

#[test]
fn a_slot_is_0_to_31() {
    bounds::<u8, Slot>(0, 31, None, Some(32));
}

#[test]
fn a_count_is_1_to_2_pow_28_minus_1() {
    bounds::<u32, Count>(1, (1 << 28) - 1, Some(0), Some(1 << 28));
    assert_eq!((Count::MIN.get(), Count::MAX.get()), (1, 0x0FFF_FFFF));
}

#[test]
fn a_length_is_1_to_65535() {
    bounds::<u16, Len>(1, u16::MAX, Some(0), None);
}

#[test]
fn a_write_has_at_least_one_byte() {
    assert_eq!(Bytes::try_from(&[7][..]).map(Bytes::get), Ok(&[7][..]));
    assert_eq!(
        Bytes::try_from(&[7, 8][..]).map(<&[u8]>::from),
        Ok(&[7, 8][..])
    );
    assert_eq!(Bytes::try_from(&[][..]), Err(OutOfRange));
}

#[test]
fn a_build_id_has_at_most_64_bytes() {
    let id = "0123456789abcdef".repeat(4);
    assert_eq!(
        BuildId::try_from(id.as_str()).map(<&str>::from),
        Ok(id.as_str())
    );
    assert_eq!(
        BuildId::try_from(std::format!("{id}0").as_str()),
        Err(OutOfRange)
    );
    assert_eq!(BuildId::try_from("").map(BuildId::get), Ok(""));
}

#[test]
fn a_duration_is_any_number_of_microseconds() {
    assert_eq!(u32::from(Micros::new(u32::MAX)), u32::MAX);
    assert_eq!(Micros::new(0).get(), 0);
}

/// That the encoding `max` decodes to `T`'s largest value `largest` and the encoding `above`, of the number after it,
/// doesn't.
fn decodes_up_to<T>(largest: T, max: &[u8], above: &[u8])
where
    T: serde::de::DeserializeOwned + Debug + PartialEq,
{
    assert_eq!(postcard::from_bytes::<T>(max), Ok(largest));
    assert!(postcard::from_bytes::<T>(above).is_err(), "{above:?}");
}

#[test]
fn a_value_above_its_range_does_not_decode() {
    decodes_up_to(Pin::MAX, &[47], &[48]);
    decodes_up_to(I2cAddr::MAX, &[0x7F], &[0x80]);
    decodes_up_to(Channel::MAX, &[15], &[16]);
    decodes_up_to(Timer::MAX, &[3], &[4]);
    decodes_up_to(Sm::MAX, &[3], &[4]);
    decodes_up_to(Slot::MAX, &[31], &[32]);
    // The varints of 2^28 - 1 and 2^28.
    decodes_up_to(
        Count::MAX,
        &[0xFF, 0xFF, 0xFF, 0x7F],
        &[0x80, 0x80, 0x80, 0x80, 0x01],
    );
    let mut longest = std::vec![64];
    longest.extend([b'0'; 64]);
    assert_eq!(
        postcard::from_bytes::<BuildId<'_>>(&longest).map(|id| id.get().len()),
        Ok(64)
    );
    let mut long = std::vec![65];
    long.extend([b'0'; 65]);
    assert!(postcard::from_bytes::<BuildId<'_>>(&long).is_err());
}

#[test]
fn a_count_of_0_does_not_decode() {
    assert_eq!(postcard::from_bytes::<Count>(&[1]), Ok(Count::MIN));
    assert!(postcard::from_bytes::<Count>(&[0]).is_err());
}

#[test]
fn an_empty_write_does_not_decode() {
    assert_eq!(
        postcard::from_bytes::<Bytes<'_>>(&[1, 9]).map(Bytes::get),
        Ok(&[9][..])
    );
    assert!(postcard::from_bytes::<Bytes<'_>>(&[0]).is_err());
}

#[test]
fn a_timer_set_with_a_fifth_timer_does_not_decode() {
    assert_eq!(
        postcard::from_bytes::<Timers>(&[0x0F]).map(u8::from),
        Ok(0x0F)
    );
    assert!(postcard::from_bytes::<Timers>(&[0x10]).is_err());
}

#[test]
fn a_truncated_value_does_not_decode() {
    assert!(postcard::from_bytes::<Bytes<'_>>(&[2, 9]).is_err());
    assert!(postcard::from_bytes::<BuildId<'_>>(&[2, b'a']).is_err());
    assert!(postcard::from_bytes::<Count>(&[0xFF]).is_err());
}

#[test]
fn a_build_id_that_is_not_utf8_does_not_decode() {
    assert_eq!(
        postcard::from_bytes::<BuildId<'_>>(&[1, b'a']).map(BuildId::get),
        Ok("a")
    );
    assert!(postcard::from_bytes::<BuildId<'_>>(&[1, 0xFF]).is_err());
}

#[test]
fn out_of_range_says_so() {
    assert_eq!(
        OutOfRange.to_string(),
        "the value is outside the range of its type"
    );
}

#[test]
fn every_timer_and_every_state_machine_is_0_to_3_in_order() {
    assert!(Timer::all().map(Timer::get).eq(0..=3));
    assert!(Sm::all().map(Sm::get).eq(0..=3));
}
