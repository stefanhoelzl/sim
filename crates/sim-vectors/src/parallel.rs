//! The classes of a step on several threads, each with an oracle of its own, which it makes when it first needs one,
//! uses, and drops: no oracle may move to another thread.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::cases::Class;
use crate::oracle::{MakeOracle, Oracle, OracleError};

/// The oracle a thread makes once, by its name, when it first asks for one.
pub(crate) struct Slot<'s, 'm> {
    name: &'s str,
    made: Option<Box<dyn Oracle>>,
    make: &'s Mutex<&'s mut MakeOracle<'m>>,
}

impl Slot<'_, '_> {
    /// The thread's oracle, made if it has none yet; the maker is held while it makes one.
    pub(crate) fn get(&mut self) -> Result<&mut dyn Oracle, OracleError> {
        let made = match self.made.take() {
            Some(made) => made,
            None => (*lock(self.make))(self.name)?,
        };
        Ok(self.made.insert(made).as_mut())
    }
}

/// What a thread runs for each class it takes, by its place in the list: the class's work on the thread's oracle,
/// which ends at its next case once the flag is set.
pub(crate) type Work<'w, T> =
    dyn Fn(usize, &mut Slot<'_, '_>, &AtomicBool) -> Result<T, OracleError> + Sync + 'w;

/// What the threads share: the classes, the next one to take, what those done gave, by their place, and whether one
/// failed.
struct Classes<'a, T> {
    list: &'a [Class],
    next: AtomicUsize,
    done: Mutex<BTreeMap<usize, Result<T, OracleError>>>,
    stop: AtomicBool,
}

/// What `work` gives for each of `classes`, in their order, on `jobs` threads, each with the oracle `oracle` makes of
/// `name` when it first needs one: what it gives on one, for a class shares nothing with another. The error is the
/// first failed class's, in their order, with its name; a failure stops the other threads at their next case.
pub(crate) fn each_class<T: Send>(
    classes: &[Class],
    jobs: NonZeroUsize,
    (name, oracle): (&str, &mut MakeOracle<'_>),
    work: &Work<'_, T>,
) -> Result<Vec<T>, String> {
    let run = Classes {
        list: classes,
        next: AtomicUsize::new(0),
        done: Mutex::default(),
        stop: AtomicBool::new(false),
    };
    let make = Mutex::new(oracle);
    std::thread::scope(|scope| {
        for _ in 0..jobs.get().min(classes.len()) {
            scope.spawn(|| {
                let mut slot = Slot {
                    name,
                    made: None,
                    make: &make,
                };
                run.work(&mut slot, work);
            });
        }
    });
    let done = run
        .done
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    let failed = done.iter().find_map(|(&i, result)| match result {
        Ok(_) | Err(OracleError::Stopped) => None,
        Err(e) => Some(format!("{}: {e}", classes[i].slug())),
    });
    match failed {
        Some(message) => Err(message),
        None => Ok(done.into_values().flatten().collect()),
    }
}

impl<T> Classes<'_, T> {
    /// Takes one class after another and runs `work` on it, until none is left or one failed.
    fn work(&self, slot: &mut Slot<'_, '_>, work: &Work<'_, T>) {
        while !self.stop.load(Ordering::Relaxed) {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= self.list.len() {
                return;
            }
            let result = work(i, slot, &self.stop);
            if result.is_err() {
                self.stop.store(true, Ordering::Relaxed);
            }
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
