//! The abort of a page table whose mapping failed, as a failed allocation aborts (specs/architecture/route.md,
//! "Decisions"). A file of its own, outside the coverage (`coverage-exempt-files`): it ends its process before the
//! process writes its coverage profile.

use std::alloc::{Layout, handle_alloc_error};

use super::Top;

/// Aborts the process as a failed allocation of a table does.
pub(super) fn aborted() -> &'static mut Top {
    handle_alloc_error(Layout::new::<Top>())
}
