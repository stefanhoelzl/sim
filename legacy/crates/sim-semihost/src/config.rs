//! Values the host reports that do not come from the guest: heap layout, command line, time base.

use std::num::NonZeroU32;

use sim_types::Addr;

/// The four `SYS_HEAPINFO` fields ([SEMIHOST] `SYS_HEAPINFO (0x16)`). Zero means "unknown": newlib and
/// Arm's C library then fall back to their linker symbols.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HeapInfo {
    /// Lowest heap address.
    pub heap_base: Addr,
    /// Heap limit.
    pub heap_limit: Addr,
    /// Initial stack pointer (top of the stack).
    pub stack_base: Addr,
    /// Stack limit (lowest stack address).
    pub stack_limit: Addr,
}

/// Configuration of a [`crate::Semihost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Reported by `SYS_HEAPINFO`.
    pub heap: HeapInfo,
    /// Reported by `SYS_GET_CMDLINE` (without terminator).
    pub cmdline: Vec<u8>,
    /// `SYS_TIME` at simulated time zero, in seconds since 1970-01-01 (fixed, never the host clock).
    pub epoch_seconds: u32,
    /// Tick rate of `SYS_ELAPSED`, reported by `SYS_TICKFREQ`.
    pub tick_hz: NonZeroU32,
}

impl Default for Config {
    /// No heap information, empty command line, epoch 0 (1970-01-01), 1 MHz ticks (microseconds).
    fn default() -> Self {
        Self {
            heap: HeapInfo::default(),
            cmdline: Vec::new(),
            epoch_seconds: 0,
            tick_hz: NonZeroU32::MIN.saturating_add(999_999),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ticks_are_microseconds() {
        let c = Config::default();
        assert_eq!(c.tick_hz.get(), 1_000_000);
        assert_eq!((c.epoch_seconds, c.cmdline.len()), (0, 0));
        assert_eq!(c.heap, HeapInfo::default());
    }
}
