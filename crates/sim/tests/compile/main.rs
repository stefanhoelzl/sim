//! Compile tests of sim (specs/architecture/testing.md "Concepts"): one binary, the test target `compile`, which
//! `cargo test` runs only by name. Expected compiler output lives in `tests/compile/fail/*.stderr`; regenerate after
//! an intended change with `TRYBUILD=overwrite`.

/// A point plus a point and an instant plus a cycle count don't compile. A description (`desc_*`): a missing
/// struct field, a 31-bit pattern, parameters that differ from the fields, a field whose first part has no type or
/// whose later part has one, a parameter of another type than its field's, a field type that isn't a `Field` of the
/// ISA, and an `Imm<N>` of another width than its field's don't compile. The encoder's forms that change the host
/// flags (`enc_*`) don't compile outside a scope that may change them. A block's call of a function of another state
/// than its architecture's, and one that names no architecture (`call_state_*`), don't compile. A chip's description
/// (`chip_*`) of more than 512 targets, or whose windows are out of order or overlap, doesn't compile once a bus reads
/// it; one of 512 builds.
/// Nor does one whose window's base, model's `SIZE`, or `BACKED` isn't a multiple of 4, whose `BACKED` is past its
/// `SIZE`, whose ranges are out of order, overlap, are empty, end past the `SIZE`, or start or end off a multiple of 4,
/// or that has a byte past `BACKED` in no range, between two ranges or after the last. The case that passes makes
/// trybuild build every case, not only check it, so that the errors that come at
/// monomorphization show. No crate outside the architecture's reads, writes, or makes a field of its state (`state_*`):
/// the fields are its crate's, but behind the `testing` seam, which this crate's tests don't enable. A connection
/// (`connection*`, `line_past_the_outputs`, `too_many_connections`) of a line past its producer's outputs doesn't
/// compile, nor, once a bus reads the chip, does one whose producer or consumer names no target's base or no model, a
/// list whose producers are out of order, or one of more than `MAX_CONNECTIONS` connections; nor do more outputs than
/// marks (`more_outputs_than_marks`, `more_pins_than_marks`), a pad's output into a `Digital` input
/// (`pad_output_into_a_digital_input`), a line past the producer's lines of the consumer's kind (`line_past_its_kind`),
/// or a pad past its net's (`pad_past_the_net`). Nor does a chip's list of models (`model*`, `too_many_models`) with a
/// base that no target has, a model at no base, two models of one target or one name, or more than `MAX_TARGETS` models
/// (specs/architecture/agenda.md, "Decisions"). Nor does a board (`board*`, `models_of_one_name`) whose models or
/// connections are too many with its chip's, with a model of its chip's name, or with a model at a target.
/// One of the most models and connections, whose names differ in a few bytes, builds. Nor does a chip's list of counts
/// (`count*`) with a target that is no target's base, or with two counts of one target (specs/architecture/signals.md,
/// "Decisions"). A delivery that a quick access left (`undelivered*`) can't be handed to the bus twice, nor made by hand
/// (specs/architecture/route.md, `rare-from-scratch`). A master doesn't describe the transfers of 65 channels
/// (`transfers_of_65_channels`; specs/architecture/interceptors.md, "Lazy transfers").
#[test]
fn compile_rules() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/pass/*.rs");
    t.compile_fail("tests/compile/fail/*.rs");
}
