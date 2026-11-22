//! The register access model (specs/architecture/register-dsl.md "Access semantics"): the static read
//! classification of a register.

/// Where the value of a bus read comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadValue {
    /// Storage through the field modes; a direct load when the descriptor is `plain` and nothing handles it.
    Plain,
    /// The register's `#[read]` method.
    Method,
}

/// How a bus read of a register is served, fixed at compile time by its `#[read]` method and its field modes
/// (`RegDesc::storage_read_class`, or the read method's class).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadClass {
    /// The value source.
    pub value: ReadValue,
    /// The read can change the model: a `#[read]` method taking `&mut self`, or storage read actions
    /// (`rc`/`rs` bits), also behind a `&self` method. A read that cannot is pure: the framework skips the
    /// reconciliation after it (the model is as before).
    pub mutates: bool,
}
