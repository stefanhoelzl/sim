# Feature 7: the firmware's property tests as deterministic cases

Status: in planning; the human chose a feature of its own (2026-12-03). Milestone: [fast-tests](README.md). Before
feature 6, which removes the props class from both workspaces.

## Goal
The driver-module firmware workspace (hardware/fw) runs random `proptest` tests in its props class:
- fw-core tests/props: `the_speed_check_accepts_exactly_what_the_driver_accepts` (i2c_speed.rs, speed 1..2 000 000),
  `the_pin_ops_follow_the_model_of_holdings_and_windows` (pins.rs, 1 to 19 ops), `the_serial_number_is_the_chip_id_in_
  16_uppercase_hex_digits` (serial.rs, any u64), `a_stream_runs_exactly_when_the_table_its_alignment_and_its_bounds_
  allow_it` (streams.rs), and bridge.rs;
- fw-protocol tests/props: `an_encoded_request_decodes_to_itself_within_the_limits`, `a_cut_request_never_decodes`
  (request.rs), `a_written_response_decodes_to_its_results`, `every_result_fits_the_worst_case_of_an_op_that_may_get_it`
  (response.rs), from the generators of arb.rs.

Done when each is a set of deterministic unit tests that check the same rule over the input space's edges and a
covering of its choices, each test under 100 ms of CPU (feature 6's rule); `proptest` is gone from the workspace (its
Cargo.toml, both crates, Cargo.lock); the props binaries and the workspace's `props` nextest profile go; and
`./x gate` passes.

## The change
- **Spike first:** for each property the author lists its rule, its input space (the strategy's choices and ranges),
  and the deterministic cases that cover it: every edge of a range (where the rule changes, for example each speed
  where the driver's acceptance flips, found from the driver's formula, not by search), every value of a small
  choice, and for the rest a covering of pairs of choices with the values from a seeded hash, as feature 3 does. The
  firmware workspace can't use `sim-vectors`' design (another workspace); the author proposes the smallest way: an
  explicit table of cases where the space is small, a pair covering written for the workspace where it isn't. The
  author reports the proposal with case counts and stops before building.
- Then: one test per rule and choice (`test_each!` is in the root workspace too; the firmware workspace gets the same
  pattern, or a plain list of `#[test]` functions where the choices are few); the props binaries' code moves into
  each crate's unit tests; every shrunk failure in a proptest-regressions file, if any, becomes a named case.

## Public API
None: tests.

## Tests that decide "done"
- Each property's cases, under 100 ms of CPU each, measured with feature 6's wrapper as the spike measured the root
  workspace.
- Mutation checks, each failing a new test: the speed check off by one at an edge; a pin op that releases one pin too
  many; a request decoder that accepts a cut frame; a serial number in lowercase.
- `./x gate`.
