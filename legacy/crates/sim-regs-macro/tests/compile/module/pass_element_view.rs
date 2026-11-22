//! A view of one element of a register array binds as ports.md shows it: `let (sr, cr) = (&self.cxsr[c],
//! &self.cxcr[c]);` keeps both views by temporary lifetime extension, and `*sr.tcf` reads a field.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    struct Model {}

    impl Model {
        fn ready(&self, c: usize) -> bool {
            let (sr, cr) = (&self.ch[c], &self.ch[(c + 1) % 4]);
            *sr.on && !*cr.busy
        }

        fn any(&mut self) -> bool {
            *self.ch[0].on = true;
            self.ready(0)
        }
    }
}

fn main() {}
