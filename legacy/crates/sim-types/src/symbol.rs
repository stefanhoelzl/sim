//! A function of the firmware, as the profiler names guest code (profiling.md "Function symbols").

/// A function symbol: its name and the guest address range it covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The function's name.
    pub name: String,
    /// The address of the function. On Arm bit 0 of a Thumb function's address is set (AAELF32); it is not part of
    /// the location.
    pub addr: u32,
    /// The size in bytes; 0 if unknown (the function then reaches up to the next symbol).
    pub size: u32,
}
