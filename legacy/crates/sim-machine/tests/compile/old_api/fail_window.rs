// A profile covers the whole run from build: no window to start or stop.
fn window(m: &mut sim_machine::Machine) {
    m.profiler().start();
    m.profiler().stop();
}

fn main() {
    let _ = window;
}
