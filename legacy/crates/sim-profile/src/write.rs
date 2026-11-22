//! The pprof writer (profiling.md "The pprof file"): [`Profile`] → `profile.proto` message → gzip.

use std::collections::BTreeMap;
use std::io::{self, Write};

use flate2::Compression;
use flate2::write::GzEncoder;
use prost::Message;

use crate::pprof;
use crate::profile::{Frame, Label, LabelValue, Mapping, Profile, RUN_COMMENT};

/// The pprof mapping id of the firmware; guest frames refer to it.
pub(crate) const FIRMWARE: u64 = 1;

impl Profile {
    /// Writes the profile as a gzipped pprof file.
    ///
    /// # Errors
    /// The writer's errors.
    pub fn write(&self, w: impl Write) -> io::Result<()> {
        let mut gz = GzEncoder::new(w, Compression::default());
        gz.write_all(&self.to_pprof().encode_to_vec())
            .and_then(|()| gz.finish())
            .map(drop)
    }

    /// The pprof message: string 0 is `""`, every id resolves, pseudo-stacks are leaf first (the root is the last
    /// location), `default_sample_type` is set, mapping 1 is the firmware.
    pub(crate) fn to_pprof(&self) -> pprof::Profile {
        let mut e = Encoder::default();
        e.strings.intern("");
        let sample_type = self
            .sample_types()
            .iter()
            .map(|t| e.value_type(&t.name, &t.unit))
            .collect();
        let default = self
            .sample_types()
            .get(self.default_type())
            .map_or(0, |t| e.strings.intern(&t.name));
        let mapping = std::iter::once(&self.mapping)
            .chain(&self.other_mappings)
            .zip(FIRMWARE..)
            .map(|(m, id)| e.mapping(id, m))
            .collect();
        let period_type = self
            .period_type
            .as_ref()
            .map(|t| e.value_type(&t.name, &t.unit));
        let drop_frames = e.strings.intern(&self.drop_frames);
        let keep_frames = e.strings.intern(&self.keep_frames);
        let sample = self
            .samples()
            .map(|(stack, values)| e.sample(&stack.frames, &stack.labels, values))
            .collect();
        let run = (!self.run.is_empty()).then(|| format!("{RUN_COMMENT}{}", self.run));
        let comment = run
            .iter()
            .chain(&self.comments)
            .map(|c| e.strings.intern(c))
            .collect();
        pprof::Profile {
            sample_type,
            sample,
            mapping,
            location: e.locations,
            function: e.functions,
            string_table: e.strings.table,
            drop_frames,
            keep_frames,
            time_nanos: self.time_nanos,
            duration_nanos: self.duration_nanos,
            period_type,
            period: self.period,
            comment,
            default_sample_type: default,
            ..pprof::Profile::default()
        }
    }
}

/// The string table under construction.
#[derive(Default)]
struct Strings {
    table: Vec<String>,
    index: BTreeMap<String, i64>,
    /// The second empty string, the value of `Str("")` labels (see `intern_label`).
    empty_label: Option<i64>,
}

impl Strings {
    fn intern(&mut self, s: &str) -> i64 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = i64::try_from(self.table.len()).unwrap_or(i64::MAX);
        self.table.push(s.to_owned());
        self.index.insert(s.to_owned(), i);
        i
    }

    /// The index of a string label's value. Index 0 means "no string" in a label, so the empty string gets a second
    /// entry of its own (profile.proto only requires `string_table[0]` to be empty).
    fn intern_label(&mut self, s: &str) -> i64 {
        if !s.is_empty() {
            return self.intern(s);
        }
        *self.empty_label.get_or_insert_with(|| {
            self.table.push(String::new());
            i64::try_from(self.table.len() - 1).unwrap_or(i64::MAX)
        })
    }
}

/// Interns strings, functions (one per frame name) and locations (one per frame).
#[derive(Default)]
struct Encoder {
    strings: Strings,
    function_ids: BTreeMap<String, u64>,
    location_ids: BTreeMap<Frame, u64>,
    functions: Vec<pprof::Function>,
    locations: Vec<pprof::Location>,
}

impl Encoder {
    fn value_type(&mut self, name: &str, unit: &str) -> pprof::ValueType {
        pprof::ValueType {
            r#type: self.strings.intern(name),
            unit: self.strings.intern(unit),
        }
    }

