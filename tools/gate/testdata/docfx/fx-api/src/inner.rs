/// A register block.
#[derive(Debug)]
pub struct S;

impl S {
    /// The value of the block.
    #[must_use]
    pub fn m(&self) -> u32 {
        1
    }
}
