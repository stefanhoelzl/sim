//! `#[survives(kind, ..)]` on an input (model.md "Reset"): the port table lists the kinds the input keeps its
//! delivered value across, by their index in `ResetKind::ALL`, for the reset to leave it joined.

/// A keeper: an input that survives the backup reset, a group that survives both, and one that survives none.
#[sim_regs_macro::model]
pub mod keeper {
    use sim_periph::{Each, Level, Polled, PortNumber, Sampled, State};
    use sim_regs_macro::ResetKind;

    /// The keeper's reset kinds.
    #[derive(ResetKind)]
    pub enum Reset {
        /// The system reset.
        System,
        /// The backup domain reset.
        Backup,
    }

    /// A line of the keeper.
    pub type Line = PortNumber<0, 1>;

    /// The keeper's description.
    pub struct Keeper {}

    struct Model {
        #[survives(Backup)]
        pub trg: Sampled<Level>,
        #[survives(System, Backup)]
        pub lines: Each<Line, Polled<bool>>,
        pub go: Sampled<u8>,
        #[survives(System)]
        kept: State<u8>,
    }
}

use sim_periph::model::ModelDef;

#[test]
fn an_input_lists_the_reset_kinds_it_survives() {
    let survives: Vec<(&str, &[usize])> =
        <<keeper::Keeper as sim_periph::model::Description>::Model as ModelDef>::PORTS
            .inputs
            .iter()
            .map(|i| (i.name, i.survives))
            .collect();
    assert_eq!(
        survives,
        [("trg", &[1][..]), ("lines", &[0, 1]), ("go", &[])],
        "Backup is kind 1, System kind 0"
    );
}
