//! A model module with parameters, cells, reset kinds, and register fields compiles.

#[path = "support/mod.rs"]
mod support;

use sim_regs_macro::model;

#[model(regs = demo_regs)]
mod demo {
    use sim_periph::State;
    use sim_regs_macro::ResetKind;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        Present,
        Absent,
    }

    #[derive(ResetKind)]
    pub enum Reset {
        System,
        Backup,
    }

    pub struct Demo {
        fast: Feature,
        #[default(3)]
        depth: u8,
    }

    struct Model {
        #[default(*self.depth)]
        level: State<u8>,
        #[survives(System)]
        kept: State<u32>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level >= 3 && *self.cr.en
        }

        #[write(CR.DIV)]
        fn div(&mut self, req: sim_periph::FieldWrite<DemoCr, u8>) {
            if *self.fast == Feature::Present {
                *self.cr.div = req.written();
            }
        }

        fn work(&mut self, c: usize, n: usize) -> bool {
            *self.cr.en = true;
            *self.cr.mode = CrMode::C;
            *self.kept += u32::from(*self.cr.div);
            *self.sr.tc = false;
            *self.sr.err = true;
            *self.ch[c].on = !*self.lines.l[n];
            self.reset(Reset::Backup);
            self.sr().full()
        }
    }
}

fn main() {
    let d = demo::Demo::builder().fast(demo::Feature::Present).depth(4).build();
    let _ = demo::Demo::builder().depth(1).fast(demo::Feature::Absent).build();
    let _ = format!("{d:?}");
}
