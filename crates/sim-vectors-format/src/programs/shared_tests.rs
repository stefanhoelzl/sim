//! The hash's text of a program that includes `accesses.inc` or `fp.inc`.

use super::*;

/// The read of a shared file whose text is `text`, whatever its name.
fn read(text: &'static [u8]) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |_| Ok(text.to_vec())
}

/// That file's text joins a program that includes it, and isn't read for one that doesn't.
#[test]
fn a_program_that_includes_the_accesses_has_their_text_in_its_hash() {
    let with = b"    .include \"accesses.inc\"\n".to_vec();
    let one = with_shared(with.clone(), read(b"a")).expect("the file is read");
    let other = with_shared(with.clone(), read(b"b")).expect("the file is read");
    assert_ne!(hash(&one, b"", b""), hash(&other, b"", b""));
    let spaced = b"    .include\t  \"accesses.inc\"\n".to_vec();
    let joined = with_shared(spaced.clone(), read(b"a")).expect("the file is read");
    assert_eq!(joined, [&spaced[..], b"\0a"].concat());
    let missing = |name: &str| Err(format!("{name} missing"));
    let refused = Err("accesses.inc missing".to_owned());
    assert_eq!(with_shared(with, missing), refused);
    let without = b"    .include \"common.inc\"\n".to_vec();
    assert_eq!(with_shared(without.clone(), missing), Ok(without));
}

/// `fp.inc` joins a program, and `accesses.inc`, which it includes, joins behind it: a change of either changes the
/// hash.
#[test]
fn a_program_that_includes_fp_has_both_texts_in_its_hash() {
    let program = b".include \"fp.inc\"\n".to_vec();
    let files = |fp: &'static str, accesses: &'static str| {
        move |name: &str| match name {
            "fp.inc" => Ok(format!(".include \"accesses.inc\"\n{fp}").into_bytes()),
            "accesses.inc" => Ok(accesses.as_bytes().to_vec()),
            _ => Err(name.to_owned()),
        }
    };
    let joined = |fp, accesses| with_shared(program.clone(), files(fp, accesses));
    let text = b".include \"fp.inc\"\n\0.include \"accesses.inc\"\nf\0a".to_vec();
    assert_eq!(joined("f", "a"), Ok(text));
    let hashes = [("f", "a"), ("g", "a"), ("f", "b")]
        .map(|(fp, accesses)| hash(&joined(fp, accesses).expect("both are read"), b"", b""));
    assert_eq!(BTreeSet::from(hashes).len(), 3);
}
