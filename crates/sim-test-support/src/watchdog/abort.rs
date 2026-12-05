//! The system calls of the path that ends a binary over a limit: the signal to the thread at the limit, its handler's
//! entry, and the aborts. A process that aborts writes no coverage profile, so this file is outside the coverage
//! guarantee (testing.md, "Limits"); what it writes is the pure functions' of `message`, which unit tests cover, and the
//! re-run test checks the path.

use std::thread;
use std::time::Duration;

use super::report;

/// The time the thread at a limit has to answer the signal.
const ANSWER: Duration = Duration::from_secs(1);
/// The standard error's file descriptor.
const STDERR: i32 = 2;

/// Signals the held thread `tid` of this process, and aborts the process where it doesn't answer in [`ANSWER`].
pub(super) fn stop(tid: i32) -> ! {
    let pid = i32::try_from(std::process::id()).unwrap_or_default();
    #[expect(
        unsafe_code,
        reason = "the watchdog's signal to the thread at a limit (coding-guidelines.md, \"unsafe\")"
    )]
    // SAFETY: `tgkill` sends a signal whose handler `install` set; a thread that has ended makes it fail with `ESRCH`,
    // and the watchdog aborts below.
    unsafe {
        libc::tgkill(pid, tid, libc::SIGRTMIN())
    };
    thread::sleep(ANSWER);
    report(STDERR, None, false);
    std::process::abort();
}

/// The handler of the watchdog's signal: writes the message of the thread it runs on, the test's, and aborts. std
/// spawned the thread and made its handle, so reading its name allocates nothing (testing.md, "Limits").
pub(super) extern "C" fn on_signal(_: libc::c_int) {
    report(STDERR, thread::current().name(), true);
    std::process::abort();
}
