//! The pprof reader: a pprof file of any writer (gzipped or not) → [`Profile`], with every index and id checked.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::GzDecoder;
use prost::Message;

use crate::pprof;
use crate::profile::{
    Frame, Label, LabelValue, Mapping, Profile, ProfileError, RUN_COMMENT, SampleType, Stack,
};

/// The first bytes of a gzip stream.
const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// Why a pprof file could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The gzip stream is broken.
    #[error("gzip: {0}")]
    Gzip(#[from] std::io::Error),
    /// The bytes are no `profile.proto` message.
    #[error("not a pprof profile: {0}")]
    Decode(#[from] prost::DecodeError),
    /// `string_table[0]` is missing or not empty.
    #[error("string_table[0] must be the empty string")]
    StringTable,
    /// A string index is outside the string table.
    #[error("string index {0} outside the string table")]
    String(i64),
    /// A sample refers to a location id that does not exist.
    #[error("unknown location id {0}")]
    Location(u64),
    /// A line refers to a function id that does not exist.
    #[error("unknown function id {0}")]
    Function(u64),
    /// A location refers to a mapping id that does not exist.
    #[error("unknown mapping id {0}")]
    Mapping(u64),
    /// `default_sample_type` names no sample type.
    #[error("default sample type {0:?} is not a sample type")]
    DefaultType(String),
    /// A sample does not fit the sample types.
    #[error(transparent)]
    Sample(#[from] ProfileError),
}

impl Profile {
    /// Reads a pprof file, gzipped or not. Frames are root first: the locations of a sample in reverse order, and
    /// within a location its inlined lines from caller to callee; a location without lines is one frame named by
    /// its address. Mapping 1 (the first) is the [`Mapping`]; labels keep key, value and unit; the period, the
    /// frame filters and the other mappings are kept too.
    ///
    /// # Errors
    /// [`ReadError`] for a broken gzip stream, a message that does not decode, or an index or id that does not
    /// resolve.
    pub fn read(bytes: &[u8]) -> Result<Profile, ReadError> {
        let raw = if bytes.starts_with(&GZIP_MAGIC) {
            let mut out = Vec::new();
            GzDecoder::new(bytes).read_to_end(&mut out)?;
            Cow::Owned(out)
        } else {
            Cow::Borrowed(bytes)
        };
        Profile::from_pprof(&pprof::Profile::decode(&*raw)?)
    }

    /// The profile of a decoded message.
    pub(crate) fn from_pprof(msg: &pprof::Profile) -> Result<Profile, ReadError> {
        Decoder::new(msg)?.profile()
    }
}

/// A decoded message with its id indexes.
struct Decoder<'a> {
    msg: &'a pprof::Profile,
    functions: BTreeMap<u64, &'a pprof::Function>,
    locations: BTreeMap<u64, &'a pprof::Location>,
}

impl<'a> Decoder<'a> {
    fn new(msg: &'a pprof::Profile) -> Result<Decoder<'a>, ReadError> {
        if msg.string_table.first().map(String::as_str) != Some("") {
            return Err(ReadError::StringTable);
        }
        Ok(Decoder {
            msg,
            functions: msg.function.iter().map(|f| (f.id, f)).collect(),
            locations: msg.location.iter().map(|l| (l.id, l)).collect(),
        })
    }

    fn str(&self, index: i64) -> Result<&'a str, ReadError> {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.msg.string_table.get(i))
            .map(String::as_str)
            .ok_or(ReadError::String(index))
    }

    fn string(&self, index: i64) -> Result<String, ReadError> {
        self.str(index).map(str::to_owned)
    }

    fn profile(&self) -> Result<Profile, ReadError> {
        let types = self
            .msg
            .sample_type
            .iter()
            .map(|t| self.sample_type(t))
            .collect::<Result<Vec<_>, _>>()?;
        let default = self.default_type(&types)?;
        let mut p = Profile::with_types(types, default);
        let mut mappings = self.msg.mapping.iter().map(|m| self.mapping(m));
        p.mapping = mappings.next().transpose()?.unwrap_or_default();
        p.other_mappings = mappings.collect::<Result<_, _>>()?;
        p.period_type = self
            .msg
            .period_type
            .as_ref()
            .map(|t| self.sample_type(t))
            .transpose()?;
        p.period = self.msg.period;
        p.drop_frames = self.string(self.msg.drop_frames)?;
        p.keep_frames = self.string(self.msg.keep_frames)?;
        let mut comments = self
            .msg
            .comment
            .iter()
            .map(|&c| self.string(c))
            .collect::<Result<Vec<_>, _>>()?;
        // The first `sim-run=` line is the run; it is no comment of the profile.
        if let Some(i) = comments.iter().position(|c| c.starts_with(RUN_COMMENT)) {
            p.run = comments.remove(i).split_off(RUN_COMMENT.len());
        }
        p.comments = comments;
        p.time_nanos = self.msg.time_nanos;
        p.duration_nanos = self.msg.duration_nanos;
        for s in &self.msg.sample {
            p.add(self.stack(s)?, &s.value)?;
        }
        Ok(p)
    }

    fn sample_type(&self, t: &pprof::ValueType) -> Result<SampleType, ReadError> {
        Ok(SampleType {
            name: self.string(t.r#type)?,
            unit: self.string(t.unit)?,
        })
    }

    /// The column of `default_sample_type`; unset means the last one (profile.proto).
    fn default_type(&self, types: &[SampleType]) -> Result<usize, ReadError> {
        if self.msg.default_sample_type == 0 {
            return Ok(types.len().saturating_sub(1));
        }
        let name = self.str(self.msg.default_sample_type)?;
        types
            .iter()
            .position(|t| t.name == name)
            .ok_or_else(|| ReadError::DefaultType(name.to_owned()))
    }

    fn mapping(&self, m: &pprof::Mapping) -> Result<Mapping, ReadError> {
        Ok(Mapping {
            file: self.string(m.filename)?,
            build_id: self.string(m.build_id)?,
            start: m.memory_start,
            limit: m.memory_limit,
        })
    }

    fn stack(&self, s: &pprof::Sample) -> Result<Stack, ReadError> {
        let mut frames = Vec::new();
        for &id in s.location_id.iter().rev() {
            let location = self.locations.get(&id).ok_or(ReadError::Location(id))?;
            self.push_frames(location, &mut frames)?;
        }
        let labels = s
            .label
            .iter()
            .map(|l| self.label(l))
            .collect::<Result<_, _>>()?;
        Ok(Stack { frames, labels })
    }

    fn push_frames(
        &self,
        location: &pprof::Location,
        frames: &mut Vec<Frame>,
    ) -> Result<(), ReadError> {
        let address = self.address(location)?;
        if location.line.is_empty() {
            frames.push(Frame {
                name: format!("{:#x}", location.address),
                address,
            });
        }
        for line in location.line.iter().rev() {
            let function = self
                .functions
                .get(&line.function_id)
                .ok_or(ReadError::Function(line.function_id))?;
            frames.push(Frame {
                name: self.string(function.name)?,
                address,
            });
        }
        Ok(())
    }

    /// The address of a location in a mapping; `None` without one.
    fn address(&self, location: &pprof::Location) -> Result<Option<u64>, ReadError> {
        if location.mapping_id == 0 {
            return Ok(None);
        }
        if !self.msg.mapping.iter().any(|m| m.id == location.mapping_id) {
            return Err(ReadError::Mapping(location.mapping_id));
        }
        Ok(Some(location.address))
    }

    /// A label with a string index is a string (the writer gives `Str("")` an index of its own, past 0); otherwise a
    /// number, with its unit if the unit string is not empty.
    fn label(&self, label: &pprof::Label) -> Result<Label, ReadError> {
        let unit = self.str(label.num_unit)?;
        let value = if label.str != 0 {
            LabelValue::Str(self.string(label.str)?)
        } else if unit.is_empty() {
            LabelValue::Num(label.num)
        } else {
            LabelValue::Measure {
                value: label.num,
                unit: unit.to_owned(),
            }
        };
        Ok(Label {
            key: self.string(label.key)?,
            value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::profile::tests::sim_profile;

    /// A CPU profile written by Go's `runtime/pprof` (proto/README.md).
    const GO_CPU: &[u8] = include_bytes!("../testdata/go-sample.cpu.pb.gz");

    fn written(p: &Profile) -> Vec<u8> {
        let mut bytes = Vec::new();
        p.write(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn a_written_profile_reads_back_as_the_same_aggregate() {
        let p = sim_profile();
        assert_eq!(Profile::read(&written(&p)).unwrap(), p);
        assert_eq!(
            Profile::read(&p.to_pprof().encode_to_vec()).unwrap(),
            p,
            "uncompressed pprof"
        );
        let empty = Profile::new();
        assert_eq!(Profile::read(&written(&empty)).unwrap(), empty);
    }

    #[test]
    fn a_go_runtime_pprof_profile_is_read() {
        let p = Profile::read(GO_CPU).unwrap();
        let types: Vec<_> = p
            .sample_types()
            .iter()
            .map(|t| (t.name.as_str(), t.unit.as_str()))
            .collect();
        assert_eq!(types, [("samples", "count"), ("cpu", "nanoseconds")]);
        assert_eq!(p.default_type(), 1, "unset: the last sample type");
        assert!(p.mapping.file.ends_with("/sample.bin"));
        assert_eq!((p.mapping.start, p.mapping.limit), (0x40_0000, 0x4b_5000));
        assert_eq!(
            (p.time_nanos, p.duration_nanos),
            (1_506_718_679_257_235_370, 2_002_012_950)
        );
        assert_eq!(p.samples().count(), 76);
        let total: i64 = p.samples().map(|(_, v)| v[0]).sum();
        assert_eq!(total, 176, "1.76 s of CPU in the 2.0 s window");
    }

    #[test]
    fn go_stacks_are_root_first_with_inlined_lines_caller_first() {
        let p = Profile::read(GO_CPU).unwrap();
        let cpu_is_samples_times_period = p.samples().all(|(_, v)| v[1] == v[0] * 10_000_000);
        assert!(
            cpu_is_samples_times_period,
            "cpu = samples x the 10 ms period"
        );
        let roots_first = p.samples().all(|(stack, _)| {
            let root: Vec<_> = stack
                .frames
                .iter()
                .take(3)
                .map(|f| f.name.as_str())
                .collect();
            root == ["runtime.main", "main.main", "main.busyLoop"]
                && stack.frames.iter().all(|f| f.address.is_some())
        });
        assert!(roots_first);
        let inlined = Stack {
            frames: [
                ("runtime.main", 4_366_188),
                ("main.main", 4_932_316),
                ("main.busyLoop", 4_932_645),
                ("runtime.mapiternext", 4_233_790),
                ("runtime.(*bmap).overflow", 4_233_790),
                ("runtime.add", 4_233_790),
            ]
            .map(|(name, address)| Frame::at(name, address))
            .into(),
            labels: Vec::new(),
        };
        assert_eq!(
            p.values(&inlined),
            Some(&[1, 10_000_000][..]),
            "inlined lines caller first"
        );
    }

    /// A message with one sample of one location (mapping 1) whose lines are `lines` (function ids).
    fn message(lines: &[u64]) -> pprof::Profile {
        let strings = ["", "cpu", "ns", "f1", "f2", "bin"];
        pprof::Profile {
            sample_type: vec![pprof::ValueType { r#type: 1, unit: 2 }],
            sample: vec![pprof::Sample {
                location_id: vec![1],
                value: vec![5],
                label: Vec::new(),
            }],
            mapping: vec![pprof::Mapping {
                id: 1,
                filename: 5,
                ..pprof::Mapping::default()
            }],
            location: vec![pprof::Location {
                id: 1,
                mapping_id: 1,
                address: 0x40,
                line: lines
                    .iter()
                    .map(|&function_id| pprof::Line {
                        function_id,
                        ..pprof::Line::default()
                    })
                    .collect(),
                is_folded: false,
            }],
            function: vec![
                pprof::Function {
                    id: 1,
                    name: 3,
                    ..pprof::Function::default()
                },
                pprof::Function {
                    id: 2,
                    name: 4,
                    ..pprof::Function::default()
                },
            ],
            string_table: strings.map(String::from).into(),
            ..pprof::Profile::default()
        }
    }

    fn frames(msg: &pprof::Profile) -> Vec<Frame> {
        let p = Profile::from_pprof(msg).unwrap();
        let (stack, _) = p.samples().next().unwrap();
        stack.frames.clone()
    }

    #[test]
    fn a_location_without_lines_is_named_by_its_address_and_one_without_mapping_has_none() {
        assert_eq!(
            frames(&message(&[2, 1])),
            [Frame::at("f1", 0x40), Frame::at("f2", 0x40)]
        );
        assert_eq!(frames(&message(&[])), [Frame::at("0x40", 0x40)]);
        let mut unmapped = message(&[1]);
        unmapped.location[0].mapping_id = 0;
        unmapped.mapping.clear();
        assert_eq!(frames(&unmapped), [Frame::named("f1")]);
        assert_eq!(
            Profile::from_pprof(&unmapped).unwrap().mapping,
            Mapping::default()
        );
    }

    #[test]
    fn the_default_sample_type_is_found_by_name() {
        let mut msg = message(&[1]);
        msg.default_sample_type = 1;
        assert_eq!(Profile::from_pprof(&msg).unwrap().default_type(), 0);
        msg.default_sample_type = 3;
        assert!(
            matches!(Profile::from_pprof(&msg), Err(ReadError::DefaultType(name)) if name == "f1")
        );
        msg.sample_type.clear();
        msg.sample.clear();
        msg.default_sample_type = 0;
        assert_eq!(
            Profile::from_pprof(&msg).unwrap().default_type(),
            0,
            "no sample types"
        );
    }

    /// Breaks one field of a valid message.
    type Break = fn(&mut pprof::Profile);

    fn read_error(break_it: Break) -> String {
        let mut msg = message(&[1]);
        break_it(&mut msg);
        Profile::from_pprof(&msg).unwrap_err().to_string()
    }

    #[test]
    fn string_indexes_outside_the_table_are_errors() {
        let cases: [Break; 10] = [
            |m| m.sample_type[0].r#type = 99,
            |m| m.sample_type[0].unit = 99,
            |m| m.default_sample_type = 99,
            |m| m.mapping[0].filename = 99,
            |m| m.mapping[0].build_id = 99,
            |m| m.comment.push(99),
            |m| m.function[0].name = 99,
            |m| {
                m.sample[0].label.push(pprof::Label {
                    key: 99,
                    ..pprof::Label::default()
                });
            },
            |m| {
                m.sample[0].label.push(pprof::Label {
                    key: 1,
                    str: 99,
                    ..pprof::Label::default()
                });
            },
            |m| m.sample_type[0].unit = -1,
        ];
        let errors = cases.map(read_error);
        assert!(
            errors[..9]
                .iter()
                .all(|e| e == "string index 99 outside the string table"),
            "{errors:?}"
        );
        assert_eq!(errors[9], "string index -1 outside the string table");
    }

    #[test]
    fn string_indexes_of_the_period_filters_other_mappings_and_label_units_are_checked() {
        let cases: [Break; 5] = [
            |m| {
                m.mapping.push(pprof::Mapping {
                    id: 2,
                    filename: 99,
                    ..pprof::Mapping::default()
                });
            },
            |m| {
                m.period_type = Some(pprof::ValueType {
                    r#type: 99,
                    unit: 0,
                });
            },
            |m| m.drop_frames = 99,
            |m| m.keep_frames = 99,
            |m| {
                m.sample[0].label.push(pprof::Label {
                    key: 1,
                    num: 1,
                    num_unit: 99,
                    ..pprof::Label::default()
                });
            },
        ];
        for case in cases {
            assert_eq!(read_error(case), "string index 99 outside the string table");
        }
    }

    #[test]
    fn a_bad_string_table_ids_that_do_not_resolve_and_bad_values_are_errors() {
        let cases: [(Break, &str); 6] = [
            (
                |m| m.string_table.clear(),
                "string_table[0] must be the empty string",
            ),
            (
                |m| m.string_table[0] = "x".into(),
                "string_table[0] must be the empty string",
            ),
            (
                |m| m.sample[0].location_id.push(99),
                "unknown location id 99",
            ),
            (
                |m| m.location[0].line[0].function_id = 99,
                "unknown function id 99",
            ),
            (|m| m.location[0].mapping_id = 99, "unknown mapping id 99"),
            (
                |m| m.sample[0].value.push(1),
                "sample has 2 values, the profile has 1 sample types",
            ),
        ];
        for (break_it, error) in cases {
            assert_eq!(read_error(break_it), error);
        }
    }

    #[test]
    fn labels_read_back_with_their_kind() {
        let mut msg = message(&[1]);
        msg.sample[0].label = vec![
            pprof::Label {
                key: 3,
                str: 4,
                ..pprof::Label::default()
            },
            pprof::Label {
                key: 4,
                num: 7,
                ..pprof::Label::default()
            },
        ];
        let p = Profile::from_pprof(&msg).unwrap();
        let (stack, _) = p.samples().next().unwrap();
        let str_label = Label {
            key: "f1".into(),
            value: LabelValue::Str("f2".into()),
        };
        assert_eq!(
            stack.labels,
            [
                str_label,
                Label {
                    key: "f2".into(),
                    value: LabelValue::Num(7)
                }
            ]
        );
    }

    #[test]
    fn a_go_profile_keeps_its_period_and_survives_a_round_trip() {
        let p = Profile::read(GO_CPU).unwrap();
        assert_eq!(
            p.period_type,
            Some(SampleType {
                name: "cpu".into(),
                unit: "nanoseconds".into()
            })
        );
        assert_eq!(p.period, 10_000_000);
        assert_eq!(Profile::read(&written(&p)).unwrap(), p);
    }

    #[test]
    fn period_filters_mappings_and_label_units_round_trip() {
        let mut p = sim_profile();
        p.period_type = Some(SampleType {
            name: "host_ns".into(),
            unit: "nanoseconds".into(),
        });
        p.period = 1_000;
        p.drop_frames = "^runtime\\.".into();
        p.keep_frames = "runtime\\.main".into();
        p.other_mappings = vec![
            Mapping {
                file: "libc.so".into(),
                build_id: "ab".into(),
                start: 0x7f00_0000,
                limit: 0x7f10_0000,
            },
            Mapping::default(),
        ];
        let mut stack = Stack {
            frames: vec![Frame::named("framework")],
            labels: Vec::new(),
        };
        for (key, value) in [
            ("empty", LabelValue::Str(String::new())),
            ("zero", LabelValue::Num(0)),
            (
                "size",
                LabelValue::Measure {
                    value: 4096,
                    unit: "bytes".into(),
                },
            ),
        ] {
            stack.labels.push(Label {
                key: key.into(),
                value,
            });
        }
        p.add(stack, &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(Profile::read(&written(&p)).unwrap(), p);
        let msg = p.to_pprof();
        assert_eq!(
            msg.string_table.iter().filter(|s| s.is_empty()).count(),
            2,
            "string 0 and one shared empty label value"
        );
    }

    #[test]
    fn the_run_mark_survives_the_file_and_is_no_comment() {
        let mut p = sim_profile();
        p.run = "1761609600000000000-3".into();
        let back = Profile::read(&written(&p)).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.comments, sim_profile().comments);
        let mut same = back.clone();
        same.merge(&p).unwrap();
        let mut other = sim_profile();
        other.run = "other".into();
        assert!(Profile::read(&written(&other)).unwrap().merge(&p).is_err());
        assert_eq!(Profile::read(&written(&sim_profile())).unwrap().run, "");
    }

    #[test]
    fn a_unit_naming_the_empty_string_is_no_unit() {
        let mut msg = message(&[1]);
        msg.string_table.push(String::new());
        msg.sample[0].label = vec![pprof::Label {
            key: 3,
            num: 5,
            num_unit: 6,
            ..pprof::Label::default()
        }];
        let p = Profile::from_pprof(&msg).unwrap();
        let (stack, _) = p.samples().next().unwrap();
        assert_eq!(stack.labels[0].value, LabelValue::Num(5));
    }

    #[test]
    fn broken_gzip_and_non_pprof_bytes_are_errors() {
        let mut gz = written(&sim_profile());
        gz.truncate(gz.len() / 2);
        let err = Profile::read(&gz).unwrap_err();
        assert!(format!("{err:?}").starts_with("Gzip("));
        assert!(err.to_string().starts_with("gzip: "));
        let err = Profile::read(&[0xff]).unwrap_err();
        assert!(format!("{err:?}").starts_with("Decode("));
        assert!(err.to_string().starts_with("not a pprof profile: "));
    }

    #[test]
    fn duplicate_samples_of_another_writer_are_summed() {
        let mut msg = message(&[1]);
        msg.sample.push(msg.sample[0].clone());
        let p = Profile::from_pprof(&msg).unwrap();
        let stack = Stack {
            frames: vec![Frame::at("f1", 0x40)],
            labels: Vec::new(),
        };
        assert_eq!(p.values(&stack), Some(&[10][..]));
        assert_eq!(p.samples().count(), 1);
    }

    fn add(p: &mut Profile, frames: Vec<Frame>, v: i64) {
        p.add(
            Stack {
                frames,
                labels: Vec::new(),
            },
            &[v, v, v, v, v, v],
        )
        .unwrap();
    }

    /// A profile of the shape of profiling.md "Performance": 2.5 k blocks × (1 time + 4 fast counts), 300 slow-path
    /// PCs × 5 layers, 50 models × 20 handlers.
    fn estimated_size_profile() -> Profile {
        let mut p = sim_profile();
        for b in 0..2_500u64 {
            let root = Frame::at(format!("guest:f{}", b / 8), 0x0800_0000 + 16 * b);
            add(
                &mut p,
                vec![root.clone(), Frame::named("jit")],
                1_000 + i64::try_from(b).unwrap(),
            );
            for kind in ["load ram", "load flash", "store ram", "store flash"] {
                let fast = Frame::named(format!("fast {kind}"));
                add(&mut p, vec![root.clone(), Frame::named("jit"), fast], 7);
            }
        }
        for s in 0..300u64 {
            let root = Frame::at(format!("guest:f{}", s % 100), 0x0800_8000 + 4 * s);
            for layer in ["lookup", "middleware", "gate", "policy", "dynamic"] {
                let reg = Frame::named(format!("reg:soc.m{}.R{} r", s % 50, s % 7));
                let layer = Frame::named(format!("layer:{layer}"));
                add(
                    &mut p,
                    vec![root.clone(), Frame::named("mmio"), reg, layer],
                    300,
                );
            }
        }
        for m in 0..50 {
            for h in 0..20 {
                let model = Frame::named(format!("model:soc.m{m}::timer#{h}"));
                add(&mut p, vec![Frame::named("guest:(time)"), model], 5);
            }
        }
        p
    }

    #[test]
    fn a_profile_of_the_estimated_size_stays_small() {
        // profiling.md "Performance": ≲ 20 k samples ≈ 100-250 KB gzipped.
        let p = estimated_size_profile();
        assert!(p.samples().count() > 14_000);
        let size = written(&p).len();
        assert!(
            size < 250 * 1024,
            "{size} bytes gzipped (measured 2026-10-28: 85 435)"
        );
    }
}
