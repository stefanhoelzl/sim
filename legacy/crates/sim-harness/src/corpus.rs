//! Corpus loader check: what the loader makes of each firmware ELF, one JSON line per file.
//!
//! The full run (`./x gate`, statement 3) runs the `load-elf` binary on every corpus ELF and
//! compares the lines with the corpus manifests, whose entry points and program headers `corpus/build.py`
//! reads with its own ELF parser.

use std::io::{self, Write};

use serde::Serialize;
use sim_loader::Image;

const USAGE: &str = "usage: load-elf <firmware.elf>...";

/// One loaded segment of an [`Image`].
#[derive(Serialize)]
struct SegmentSummary {
    /// Load address.
    paddr: u32,
    /// Bytes taken from the file.
    filesz: u32,
    /// Bytes written at `paddr` (file bytes, then zeros).
    size: u32,
}

/// Entry point and segments of an [`Image`].
#[derive(Serialize)]
struct ImageSummary {
    /// ELF entry point.
    entry: u32,
    /// Loaded segments by load address.
    segments: Vec<SegmentSummary>,
}

impl ImageSummary {
    fn of(image: &Image) -> Self {
        let segments = image
            .segments()
            .iter()
            .map(|s| SegmentSummary {
                paddr: s.paddr().get(),
                filesz: u32::try_from(s.data().len()).unwrap_or(u32::MAX),
                size: s.size(),
            })
            .collect();
        Self {
            entry: image.entry().get(),
            segments,
        }
    }
}

/// The result for one file.
#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Loaded {
    Image(ImageSummary),
    Error(String),
}

#[derive(Serialize)]
struct Line<'a> {
    path: &'a str,
    #[serde(flatten)]
    loaded: Loaded,
}

/// The `load-elf` command line.
///
/// Loads every file in `paths` (`read` reads one) and writes one JSON line
/// per file to `out`: `{"path", "image": {"entry", "segments": [{"paddr", "filesz", "size"}]}}` or
/// `{"path", "error"}`.
///
/// Returns the exit code: 0 every file loaded, 1 some did not, 2 usage (no paths).
///
/// # Errors
/// Writing to `out` failed.
pub fn cli(
    paths: &[String],
    read: &dyn Fn(&str) -> io::Result<Vec<u8>>,
    out: &mut dyn Write,
) -> io::Result<u8> {
    if paths.is_empty() {
        writeln!(out, "{USAGE}")?;
        return Ok(2);
    }
    let mut code = 0;
    for path in paths {
        let loaded = read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| Image::from_elf(&bytes).map_err(|e| e.to_string()))
            .map_or_else(Loaded::Error, |image| {
                Loaded::Image(ImageSummary::of(&image))
            });
        if matches!(loaded, Loaded::Error(_)) {
            code = 1;
        }
        serde_json::to_writer(&mut *out, &Line { path, loaded })
            .map_err(io::Error::from)
            .and_then(|()| writeln!(out))?;
    }
    Ok(code)
}

#[cfg(test)]
mod tests {
    use sim_loader::test_elf::{EM_ARM, ElfBuilder, Ph};

    use super::*;

    fn elf() -> Vec<u8> {
        let mut b = ElfBuilder::new(EM_ARM);
        b.entry = 0x0800_0009;
        b.phs = vec![
            Ph::load(0x0800_0000, 0x0800_0000, &[1, 2, 3, 4], 4),
            Ph::load(0x2000_0000, 0x0800_0004, &[5, 6], 8), // .data image in flash: file bytes only
            Ph::load(0x2000_0008, 0x2000_0008, &[], 16),    // .bss in place
        ];
        b.build()
    }

    fn run(paths: &[&str]) -> (u8, String) {
        let files = |p: &str| match p {
            "ok.elf" => Ok(elf()),
            "bad.elf" => Ok(b"not an elf".to_vec()),
            _ => Err(io::ErrorKind::NotFound.into()),
        };
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_string()).collect();
        let mut out = Vec::new();
        let code = cli(&paths, &files, &mut out).unwrap();
        (code, String::from_utf8(out).unwrap())
    }

    #[test]
    fn one_json_line_per_file() {
        let (code, out) = run(&["ok.elf"]);
        assert_eq!(code, 0);
        assert_eq!(
            out,
            concat!(
                r#"{"path":"ok.elf","image":{"entry":134217737,"segments":["#,
                r#"{"paddr":134217728,"filesz":4,"size":4},"#,
                r#"{"paddr":134217732,"filesz":2,"size":2},"#,
                r#"{"paddr":536870920,"filesz":0,"size":16}]}}"#,
                "\n"
            )
        );
    }

    #[test]
    fn load_and_read_errors_are_lines_and_exit_1() {
        let (code, out) = run(&["bad.elf", "missing.elf", "ok.elf"]);
        assert_eq!(code, 1);
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[0].starts_with(r#"{"path":"bad.elf","error":"malformed"#),
            "{out}"
        );
        assert_eq!(
            lines[1],
            r#"{"path":"missing.elf","error":"entity not found"}"#
        );
        assert!(lines[2].starts_with(r#"{"path":"ok.elf","image""#));
    }

    #[test]
    fn no_paths_is_usage() {
        assert_eq!(run(&[]), (2, format!("{USAGE}\n")));
    }

    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_errors_are_returned() {
        let read = |_: &str| Ok(elf());
        assert!(cli(&[], &read, &mut Closed).is_err());
        assert!(cli(&["ok.elf".into()], &read, &mut Closed).is_err());
        assert!(Closed.flush().is_ok());
    }
}
