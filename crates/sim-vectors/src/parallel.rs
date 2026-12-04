//! The classes of a run on several threads, each with oracles of its own, which it makes, uses, and drops: neither
//! oracle may move to another thread.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::cases::Class;
use crate::cli::MakeOracles;
use crate::generate::{Config, Generated, generate};
use crate::oracle::{OracleError, Oracles};

/// What the threads share: the classes, the next one to take, and what those done gave, by their place.
struct Classes<'a, 'b> {
    list: &'a [Class],
    next: AtomicUsize,
    done: Mutex<BTreeMap<usize, Result<Generated, OracleError>>>,
    config: &'a Config<'a>,
    /// Held while a thread makes its oracles.
    oracles: Mutex<&'a mut MakeOracles<'b>>,
}

/// What each of `classes` gives, in their order, on `jobs` threads: what it gives on one, for a class shares nothing
/// with another. The error is the first failed class's, in their order, with its name; a failure sets `config.stop`,
/// so the other threads end at their next case.
pub(crate) fn generate_all(
    classes: &[Class],
    config: &Config<'_>,
    jobs: NonZeroUsize,
    oracles: &mut MakeOracles<'_>,
) -> Result<Vec<Generated>, String> {
    let run = Classes {
        list: classes,
        next: AtomicUsize::new(0),
        done: Mutex::default(),
        config,
        oracles: Mutex::new(oracles),
    };
    std::thread::scope(|scope| {
        for _ in 0..jobs.get().min(classes.len()) {
            scope.spawn(|| run.work());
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

impl Classes<'_, '_> {
    /// Takes one class after another and generates it, until none is left or one failed.
    fn work(&self) {
        let mut oracles = None;
        while !self.config.stop.load(Ordering::Relaxed) {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(&class) = self.list.get(i) else {
                return;
            };
            let result = self.generate(class, &mut oracles);
            if result.is_err() {
                self.config.stop.store(true, Ordering::Relaxed);
            }
            lock(&self.done).insert(i, result);
        }
    }

    /// What `class` gives on `oracles`, the thread's, made if it has none yet.
    fn generate(
        &self,
        class: Class,
        oracles: &mut Option<Oracles>,
    ) -> Result<Generated, OracleError> {
        let made = match oracles.take() {
            Some(made) => made,
            None => (*lock(&self.oracles))()?,
        };
        generate(class, self.config, oracles.insert(made))
    }
}

/// `mutex` locked, a panic of another thread aside, which the scope raises again.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
