//! `#[derive(ModelWarning)]` converts each variant of a fieldless enum into `Warning::Model` with the enum's and the
//! variant's names, so `fx.warn` takes the enum as well as a `Warning`, in an action and in a view that warns.

use sim_periph::Warning;
use sim_regs_macro::ModelWarning;

#[derive(Clone, Copy, ModelWarning)]
enum UsartWarning {
    BrrWhileEnabled,
    TdrWhileFull = 3,
}

#[derive(ModelWarning)]
enum Silent {}

fn main() {
    assert_eq!(
        [
            Warning::from(UsartWarning::BrrWhileEnabled),
            Warning::from(UsartWarning::TdrWhileFull),
        ],
        [
            Warning::Model { model: "UsartWarning", name: "BrrWhileEnabled" },
            Warning::Model { model: "UsartWarning", name: "TdrWhileFull" },
        ]
    );
    let _: fn(Silent) -> Warning = Warning::from;
}
