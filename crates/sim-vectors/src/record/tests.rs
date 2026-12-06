use super::*;
use crate::cases::Class;
use crate::format::Exception;
use crate::inputs::inputs;
use crate::toy::Toy;

static GO_ON: AtomicBool = AtomicBool::new(false);

/// The inputs of `slug`.
fn of(slug: &str) -> InputFile {
    inputs(Class::find(slug).unwrap())
}

/// The mask probe: a case that completes with PRIMASK and FAULTMASK 0 runs again with its own where they aren't both
/// 0, the second outcome with them; one with both 0 runs once.
#[test]
fn a_case_that_completes_runs_again_with_its_masks() {
    let inputs = of("cmp-register");
    let mut toy = Toy::new("a");
    let results = record(&inputs, &mut toy, &GO_ON).unwrap();
    assert_eq!(
        (results.class.as_str(), results.oracle.as_str()),
        ("CMP (register)", "a")
    );
    let mut seen = [false; 2];
    for (input, r) in inputs.inputs.iter().zip(&results.results) {
        assert_eq!(r.id, input.id());
        let Outcome::Final(plain) = &r.plain else {
            panic!("a completion")
        };
        assert_eq!((plain.primask, plain.faultmask), (0, 0));
        match &r.masked {
            Some(Outcome::Final(masked)) => {
                assert_eq!((masked.primask, masked.faultmask), input.masks());
                seen[0] = true;
            }
            None => {
                assert_eq!(input.masks(), (0, 0), "{}", r.id);
                seen[1] = true;
            }
            Some(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(seen, [true, true]);
}

/// The mask probe: a case that faults with both masks 0 doesn't run with its own, which would lock the core up.
#[test]
fn a_case_that_faults_runs_once() {
    let inputs = of("cmp-register");
    let mut toy = Toy::new("a");
    toy.raises = Some(Exception::UndefInstr);
    let results = record(&inputs, &mut toy, &GO_ON).unwrap();
    assert!(inputs.inputs.iter().any(|i| i.masks() != (0, 0)));
    for r in &results.results {
        assert_eq!(r.plain, Outcome::Exception(Exception::UndefInstr));
        assert_eq!(r.masked, None);
    }
}

/// The accesses are the first run's; an oracle without a trace has none.
#[test]
fn the_accesses_are_the_first_runs() {
    let inputs = of("ldr-immediate");
    let mut toy = Toy::new("a");
    toy.read_at = Some(crate::oracle::layout::DATA + 0x40);
    let results = record(&inputs, &mut toy, &GO_ON).unwrap();
    assert!(results.results.iter().all(|r| r.accesses.len() == 1));
    assert_eq!(
        results.results[0].accesses[0].addr,
        crate::oracle::layout::DATA + 0x40
    );
}

/// A failure of the oracle names the case; a stopped run ends at its next case.
#[test]
fn a_failure_names_its_case_and_a_stop_ends_the_run() {
    let inputs = of("clrex");
    let mut toy = Toy::new("a");
    toy.fail_at = 3;
    let failed = record(&inputs, &mut toy, &GO_ON).unwrap_err();
    // Two steps a case where the masks aren't both 0, one else: the third step's case.
    let mut steps = 0;
    let third = inputs.inputs.iter().find(|i| {
        steps += if i.masks() == (0, 0) { 1 } else { 2 };
        steps >= 3
    });
    let id = third.unwrap().id();
    assert_eq!(failed, OracleError::Engine(format!("{id}: injected")));
    let stop = AtomicBool::new(true);
    let stopped = record(&inputs, &mut Toy::new("a"), &stop);
    assert_eq!(stopped, Err(OracleError::Stopped));
}
