//! The places of N, Z, C, and V, a byte each, so that one `u32` operation handles the four
//! (specs/planned/lean-compiler/flag-places.md). No other code sees a byte.

use super::Place;

/// Where a flag is: bits 1:0 are its place in a boundary's word, bit 2 says it is in both, bit 3 that it is dropped, no
/// later instruction reading it before one writes it. It holds one of the six bytes of `at` and `DROPPED`
/// (invariant-not-enforced: loc-byte-valid).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Loc(u8);

impl Loc {
    /// In EFLAGS only.
    pub(super) const HOST: Self = Self(1);
    /// Nowhere.
    pub(super) const DROPPED: Self = Self(8);

    /// At `place`.
    pub(super) const fn at(place: Place) -> Self {
        Self(match place {
            Place::Mem => 0,
            Place::Host => 1,
            Place::Const(false) => 2,
            Place::Const(true) => 3,
            Place::Both => 4,
        })
    }

    /// The place of a flag, none if it is dropped.
    pub(super) const fn known(self) -> Option<Place> {
        match self.0 {
            0 => Some(Place::Mem),
            1 => Some(Place::Host),
            2 => Some(Place::Const(false)),
            3 => Some(Place::Const(true)),
            4 => Some(Place::Both),
            _ => None,
        }
    }

    /// The place of a flag the code reads, stores, or joins.
    pub(super) fn place(self) -> Place {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: dropped-flag-unread (no instruction reads a flag the code dropped)"
        )]
        self.known().expect("a flag that is read isn't dropped")
    }
}

/// The places of the four flags, in the order N, Z, C, V.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Places([Loc; 4]);

impl Places {
    /// Each flag at its place of `locs`.
    pub(super) const fn new(locs: [Loc; 4]) -> Self {
        Self(locs)
    }

    /// Where each flag is.
    pub(super) const fn each(self) -> [Loc; 4] {
        self.0
    }

    /// Where flag `i` is.
    pub(super) const fn flag(self, i: usize) -> Loc {
        self.0[i]
    }

    /// Flag `i` is at `loc` now.
    pub(super) const fn set(&mut self, i: usize, loc: Loc) {
        self.0[i] = loc;
    }

    /// The places as the bits of a boundary's word, two for each flag.
    pub(super) fn word(self) -> u32 {
        let places = self.bytes() & 0x0303_0303;
        (places | places >> 6 | places >> 12 | places >> 18) & 0xFF
    }

    /// After an instruction that changes EFLAGS: what was there is gone. The state words hold what was in both; a flag
    /// that was only in EFLAGS is dropped.
    pub(super) fn forget_host(&mut self) {
        let places = self.bytes();
        // Bit 0 of each byte 1: the other odd byte, 3, has bit 1 too.
        let host = places & !(places >> 1) & 0x0101_0101;
        let kept = (places ^ host) & !0x0404_0404;
        self.0 = (kept | host << 3).to_le_bytes().map(Loc);
    }

    /// Whether a flag is dropped.
    pub(super) fn dropped(self) -> bool {
        self.bytes() & 0x0808_0808 != 0
    }

    /// Whether every flag is in its state word: there alone, or in both.
    pub(super) fn all_stored(self) -> bool {
        self.bytes() & !0x0404_0404 == 0
    }

    /// The byte of each flag, N's the lowest.
    fn bytes(self) -> u32 {
        u32::from_le_bytes(self.0.map(|loc| loc.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Place, Tracker};
    use super::{Loc, Places};

    /// Every place.
    const PLACES: [Place; 5] = [
        Place::Mem,
        Place::Host,
        Place::Both,
        Place::Const(false),
        Place::Const(true),
    ];

    /// Where a flag at `place` is, dropped if that is none.
    fn loc(place: Option<Place>) -> Loc {
        place.map_or(Loc::DROPPED, Loc::at)
    }

    /// `check` of every four places, dropped among them, with their `Places`.
    fn each_four(check: impl Fn([Option<Place>; 4], Places)) {
        let each: [Option<Place>; 6] = core::array::from_fn(|k| PLACES.get(k).copied());
        for k in 0..6_usize.pow(4) {
            let four = [1, 6, 36, 216].map(|step| each[k / step % 6]);
            check(four, Places::new(four.map(loc)));
        }
    }

    /// The bits of `four` in a boundary's word.
    fn word_of(four: [Option<Place>; 4]) -> u32 {
        four.iter().rev().fold(0, |word, place| {
            let bits = match place {
                Some(Place::Mem | Place::Both) | None => 0,
                Some(Place::Host) => 1,
                Some(Place::Const(false)) => 2,
                Some(Place::Const(true)) => 3,
            };
            word << 2 | bits
        })
    }

    #[test]
    fn a_place_is_known_and_no_other_byte_is() {
        let mut valid = Vec::new();
        for place in PLACES {
            assert_eq!(Loc::at(place).known(), Some(place));
            assert_eq!(Loc::at(place).place(), place);
            valid.push(Loc::at(place).0);
        }
        assert_eq!(Loc::default(), Loc::at(Place::Mem));
        assert_eq!(Loc::HOST, Loc::at(Place::Host));
        assert_eq!(Loc::DROPPED.known(), None);
        for byte in (0..=u8::MAX).filter(|byte| !valid.contains(byte)) {
            assert_eq!(Loc(byte).known(), None, "byte {byte}");
        }
    }

    #[test]
    fn places_give_and_set_one_flag() {
        each_four(|four, places| {
            assert_eq!(places.each(), four.map(loc));
            for i in 0..4 {
                assert_eq!(places.flag(i), loc(four[i]), "{four:?} flag {i}");
                // The next flag's place: over all fours, a flag at each place is set to each place.
                let (mut set, mut want) = (places, four);
                set.set(i, places.flag((i + 1) % 4));
                want[i] = four[(i + 1) % 4];
                assert_eq!(set.each(), want.map(loc), "{four:?} flag {i}");
            }
        });
    }

    #[test]
    fn the_word_holds_two_bits_for_each_flag() {
        each_four(|four, places| assert_eq!(places.word(), word_of(four), "{four:?}"));
    }

    #[test]
    fn the_tracker_s_word_holds_the_places_and_whether_cf_is_inverted() {
        each_four(|four, loc| {
            for (inverted, bit) in [(false, 0), (true, 0x100)] {
                let word = word_of(four) | bit;
                assert_eq!(Tracker { loc, inverted }.word(), word, "{four:?}");
            }
        });
    }

    #[test]
    fn forgetting_eflags_drops_what_is_only_there() {
        each_four(|four, mut places| {
            places.forget_host();
            let want = four.map(|place| match place {
                Some(Place::Mem | Place::Both) => Some(Place::Mem),
                Some(Place::Const(value)) => Some(Place::Const(value)),
                Some(Place::Host) | None => None,
            });
            assert_eq!(places, Places::new(want.map(loc)), "{four:?}");
        });
    }

    #[test]
    fn dropped_if_one_flag_is() {
        each_four(|four, places| {
            assert_eq!(places.dropped(), four.contains(&None), "{four:?}");
        });
    }

    #[test]
    fn all_stored_if_each_flag_is_in_its_word() {
        each_four(|four, places| {
            let want = four
                .iter()
                .all(|place| matches!(place, Some(Place::Mem | Place::Both)));
            assert_eq!(places.all_stored(), want, "{four:?}");
        });
    }
}