    fn mapping(&mut self, id: u64, m: &Mapping) -> pprof::Mapping {
        pprof::Mapping {
            id,
            memory_start: m.start,
            memory_limit: m.limit,
            filename: self.strings.intern(&m.file),
            build_id: self.strings.intern(&m.build_id),
            has_functions: true,
            ..pprof::Mapping::default()
        }
    }

    fn sample(&mut self, frames: &[Frame], labels: &[Label], values: &[i64]) -> pprof::Sample {
        pprof::Sample {
            location_id: frames.iter().rev().map(|f| self.location(f)).collect(),
            value: values.to_vec(),
            label: labels.iter().map(|l| self.label(l)).collect(),
        }
    }

    fn label(&mut self, label: &Label) -> pprof::Label {
        let key = self.strings.intern(&label.key);
        match &label.value {
            LabelValue::Str(s) => pprof::Label {
                key,
                str: self.strings.intern_label(s),
                ..pprof::Label::default()
            },
            LabelValue::Measure { value, unit } => pprof::Label {
                key,
                num: *value,
                num_unit: self.strings.intern(unit),
                ..pprof::Label::default()
            },
            LabelValue::Num(num) => pprof::Label {
                key,
                num: *num,
                ..pprof::Label::default()
            },
        }
    }

    fn location(&mut self, frame: &Frame) -> u64 {
        if let Some(&id) = self.location_ids.get(frame) {
            return id;
        }
        let function_id = self.function(&frame.name);
        let id = self.locations.len() as u64 + 1;
        self.locations.push(pprof::Location {
            id,
            mapping_id: frame.address.map_or(0, |_| FIRMWARE),
            address: frame.address.unwrap_or(0),
            line: vec![pprof::Line {
                function_id,
                ..pprof::Line::default()
            }],
            is_folded: false,
        });
        self.location_ids.insert(frame.clone(), id);
        id
    }

