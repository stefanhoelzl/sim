// The machine's always-on counters went: its recorder counts (`Machine::profiler().counts()`).
fn read(m: &sim_machine::Machine) {
    let _ = m.counters();
    let _ = m.jit_stats();
    let _ = m.cache_counters();
}

fn main() {
    let _ = read;
}
