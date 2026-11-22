//! The handle of a `#[continuous]` method is for actions only (`&mut self`), like the `DerefMut` of a cell: a
//! `&self` method, such as a view or another `#[continuous]` method, can't load the counter.

#[sim_regs_macro::model]
mod tim {
    use sim_periph::time::{Clock, Counter};

    pub struct Tim {}

    struct Model {}

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(Clock::root())
        }

        fn view(&self) -> bool {
            self.cnt_mut().load(0);
            true
        }
    }
}

fn main() {}
