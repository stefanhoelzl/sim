//! The hash's text of a program that includes `accesses.inc`.

use super::*;

/// That file's text joins a program that includes it, and isn't read for one that doesn't.
#[test]
fn a_program_that_includes_the_accesses_has_their_text_in_its_hash() {
    let with = b"    .include \"accesses.inc\"\n".to_vec();
    let read = |text: &'static [u8]| move || Ok::<_, String>(text.to_vec());
    let one = with_accesses(with.clone(), read(b"a")).expect("the file is read");
    let other = with_accesses(with.clone(), read(b"b")).expect("the file is read");
    assert_ne!(hash(&one, b"", b""), hash(&other, b"", b""));
    let spaced = b"    .include\t  \"accesses.inc\"\n".to_vec();
    let joined = with_accesses(spaced.clone(), read(b"a")).expect("the file is read");
    assert_eq!(joined, [&spaced[..], b"\0a"].concat());
    let missing = || Err("missing".to_owned());
    assert_eq!(with_accesses(with, missing), Err("missing".to_owned()));
    let without = b"    .include \"common.inc\"\n".to_vec();
    assert_eq!(with_accesses(without.clone(), missing), Ok(without));
}
