//! Slow-path `info` words (opaque to the runtime): access size and kind or helper id, plus the cost of the
//! instructions from the current one to the block end (to compute the exact access time).

use sim_ir::HelperId;
use sim_types::{AccessKind, Size};

/// Bit of the unprivileged flag, above the size (bits 0..2) and the kind (bits 2..4).
const UNPRIVILEGED: u64 = 1 << 4;
/// Bit of a constant-address access whose plan decided whether the register image serves it (generated code tested
/// the kind byte already, or there is no image word): the slow path does not test the image again.
pub(crate) const IMAGE_DECIDED: u64 = 1 << 5;

/// Whether the slow path leaves the image out ([`IMAGE_DECIDED`]).
pub(crate) const fn image_decided(info: u64) -> bool {
    info & IMAGE_DECIDED != 0
}

pub(crate) fn access(size: Size, kind: AccessKind, unprivileged: bool, rest: u64) -> u64 {
    let s = match size {
        Size::Byte => 0,
        Size::Half => 1,
        Size::Word => 2,
    };
    let k = match kind {
        AccessKind::Data => 0,
        AccessKind::Stack => 1,
        AccessKind::VectorFetch => 2,
        AccessKind::Fetch => 3,
    };
    let u = if unprivileged { UNPRIVILEGED } else { 0 };
    s | k << 2 | u | rest.min(u64::from(u32::MAX)) << 32
}

pub(crate) fn helper(id: HelperId, rest: u64) -> u64 {
    u64::from(id.0) << 16 | rest.min(u64::from(u32::MAX)) << 32
}

pub(crate) const fn size(info: u64) -> Size {
    match info & 3 {
        0 => Size::Byte,
        1 => Size::Half,
        _ => Size::Word,
    }
}

pub(crate) const fn kind(info: u64) -> AccessKind {
    match (info >> 2) & 3 {
        0 => AccessKind::Data,
        1 => AccessKind::Stack,
        2 => AccessKind::VectorFetch,
        _ => AccessKind::Fetch,
    }
}

pub(crate) const fn unprivileged(info: u64) -> bool {
    info & UNPRIVILEGED != 0
}

#[expect(clippy::cast_possible_truncation, reason = "16-bit field")]
pub(crate) const fn helper_id(info: u64) -> HelperId {
    HelperId((info >> 16) as u16)
}

pub(crate) const fn rest(info: u64) -> u64 {
    info >> 32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_access_word_keeps_size_kind_privilege_and_rest() {
        let kinds = [
            AccessKind::Data,
            AccessKind::Fetch,
            AccessKind::Stack,
            AccessKind::VectorFetch,
        ];
        let sizes = [Size::Byte, Size::Half, Size::Word];
        let all = sizes
            .into_iter()
            .flat_map(|s| kinds.map(|k| (s, k)))
            .flat_map(|(s, k)| [(s, k, false), (s, k, true)]);
        for (s, k, u) in all {
            let info = access(s, k, u, 7);
            assert_eq!(
                (size(info), kind(info), unprivileged(info), rest(info)),
                (s, k, u, 7)
            );
            assert!(!image_decided(info));
            let decided = info | IMAGE_DECIDED;
            assert!(image_decided(decided));
            assert_eq!(
                (size(decided), kind(decided), unprivileged(decided)),
                (s, k, u)
            );
        }
    }
}
