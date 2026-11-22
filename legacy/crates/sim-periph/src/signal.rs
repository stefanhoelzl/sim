//! A change a model's value output lists for the commit phase of the instant ([`crate::Instance::changes`]): the
//! port whose value changed since its last commit; the owner hands the committed value to the port's wires.

/// One changed value output, by its flat output port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    port: usize,
}

impl Signal {
    /// The change of output `port`.
    pub(crate) const fn new(port: usize) -> Self {
        Self { port }
    }

    /// The flat output port.
    #[must_use]
    pub const fn port(self) -> usize {
        self.port
    }
}
