//! Model code that moves elements past their cells: the model crates' clippy.toml refuses `mem::swap` of two cells,
//! a sort, and a reverse, whatever the values are.

/// The two stacks, swapped.
pub fn swap_stacks(selected: &mut u32, inactive: &mut u32) {
    std::mem::swap(selected, inactive);
}

/// The FIFO, ordered by priority.
pub fn order(fifo: &mut [u32; 4]) {
    fifo.sort_by(|a, b| b.cmp(a));
}

/// The FIFO, turned around.
pub fn turn(fifo: &mut [u32; 4]) {
    fifo.reverse();
}
