//! The FP part of a batch, where its mode word has [`FP`]: a table of each record's FP state at [`map::FP`], which the
//! runner loads before the case, and behind each completed run's and each exception's record one of the FP registers it
//! left, [`write_fp`]. A batch without it is the integer cases', with nothing of the FPU.

use super::{Full, Out, Status, map, record_header};
use sim_vectors_format::{FPDSCR_BITS, Fp, FpEnd};

/// An option of the mode word: each record has an FP part.
pub const FP: u32 = 1 << 10;

/// The words of a record's FP part: S0 to S31, FPSCR, and one of FPDSCR's bits, CP10, and FPCA.
pub const FP_WORDS: usize = 34;

/// Its bytes.
const FP_BYTES: u32 = 136;

/// The most records of a batch with FP parts, whose outcomes fit theirs.
///
/// A store of S0 to S31 changes 128 bytes, a word each, beside 20 values, the 4 other words of a completed run's record,
/// and the 37 of its FP registers'.
pub const FP_MAX_INPUTS: usize = 160;

/// The bit of FPCA above CP10's two in a part's last word.
const FPCA_AT: u32 = 2;

/// The words of `fp`.
#[must_use]
pub fn fp_words(fp: &Fp) -> [u32; FP_WORDS] {
    // #[gamma::skip(literal.int_increment, reason = "the lines below write every one")]
    let mut w = [0; FP_WORDS];
    w[..32].copy_from_slice(&fp.s);
    w[32] = fp.fpscr;
    w[33] = fp.fpdscr & FPDSCR_BITS | fp.fpca << FPCA_AT | fp.cp10;
    w
}

/// The FP state of the words `w`.
#[must_use]
pub fn fp_of(w: &[u32; FP_WORDS]) -> Fp {
    // #[gamma::skip(literal.int_increment, reason = "the copy writes every one")]
    let mut s = [0; 32];
    s.copy_from_slice(&w[..32]);
    Fp {
        s,
        fpscr: w[32],
        fpdscr: w[33] & FPDSCR_BITS,
        cp10: w[33] & 0b11,
        fpca: w[33] >> FPCA_AT & 1,
    }
}

/// Where the FP part of the record `i` lies.
#[must_use]
pub const fn fp_at(i: u32) -> u32 {
    map::FP + FP_BYTES * i
}

/// The FP registers `end` in the order of their record's mask: S0 to S31, FPSCR, and FPCA.
fn registers(end: &FpEnd) -> impl Iterator<Item = u32> {
    end.s.into_iter().chain([end.fpscr, end.fpca])
}

/// Appends the record of the FP registers `after` the run `index`, which began with `before`: the header, the mask of
/// those that changed in two words, and them.
///
/// # Errors
/// [`Full`] where `out` has no room.
pub fn write_fp(out: &mut Out<'_>, index: u32, before: &FpEnd, after: &FpEnd) -> Result<(), Full> {
    out.push(record_header(Status::Fp, 0, index))?;
    let changed = || {
        let each = registers(after).zip(registers(before)).enumerate();
        each.filter(|(_, (now, was))| now != was)
    };
    let mask = changed().fold(0u64, |mask, (n, _)| mask | 1 << n);
    out.push((mask & 0xFFFF_FFFF) as u32)?;
    out.push((mask >> 32) as u32)?;
    for (_, (now, _)) in changed() {
        out.push(now)?;
    }
    Ok(())
}

/// The FP registers after a run that began with `before`, by the `mask` and the `values` of its record; none where the
/// values are fewer than the mask names.
#[must_use]
pub fn fp_end(before: &FpEnd, mask: [u32; 2], values: &[u32]) -> Option<FpEnd> {
    let mut end = *before;
    let mut values = values.iter();
    let FpEnd { s, fpscr, fpca } = &mut end;
    for (n, register) in s.iter_mut().chain([fpscr, fpca]).enumerate() {
        if mask[n / 32] >> (n % 32) & 1 == 1 {
            *register = *values.next()?;
        }
    }
    Some(end)
}
