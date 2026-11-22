//! A profile of named pseudo-stacks (profiling.md "The pprof file"): what a pprof file stores.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// The sample types of the simulator's profiles, in column order (profiling.md "The pprof file"). `host_ns` is measured plus
/// estimated host time, `estimated_host_ns` the estimated part of it.
const SIM_SAMPLE_TYPES: [(&str, &str); 6] = [
    ("host_ns", "nanoseconds"),
    ("calls", "count"),
    ("estimated_host_ns", "nanoseconds"),
    ("bytes", "bytes"),
    ("alloc_objects", "count"),
    ("alloc_space", "bytes"),
];

/// One value column (pprof `ValueType`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SampleType {
    /// The quantity, e.g. `host_ns`.
    pub name: String,
    /// Its unit, e.g. `nanoseconds`.
    pub unit: String,
}

/// One frame of a pseudo-stack.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Frame {
    /// The frame's name, e.g. `guest:uart_send`, `mmio` or `model:soc.usart1::read ISR`.
    pub name: String,
    /// The address in the profile's [`Mapping`] (guest frames: the PC); `None` for framework frames.
    pub address: Option<u64>,
}

impl Frame {
    /// A framework frame (no address).
    #[must_use]
    pub fn named(name: impl Into<String>) -> Frame {
        Frame {
            name: name.into(),
            address: None,
        }
    }

    /// A frame at `address` in the profile's mapping.
    #[must_use]
    pub fn at(name: impl Into<String>, address: u64) -> Frame {
        Frame {
            name: name.into(),
            address: Some(address),
        }
    }
}

/// A label value. On the wire a `Str("")` is a string index that points at a second empty string of the table (index 0
/// is the empty string of unset), so it reads back as `Str("")` and not as `Num(0)`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum LabelValue {
    /// A string label, e.g. `reason=grant`.
    Str(String),
    /// A numeric label without a unit, e.g. `exception=61`.
    Num(i64),
    /// A numeric label with a unit (pprof `num_unit`), e.g. 4096 `bytes`.
    Measure {
        /// The number.
        value: i64,
        /// Its unit; never empty (an empty unit is a [`LabelValue::Num`]).
        unit: String,
    },
}

/// A sample label (`go tool pprof -tagfocus`).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Label {
    /// The key, e.g. `exception`.
    pub key: String,
    /// The value.
    pub value: LabelValue,
}

/// What a sample is keyed by: its frames, root first (the guest frame), and its labels.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Stack {
    /// Root first, leaf last.
    pub frames: Vec<Frame>,
    /// The sample's labels.
    pub labels: Vec<Label>,
}

/// The binary the guest addresses belong to (pprof mapping 1; profiling.md "The pprof file").
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Mapping {
    /// The firmware's file name.
    pub file: String,
    /// The ELF build-id or the SHA-256 of the file.
    pub build_id: String,
    /// First address of the loaded segments.
    pub start: u64,
    /// One past the last address of the loaded segments.
    pub limit: u64,
}

/// A profile: values per [`Stack`] for each sample type, and its context (profiling.md "The pprof file").
#[derive(Clone, PartialEq, Debug)]
pub struct Profile {
    sample_types: Vec<SampleType>,
    default_type: usize,
    pub(crate) samples: BTreeMap<Stack, Vec<i64>>,
    /// The run (a profiling session of one machine) the samples come from: empty for a profile built by hand, else
    /// the mark of [`run_mark`]. Only profiles of the same run merge. It travels in the file as the comment
    /// `sim-run=<mark>`, which is not one of [`Profile::comments`].
    pub run: String,
    /// The firmware mapping of the guest frames.
    pub mapping: Mapping,
    /// The mappings after the first, as a foreign profile lists them. Frames address only the first one.
    pub other_mappings: Vec<Mapping>,
    /// The sampling period's type and value (pprof `period_type`, `period`); a foreign profile's, unset (`None`, 0) in
    /// the simulator's own.
    pub period_type: Option<SampleType>,
    /// See `period_type`.
    pub period: i64,
    /// Regular expression of the frames a viewer drops (pprof `drop_frames`); empty: none.
    pub drop_frames: String,
    /// Regular expression of the frames a viewer keeps although they match `drop_frames` (pprof `keep_frames`).
    pub keep_frames: String,
    /// Context lines (`sim-version=…`, `engine=…`, …).
    pub comments: Vec<String>,
    /// Start of the profiled window, ns since the Unix epoch.
    pub time_nanos: i64,
    /// Length of the profiled window in ns.
    pub duration_nanos: i64,
}

