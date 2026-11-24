//! A method of the model trait called through a generic bound: the model crates' clippy.toml refuses it.

/// Resets the cells of any model.
pub fn forge<M: sim_periph::model::ModelDef>(m: &mut M, kind: M::Reset) {
    m.reset_cells(kind);
}
