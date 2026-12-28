import sys
p=sys.argv[1]+"/crates/sim-model-cortex-m/src/lib.rs"
s=open(p).read()
a="""            let progress = self.translator.run(&mut self.core, &mut self.bus, budget);
"""
assert a in s
s=s.replace(a,"""            let budget = match std::env::var("RD_BIG").ok().and_then(|v| v.parse::<u64>().ok()) {
                Some(big) if self.bus.bus().is_watched() || big & 1 == 0 => Budget { cycles: sim::time::CycleCount::new(big), ..budget },
                _ => budget,
            };
"""+a)
open(p,"w").write(s)
p=sys.argv[1]+"/crates/sim-model-bench/examples/rd.rs"
s=open(p).read()
s=s.replace("        _ => {}\n","""        "big" => { let mut c = start(40, RAM + 0x4000); c.extend(std::iter::repeat_n(0xBF00, 5)); c.extend([0x9900, 0xE7FF, 0xBF00, 0xBE00, 0xE7FE]);
            let mut m = machine(&c, &[0xE7FE], RAM + 0x2000); m.run_until(end); println!("cycles {} stop {}", m.cycles().get(), m.stop().is_some()); },
        _ => {}\n""")
open(p,"w").write(s)