/// The prefix of the comment line that carries [`Profile::run`] in a pprof file.
pub(crate) const RUN_COMMENT: &str = "sim-run=";

/// A new mark for a run that started at `start_nanos` (Unix ns): the start time and a number that counts the marks
/// of this process, so two runs of one process differ even in one clock tick.
#[must_use]
pub fn run_mark(start_nanos: i64) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{start_nanos}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A sample that does not fit the profile.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ProfileError {
    /// The sample's value count differs from the number of sample types.
    #[error("sample has {got} values, the profile has {expected} sample types")]
    Values {
        /// Number of sample types.
        expected: usize,
        /// Number of values given.
        got: usize,
    },
    /// The merged profiles have different sample types.
    #[error("profiles with different sample types cannot be merged")]
    SampleTypes,
    /// The merged profiles come from different runs.
    #[error("profiles of different runs cannot be merged")]
    Run,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile::new()
    }
}

impl Profile {
    /// An empty profile with the simulator's sample types, in this column order: `host_ns`, `calls`,
    /// `estimated_host_ns`, `bytes`, `alloc_objects`, `alloc_space`; the default sample type is `host_ns`.
    #[must_use]
    pub fn new() -> Profile {
        let types = SIM_SAMPLE_TYPES.map(|(name, unit)| SampleType {
            name: name.into(),
            unit: unit.into(),
        });
        Profile::with_types(types.into(), 0)
    }

    /// An empty profile with these sample types; `default_type` must index them (or be 0 when there are none).
    pub(crate) fn with_types(sample_types: Vec<SampleType>, default_type: usize) -> Profile {
        Profile {
            sample_types,
            default_type,
            samples: BTreeMap::new(),
            run: String::new(),
            mapping: Mapping::default(),
            other_mappings: Vec::new(),
            period_type: None,
            period: 0,
            drop_frames: String::new(),
            keep_frames: String::new(),
            comments: Vec::new(),
            time_nanos: 0,
            duration_nanos: 0,
        }
    }

    /// The value columns.
    #[must_use]
    pub fn sample_types(&self) -> &[SampleType] {
        &self.sample_types
    }

    /// Index of the column a viewer shows by default.
    #[must_use]
    pub fn default_type(&self) -> usize {
        self.default_type
    }

    /// Adds `values` (one per sample type) to the stack's values.
    ///
    /// # Errors
    /// [`ProfileError::Values`] if the number of values differs from the number of sample types.
    pub fn add(&mut self, stack: Stack, values: &[i64]) -> Result<(), ProfileError> {
        if values.len() != self.sample_types.len() {
            return Err(ProfileError::Values {
                expected: self.sample_types.len(),
                got: values.len(),
            });
        }
        self.insert(stack, values);
        Ok(())
    }

    /// Adds `values`, which have one value per sample type (saturating).
    pub(crate) fn insert(&mut self, stack: Stack, values: &[i64]) {
        let sum = self
            .samples
            .entry(stack)
            .or_insert_with(|| vec![0; values.len()]);
        for (s, v) in sum.iter_mut().zip(values) {
            *s = s.saturating_add(*v);
        }
    }

    /// Adds every sample of `other` (profiling.md "Command line and library"); only profiles of the same run merge
    /// ([`Profile::run`]). The context is that of `self`; what `self` leaves unset (no mapping, period or filters, no
    /// comments, no time stamp or duration) is taken from `other`, so the engine's profile and the frames of one run
    /// keep the context.
    ///
    /// # Errors
    /// [`ProfileError::SampleTypes`] if the sample types differ; [`ProfileError::Run`] if the runs differ. `self` is
    /// unchanged on an error.
    pub fn merge(&mut self, other: &Profile) -> Result<(), ProfileError> {
        if self.sample_types != other.sample_types {
            return Err(ProfileError::SampleTypes);
        }
        if self.run != other.run {
            return Err(ProfileError::Run);
        }
        let unset = Mapping::default();
        for (stack, values) in &other.samples {
            self.insert(stack.clone(), values);
        }
        if self.mapping == unset {
            self.mapping.clone_from(&other.mapping);
            self.other_mappings.clone_from(&other.other_mappings);
        }
        if self.period_type.is_none() {
            self.period_type.clone_from(&other.period_type);
            self.period = other.period;
        }
        if !self.has_filters() {
            self.drop_frames.clone_from(&other.drop_frames);
            self.keep_frames.clone_from(&other.keep_frames);
        }
        if self.comments.is_empty() {
            self.comments.clone_from(&other.comments);
        }
        if self.time_nanos == 0 {
            self.time_nanos = other.time_nanos;
        }
        if self.duration_nanos == 0 {
            self.duration_nanos = other.duration_nanos;
        }
        Ok(())
    }

