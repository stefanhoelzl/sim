//! A crate that skips the drop of a guard: the workspace's lints refuse `mem::forget` (of it, and of a value
//! without a drop), `ManuallyDrop::new`, and `Box::leak`.

/// A guard that writes its cell when it drops, like a register's `RegMut`.
pub struct Guard<'a>(pub &'a mut u32);

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        *self.0 += 1;
    }
}

/// A guard forgotten: its cell is never written.
pub fn forget(cell: &mut u32) {
    std::mem::forget(Guard(cell));
}

/// A guard kept from dropping: its cell is never written.
pub fn keep(cell: &mut u32) {
    let _ = std::mem::ManuallyDrop::new(Guard(cell));
}

/// A value without a drop forgotten: `mem::forget` is refused whatever it forgets.
pub fn forget_plain(cell: u32) {
    std::mem::forget(cell);
}

/// A guard leaked: its drop never runs.
pub fn leak(cell: &mut u32) -> &mut Guard<'_> {
    Box::leak(Box::new(Guard(cell)))
}
