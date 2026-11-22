//! A write method takes its write request, which brings the written value, and no value parameter (`CR.EN`; a
//! register's write method with a value is `bus_tests.rs` `malformed_methods_are_refused`).

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    struct Model {}

    impl Model {
        #[write(CR.EN)]
        fn en(&mut self, en: bool) {
            *self.cr.en = en;
        }
    }
}

fn main() {}