    fn has_filters(&self) -> bool {
        !(self.drop_frames.is_empty() && self.keep_frames.is_empty())
    }

    /// Adds `bytes` of host memory to `category` (`memory ← <category>`, profiling.md "The pprof file"), of the model
    /// `model` if any (`memory ← <category> ← model:<name>`).
    ///
    /// # Errors
    /// [`ProfileError::Values`] if the profile does not have the simulator's six sample types ([`Profile::new`]).
    pub fn add_memory(
        &mut self,
        category: &str,
        model: Option<&str>,
        bytes: u64,
    ) -> Result<(), ProfileError> {
        let model = model.map(|m| format!("model:{m}"));
        let frames = ["memory", category]
            .into_iter()
            .chain(model.as_deref())
            .map(Frame::named)
            .collect();
        let stack = Stack {
            frames,
            labels: Vec::new(),
        };
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        self.add(stack, &[0, 0, 0, bytes, 0, 0])
    }

    /// Appends the context line `key=value` (profiling.md "The pprof file").
    pub fn set_context(&mut self, key: &str, value: impl std::fmt::Display) {
        self.comments.push(format!("{key}={value}"));
    }

    /// The value of the first context line `key=…`.
    #[must_use]
    pub fn context(&self, key: &str) -> Option<&str> {
        self.comments
            .iter()
            .find_map(|c| c.strip_prefix(key)?.strip_prefix('='))
    }

    /// The samples, ordered by stack.
    pub fn samples(&self) -> impl Iterator<Item = (&Stack, &[i64])> {
        self.samples.iter().map(|(s, v)| (s, v.as_slice()))
    }

