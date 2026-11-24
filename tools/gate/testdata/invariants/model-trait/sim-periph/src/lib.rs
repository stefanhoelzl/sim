//! A stand-in for the model API: the path `sim_periph::model::ModelDef::reset_cells` that the model crates'
//! clippy.toml bans.

/// The model trait.
pub mod model {
    /// What the framework calls on a model.
    pub trait ModelDef {
        /// The kinds of reset.
        type Reset;

        /// Resets the model's cells.
        fn reset_cells(&mut self, kind: Self::Reset);
    }
}
