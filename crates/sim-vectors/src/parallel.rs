//! The classes of a step on several threads: each thread takes the next class until none is left.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::cases::Class;

/// The work on the class of an index.
pub(crate) type Work<'w, T> = dyn Fn(usize) -> T + Sync + 'w;

/// The classes of a run, the next one to take, and the results by index.
struct Classes<'a, T> {
    list: &'a [Class],
    next: AtomicUsize,
    done: Mutex<BTreeMap<usize, T>>,
}

/// `work` on each of `classes` on up to `jobs` threads; the results in the classes' order.
pub(crate) fn each_class<T: Send>(
    classes: &[Class],
    jobs: NonZeroUsize,
    work: &Work<'_, T>,
) -> Vec<T> {
    let run = Classes {
        list: classes,
        next: AtomicUsize::new(0),
        done: Mutex::default(),
    };
    std::thread::scope(|scope| {
        for _ in 0..jobs.get().min(classes.len()) {
            scope.spawn(|| run.work(work));
        }
    });
    run.done
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .into_values()
        .collect()
}

impl<T> Classes<'_, T> {
    /// Takes one class after another and runs `work` on it, until none is left.
    fn work(&self, work: &Work<'_, T>) {
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.list.len() {
                return;
            }
            let result = work(i);
            lock(&self.done).insert(i, result);
        }
    }
}

/// `mutex` locked, a panic of another thread aside, which the scope raises again.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