    /// The values of `stack`, if it has a sample.
    #[must_use]
    pub fn values(&self, stack: &Stack) -> Option<&[i64]> {
        self.samples.get(stack).map(Vec::as_slice)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A stack of named frames under a guest root at `pc`.
    pub(crate) fn guest(function: &str, pc: u64, frames: &[&str]) -> Stack {
        let mut all = vec![Frame::at(format!("guest:{function}"), pc)];
        all.extend(frames.iter().map(|f| Frame::named(*f)));
        Stack {
            frames: all,
            labels: Vec::new(),
        }
    }

    /// A stack of framework frames only.
    pub(crate) fn named(frames: &[&str]) -> Stack {
        Stack {
            frames: frames.iter().map(|f| Frame::named(*f)).collect(),
            labels: Vec::new(),
        }
    }

    /// A profile with every kind of sample of profiling.md "The pprof file": routed and generic MMIO, JIT, time, IRQ (with
    /// labels), memory and engine samples; a mapping and comments.
    pub(crate) fn sim_profile() -> Profile {
        let mut p = Profile::new();
        p.mapping = Mapping {
            file: "s3_timer.elf".into(),
            build_id: "3f9c1e".into(),
            start: 0x0800_0000,
            limit: 0x0800_9608,
        };
        p.comments = vec!["sim-version=0.0.0".into(), "engine=production".into()];
        p.time_nanos = 1_761_609_600_000_000_000;
        p.duration_nanos = 412_000_000;
        let routed = [
            "mmio",
            "reg:soc.usart1.ISR r",
            "model:soc.usart1::read ISR (incl. gate, booking)",
        ];
        p.add(
            guest("uart_send", 0x0800_03a8, &routed),
            &[23_200_000, 610_000, 0, 0, 0, 0],
        )
        .unwrap();
        p.add(
            guest("uart_send", 0x0800_03a8, &["jit"]),
            &[8_400_000, 1_200, 8_400_000, 0, 0, 0],
        )
        .unwrap();
        let generic = [
            "mmio",
            "reg:soc.gpdma1.C0CR w",
            "layer:gate",
            "model:soc.gpdma1::write C0CR",
        ];
        let mut slow = guest("dma_setup", 0x0800_0500, &generic);
        slow.labels.push(Label {
            key: "reason".into(),
            value: LabelValue::Str("grant".into()),
        });
        p.add(slow, &[3_000_000, 100_000, 0, 0, 0, 0]).unwrap();
        p.add(
            named(&["guest:(time)", "timers", "model:soc.tim2::timer#0"]),
            &[27_400_000, 400_000, 0, 0, 0, 0],
        )
        .unwrap();
        let mut irq = guest("TIM2_IRQHandler", 0x0800_0200, &["nvic", "entry"]);
        irq.labels.push(Label {
            key: "exception".into(),
            value: LabelValue::Num(61),
        });
        p.add(irq, &[16_600_000, 400_000, 0, 0, 0, 0]).unwrap();
        p.add(
            named(&["memory", "translated code"]),
            &[0, 0, 0, 1_048_576, 0, 0],
        )
        .unwrap();
        p.add(
            named(&["framework", "engine", "blocks"]),
            &[0, 21_400_000, 0, 0, 0, 0],
        )
        .unwrap();
        p
    }

    #[test]
    fn a_new_profile_has_the_sim_sample_types_with_host_ns_as_default() {
        let p = Profile::default();
        let types: Vec<_> = p
            .sample_types()
            .iter()
            .map(|t| (t.name.as_str(), t.unit.as_str()))
            .collect();
        assert_eq!(types, SIM_SAMPLE_TYPES);
        assert_eq!(p.sample_types()[p.default_type()].name, "host_ns");
        assert_eq!(p.samples().count(), 0);
    }

    #[test]
    fn add_sums_values_of_the_same_stack_and_rejects_a_wrong_value_count() {
        let mut p = Profile::new();
        let s = guest("main", 0x0800_0100, &["jit"]);
        p.add(s.clone(), &[10, 1, 10, 0, 0, 0]).unwrap();
        p.add(s.clone(), &[5, 1, 5, i64::MAX, 0, 0]).unwrap();
        assert_eq!(p.values(&s), Some(&[15, 2, 15, i64::MAX, 0, 0][..]));
        assert_eq!(
            p.add(s.clone(), &[1, 2]),
            Err(ProfileError::Values {
                expected: 6,
                got: 2
            })
        );
        assert_eq!(p.values(&guest("main", 0x0800_0100, &["mmio"])), None);
    }

    #[test]
    fn samples_with_other_labels_are_separate() {
        let mut p = Profile::new();
        let mut irq = guest("TIM2_IRQHandler", 0x0800_0200, &["nvic", "entry"]);
        irq.labels.push(Label {
            key: "exception".into(),
            value: LabelValue::Num(61),
        });
        let thread = Stack {
            labels: Vec::new(),
            ..irq.clone()
        };
        p.add(irq.clone(), &[1, 1, 0, 0, 0, 0]).unwrap();
        p.add(thread.clone(), &[2, 1, 0, 0, 0, 0]).unwrap();
        assert_eq!(p.samples().count(), 2);
        assert_eq!(p.values(&irq), Some(&[1, 1, 0, 0, 0, 0][..]));
    }

    #[test]
    fn merge_adds_samples_and_keeps_the_context_of_self() {
        let mut a = Profile::new();
        a.comments.push("window=1".into());
        let shared = guest("main", 0x100, &["jit"]);
        a.add(shared.clone(), &[1, 1, 1, 0, 0, 0]).unwrap();
        let mut b = Profile::new();
        b.comments.push("window=2".into());
        b.add(shared.clone(), &[2, 3, 2, 0, 0, 0]).unwrap();
        b.add(guest("idle_loop", 0x200, &["interp"]), &[4, 1, 0, 0, 0, 0])
            .unwrap();
        a.merge(&b).unwrap();
        assert_eq!(a.values(&shared), Some(&[3, 4, 3, 0, 0, 0][..]));
        assert_eq!(a.samples().count(), 2);
        assert_eq!(a.comments, ["window=1"]);
    }

    /// A profile with every context field set, its samples all of the stack `main`.
    fn with_context(tag: &str) -> Profile {
        let mut p = Profile::new();
        p.run = "r1".into();
        p.mapping = Mapping {
            file: "fw.elf".into(),
            build_id: "ab".into(),
            start: 0x0800_0000,
            limit: 0x0800_1000,
        };
        p.other_mappings = vec![Mapping {
            file: "lib".into(),
            ..Mapping::default()
        }];
        p.period_type = Some(SampleType {
            name: "host_ns".into(),
            unit: "nanoseconds".into(),
        });
        p.period = 1000;
        p.drop_frames = "drop".into();
        p.keep_frames = "keep".into();
        p.comments = vec![format!("window={tag}")];
        p.time_nanos = 7;
        p.duration_nanos = 9;
        p.add(guest("main", 0x100, &["jit"]), &[1, 1, 1, 0, 0, 0])
            .unwrap();
        p
    }

    #[test]
    fn merge_into_an_unset_context_takes_the_context_of_other() {
        let other = with_context("b");
        let mut acc = Profile::new();
        acc.run = "r1".into();
        acc.merge(&other).unwrap();
        assert_eq!(acc, other);
        // A second window with the same firmware changes nothing but the samples.
        acc.merge(&with_context("c")).unwrap();
        assert_eq!(acc.comments, ["window=b"]);
        assert_eq!(acc.values(&guest("main", 0x100, &["jit"])).unwrap()[0], 2);
    }

    #[test]
    fn merge_refuses_another_run_and_leaves_self_unchanged() {
        let a = with_context("a");
        let mut other_run = with_context("b");
        other_run.run = "r2".into();
        let mut merged = a.clone();
        let err = merged.merge(&other_run).unwrap_err();
        assert_eq!(err, ProfileError::Run);
        assert_eq!(
            err.to_string(),
            "profiles of different runs cannot be merged"
        );
        assert_eq!(merged, a);
        let mut unmarked = with_context("c");
        unmarked.run.clear();
        assert_eq!(merged.merge(&unmarked), Err(ProfileError::Run));
        assert_eq!(merged, a);
    }

    #[test]
    fn run_marks_carry_the_start_and_differ_within_one_clock_tick() {
        let (a, b) = (run_mark(42), run_mark(42));
        assert!(a.starts_with("42-") && b.starts_with("42-"));
        assert_ne!(a, b);
    }

    #[test]
    fn merge_rejects_other_sample_types_and_leaves_self_unchanged() {
        let mut a = Profile::new();
        a.add(guest("main", 0x100, &["jit"]), &[1, 1, 1, 0, 0, 0])
            .unwrap();
        let before = a.clone();
        let cpu = SampleType {
            name: "cpu".into(),
            unit: "nanoseconds".into(),
        };
        let mut b = Profile::with_types(vec![cpu], 0);
        b.add(guest("main", 0x100, &["jit"]), &[7]).unwrap();
        assert_eq!(a.merge(&b), Err(ProfileError::SampleTypes));
        assert_eq!(a, before);
        assert_eq!(
            ProfileError::SampleTypes.to_string(),
            "profiles with different sample types cannot be merged"
        );
        let err = ProfileError::Values {
            expected: 4,
            got: 1,
        };
        assert_eq!(
            err.to_string(),
            "sample has 1 values, the profile has 4 sample types"
        );
    }

    #[test]
    fn memory_is_added_by_category_and_model_as_bytes() {
        let mut p = Profile::new();
        p.add_memory("guest ram", None, 4096).unwrap();
        p.add_memory("guest ram", None, 4096).unwrap();
        p.add_memory("model state", Some("soc.tim2"), 64).unwrap();
        assert_eq!(
            p.values(&named(&["memory", "guest ram"])),
            Some(&[0, 0, 0, 8192, 0, 0][..])
        );
        assert_eq!(
            p.values(&named(&["memory", "model state", "model:soc.tim2"])),
            Some(&[0, 0, 0, 64, 0, 0][..])
        );
        let cpu = SampleType {
            name: "cpu".into(),
            unit: "nanoseconds".into(),
        };
        let mut foreign = Profile::with_types(vec![cpu], 0);
        assert!(foreign.add_memory("guest ram", None, 1).is_err());
    }

    #[test]
    fn context_lines_are_key_value_pairs_found_by_key() {
        let mut p = Profile::new();
        p.set_context("cores", 16);
        p.set_context("host-cpu", "AMD Ryzen 7");
        p.set_context("cores-extra", "x");
        assert_eq!(p.context("cores"), Some("16"));
        assert_eq!(p.context("host-cpu"), Some("AMD Ryzen 7"));
        assert_eq!(p.context("host"), None, "whole keys only");
        assert_eq!(
            p.comments,
            ["cores=16", "host-cpu=AMD Ryzen 7", "cores-extra=x"]
        );
    }
}
