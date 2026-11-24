//! A `#[model]` module whose actions move elements past their cells: the model crates' clippy.toml refuses
//! `mem::swap` of two cells, a sort, and a reverse.

#[sim_regs_macro::model]
mod stacks {
    use sim_periph::State;

    /// The description.
    pub struct Stacks {}

    struct Model {
        selected: State<u32>,
        inactive: State<u32>,
        fifo: State<[u32; 4]>,
    }

    impl Model {
        /// The two stacks, swapped.
        fn swap_stacks(&mut self) {
            std::mem::swap(&mut *self.selected, &mut *self.inactive);
        }

        /// The FIFO, ordered by priority.
        fn order(&mut self) {
            self.fifo.sort_by(|a, b| b.cmp(a));
        }

        /// The FIFO, turned around.
        fn turn(&mut self) {
            self.fifo.reverse();
        }
    }
}
