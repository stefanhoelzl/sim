//! The memory figures of a collected profile as keys of its aggregate (profiling.md "Memory figures").

use crate::key::{Component, Root, StackKey};

/// What a figure of the host memory is for: the frame below `memory` in its pseudo-stack.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum MemoryUse {
    /// Guest RAM.
    GuestRam,
    /// Guest flash.
    GuestFlash,
    /// The page tables (virtual size: the host commits their pages on use).
    PageTables,
    /// The generated code of the live blocks.
    TranslatedCode,
    /// The interpreter programs of the live blocks.
    InterpreterPrograms,
    /// The code and programs of invalidated blocks until the next flush.
    InvalidatedCode,
    /// The block registry, its side data and the direct slots.
    BlockCache,
    /// The state of one model (`size_of` the model, shallow).
    ModelState,
}

impl MemoryUse {
    /// Every use, at the index of its discriminant (a key's `extra`).
    pub const ALL: [MemoryUse; 8] = [
        MemoryUse::GuestRam,
        MemoryUse::GuestFlash,
        MemoryUse::PageTables,
        MemoryUse::TranslatedCode,
        MemoryUse::InterpreterPrograms,
        MemoryUse::InvalidatedCode,
        MemoryUse::BlockCache,
        MemoryUse::ModelState,
    ];

    /// The category: the frame name below `memory`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            MemoryUse::GuestRam => "guest ram",
            MemoryUse::GuestFlash => "guest flash",
            MemoryUse::PageTables => "page tables",
            MemoryUse::TranslatedCode => "translated code",
            MemoryUse::InterpreterPrograms => "interpreter programs",
            MemoryUse::InvalidatedCode => "invalidated code",
            MemoryUse::BlockCache => "block cache",
            MemoryUse::ModelState => "model state",
        }
    }

    /// The key of the figure in an [`crate::Aggregate`]: a [`Component::Memory`] key with the use as its `extra` and,
    /// for [`MemoryUse::ModelState`], the model's `slot` (0 for the others).
    #[must_use]
    pub fn key(self, slot: u16) -> StackKey {
        StackKey {
            root: Root::Time,
            exception: 0,
            component: Component::Memory,
            slot: if self == MemoryUse::ModelState {
                slot
            } else {
                0
            },
            handler: 0,
            extra: self as u16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::{Aggregate, Plain, Values};

    fn bytes(n: u64) -> Values {
        Values {
            bytes: n,
            ..Values::default()
        }
    }

    /// A figure renders as `memory ◄ <category>` with its bytes, the state of a model as
    /// `memory ◄ model state ◄ model:<name>`; the slot of a use other than model state is not part of its key.
    #[test]
    fn a_memory_key_is_its_memory_stack_with_bytes() {
        let mut a = Aggregate::default();
        a.add(MemoryUse::PageTables.key(7), bytes(4096));
        a.add(MemoryUse::PageTables.key(0), bytes(4096));
        a.add(MemoryUse::ModelState.key(2), bytes(64));
        let p = a.to_profile(crate::Calibration::measured(1, 1), &Plain);
        let mut samples: Vec<(Vec<&str>, &[i64])> = p
            .samples()
            .map(|(s, v)| (s.frames.iter().map(|f| f.name.as_str()).collect(), v))
            .collect();
        samples.sort_unstable();
        assert_eq!(
            samples,
            [
                (
                    vec!["memory", "model state", "model:m2"],
                    &[0, 0, 0, 64, 0, 0][..]
                ),
                (vec!["memory", "page tables"], &[0, 0, 0, 8192, 0, 0][..]),
            ]
        );
    }

    /// Each use sits at its discriminant and names a category of its own; an unknown use renders as `#<extra>`.
    #[test]
    fn the_uses_are_one_list_of_distinct_categories() {
        for (i, of) in MemoryUse::ALL.iter().enumerate() {
            assert_eq!(usize::from(of.key(0).extra), i);
            let frames = of.key(1).stack(&Plain).frames;
            assert_eq!(
                (frames[0].name.as_str(), frames[1].name.as_str()),
                ("memory", of.name())
            );
        }
        let mut names: Vec<_> = MemoryUse::ALL.iter().map(|u| u.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), MemoryUse::ALL.len());
        let unknown = StackKey {
            extra: 99,
            ..MemoryUse::GuestRam.key(0)
        };
        assert_eq!(unknown.stack(&Plain).frames[1].name, "#99");
    }
}
