// A cell has no `Default` (model.md "Cells"): a cell gets its value from its constructor.
fn main() {
    let _: sim_periph::State<u8> = Default::default();
}
