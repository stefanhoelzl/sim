// A generic element lists its capabilities: the listed ones are on (their traits may need bounds on the type
// parameters, the impl requires them), an implemented but unlisted capability stays off.
use sim_periph::__private::{Caps, Element};
use sim_periph::element::{Cacheable, Delay, Guard, Req, Reshape, Shape, Timing, Until, Verdict};
use sim_regs_macro::Element;

#[derive(Debug, Element)]
#[element(guard, timing)]
struct Window<T: Copy>
where
    T: Default,
{
    state: T,
}

impl<T: Copy + Default> Guard for Window<T> {
    fn check(&self, _req: &Req) -> Cacheable<Verdict> {
        Cacheable { value: Verdict::Pass, until: Until::Forever, within: None }
    }
}

impl<T: Copy + Default + Into<u64>> Timing for Window<T> {
    fn delay(&self, _req: &Req) -> Cacheable<Delay> {
        let ps = self.state.into();
        Cacheable { value: Delay::Total(sim_periph::SimDuration::from_ps(ps)), until: Until::Change, within: None }
    }
}

impl<T: Copy + Default> Shape for Window<T> {
    fn shape(&self, _req: &Req) -> Cacheable<Reshape> {
        Cacheable { value: Reshape::Same, until: Until::Forever, within: None }
    }
}

const _: () = assert!(matches!(
    <Window<u32> as Element>::CAPS,
    Caps { guard: true, timing: true, shape: false, translate: false, reconcile: false, target: false, observe: false }
));

fn main() {
    let w = Window { state: 3_u32 };
    let _ = w.state;
}
