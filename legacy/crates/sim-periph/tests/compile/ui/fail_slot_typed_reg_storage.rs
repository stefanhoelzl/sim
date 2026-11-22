// A register block's storage has its word count and image pages only: its slots and fields are the block's shape
// (`StorageShape`), which each accessor takes from the block it is given.
struct Slots;

fn main() {
    let _: Option<sim_periph::regs::RegStorage<1, 1, Slots>> = None;
}
