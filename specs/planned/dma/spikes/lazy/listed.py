import pathlib
def sub(path, pairs):
    p=pathlib.Path(path); s=p.read_text()
    for a,b in pairs:
        assert s.count(a)>=1,(path,a[:90]); s=s.replace(a,b,1)
    p.write_text(s)
sub('crates/sim-model-bench/src/machine.rs',[
("Counted, Master, Model,","Counted, Interceptor, Master, Model,"),
("    const COUNTS: &'static [Counted<Self>] = &COUNTS;\n}\n\nimpl CortexMChip for BenchMachine","    const COUNTS: &'static [Counted<Self>] = &COUNTS;\n    const INTERCEPTORS: &'static [Interceptor<Self>] = &[Interceptor { target: DMA_BASE, catch_up: |_, _, _| {} }];\n}\n\nimpl CortexMChip for BenchMachine")])
sub('crates/sim-engine/src/native.rs',[("let map = if map & C::INTERCEPTORS.is_empty() {","let map = if map {")])
