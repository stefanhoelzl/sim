// A register storage takes its block by the block's shape of the storage's word count (`StorageShape<N>`): a
// block whose tables have another length doesn't reach a storage of `N` words.
struct Two;

impl sim_periph::__private::StorageShape<2> for Two {
    const REGISTERS: [usize; 2] = [0, 1];
    const SLOTS: [u32; 2] = [0, 1];
    const FIELDS: [u32; 2] = [1; 2];
}

fn main() {
    let _ = sim_periph::regs::RegStorage::<3, 1>::new::<Two>(&[0; 3]);
}