    fn function(&mut self, name: &str) -> u64 {
        if let Some(&id) = self.function_ids.get(name) {
            return id;
        }
        let id = self.functions.len() as u64 + 1;
        let name_index = self.strings.intern(name);
        self.functions.push(pprof::Function {
            id,
            name: name_index,
            system_name: name_index,
            ..pprof::Function::default()
        });
        self.function_ids.insert(name.to_owned(), id);
        id
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::Read;

    use flate2::read::GzDecoder;

    use super::*;
    use crate::profile::SampleType;
    use crate::profile::tests::sim_profile;

    fn function_name(msg: &pprof::Profile, location_id: u64) -> &str {
        let location = msg.location.iter().find(|l| l.id == location_id).unwrap();
        let function = msg
            .function
            .iter()
            .find(|f| f.id == location.line[0].function_id)
            .unwrap();
        &msg.string_table[usize::try_from(function.name).unwrap()]
    }

    #[test]
    fn the_message_is_structurally_valid_pprof() {
        let msg = sim_profile().to_pprof();
        let s = |i: i64| msg.string_table[usize::try_from(i).unwrap()].as_str();
        assert_eq!(msg.string_table[0], "");
        assert_eq!(s(msg.default_sample_type), "host_ns");
        let types: Vec<_> = msg
            .sample_type
            .iter()
            .map(|t| (s(t.r#type), s(t.unit)))
            .collect();
        assert_eq!(
            types,
            [
                ("host_ns", "nanoseconds"),
                ("calls", "count"),
                ("estimated_host_ns", "nanoseconds"),
                ("bytes", "bytes"),
                ("alloc_objects", "count"),
                ("alloc_space", "bytes")
            ]
        );
        let comments: Vec<_> = msg.comment.iter().map(|&c| s(c)).collect();
        assert_eq!(comments, ["sim-version=0.0.0", "engine=production"]);
        assert_eq!(
            (msg.time_nanos, msg.duration_nanos),
            (1_761_609_600_000_000_000, 412_000_000)
        );
        assert_eq!(msg.mapping.len(), 1);
        let mapping = &msg.mapping[0];
        assert_eq!(
            (mapping.id, s(mapping.filename), s(mapping.build_id)),
            (FIRMWARE, "s3_timer.elf", "3f9c1e")
        );
        assert_eq!(
            (mapping.memory_start, mapping.memory_limit),
            (0x0800_0000, 0x0800_9608)
        );
    }

    #[test]
    fn every_id_resolves_and_id_0_is_unused() {
        let msg = sim_profile().to_pprof();
        let location_ids: BTreeSet<u64> = msg.location.iter().map(|l| l.id).collect();
        let function_ids: BTreeSet<u64> = msg.function.iter().map(|f| f.id).collect();
        assert!(
            !location_ids.contains(&0) && !function_ids.contains(&0),
            "id 0 is reserved"
        );
        for l in &msg.location {
            assert!(l.mapping_id == 0 || l.mapping_id == FIRMWARE);
            assert_eq!(l.line.len(), 1);
            assert!(function_ids.contains(&l.line[0].function_id));
        }
        for sample in &msg.sample {
            assert!(
                sample
                    .location_id
                    .iter()
                    .all(|id| location_ids.contains(id))
            );
            assert_eq!(sample.value.len(), 6);
        }
    }

    #[test]
    fn stacks_are_leaf_first_with_the_guest_root_last_and_frames_shared() {
        let msg = sim_profile().to_pprof();
        let names: Vec<Vec<&str>> = msg
            .sample
            .iter()
            .map(|s| {
                s.location_id
                    .iter()
                    .map(|&id| function_name(&msg, id))
                    .collect()
            })
            .collect();
        assert!(names.contains(&vec![
            "model:soc.gpdma1::write C0CR",
            "layer:gate",
            "reg:soc.gpdma1.C0CR w",
            "mmio",
            "guest:dma_setup"
        ]));
        assert!(names.contains(&vec!["model:soc.tim2::timer#0", "timers", "guest:(time)"]));
        let root = |name: &str| {
            msg.sample
                .iter()
                .filter(|s| function_name(&msg, *s.location_id.last().unwrap()) == name)
                .count()
        };
        assert_eq!(root("guest:uart_send"), 2);
        let guest = msg
            .location
            .iter()
            .find(|l| function_name(&msg, l.id) == "guest:uart_send")
            .unwrap();
        assert_eq!((guest.mapping_id, guest.address), (FIRMWARE, 0x0800_03a8));
        let mmio = msg
            .location
            .iter()
            .filter(|l| function_name(&msg, l.id) == "mmio")
            .collect::<Vec<_>>();
        assert_eq!(
            (mmio.len(), mmio[0].mapping_id, mmio[0].address),
            (1, 0, 0),
            "one location per frame"
        );
        let functions: BTreeSet<i64> = msg.function.iter().map(|f| f.name).collect();
        assert_eq!(functions.len(), msg.function.len(), "one function per name");
    }

    #[test]
    fn labels_carry_strings_and_numbers() {
        let msg = sim_profile().to_pprof();
        let s = |i: i64| msg.string_table[usize::try_from(i).unwrap()].as_str();
        let labels: Vec<_> = msg
            .sample
            .iter()
            .flat_map(|x| &x.label)
            .map(|l| (s(l.key), s(l.str), l.num))
            .collect();
        assert_eq!(labels.len(), 2);
        assert!(labels.contains(&("reason", "grant", 0)));
        assert!(labels.contains(&("exception", "", 61)));
    }

    #[test]
    fn write_produces_gzip_of_the_message() {
        let p = sim_profile();
        let mut bytes = Vec::new();
        p.write(&mut bytes).unwrap();
        assert_eq!(bytes[..2], [0x1f, 0x8b], "gzip magic");
        let mut raw = Vec::new();
        GzDecoder::new(bytes.as_slice())
            .read_to_end(&mut raw)
            .unwrap();
        assert_eq!(
            pprof::Profile::decode(raw.as_slice()).unwrap(),
            p.to_pprof()
        );
    }

    struct Failing;

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("disk full"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_reports_the_writers_error() {
        assert_eq!(
            sim_profile().write(Failing).unwrap_err().to_string(),
            "disk full"
        );
        assert!(Failing.flush().is_ok());
    }

    #[test]
    fn a_profile_without_sample_types_has_no_default_sample_type() {
        let msg = Profile::with_types(Vec::new(), 0).to_pprof();
        assert_eq!(
            (
                msg.default_sample_type,
                msg.sample_type.len(),
                msg.string_table.len()
            ),
            (0, 0, 1)
        );
        let one = Profile::with_types(
            vec![SampleType {
                name: "cpu".into(),
                unit: "nanoseconds".into(),
            }],
            0,
        );
        assert_eq!(one.to_pprof().default_sample_type, 1);
    }
}
