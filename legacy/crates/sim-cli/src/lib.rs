//! The `sim` command line (profiling.md "Command line and library"): `sim profile show <file> [--view <view>]` renders
//! a profile written by `--profile` (or any pprof file) as text; `--help` prints the help text. The future home of `sim
//! run` (specs/planned/usage.md).
#![forbid(unsafe_code)]

use std::io;

use sim_profile::{Profile, View, render, render_diff};

/// What a `sim` command printed and how it ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Output {
    /// The process exit status: 0, or 2 for a bad command line or an unreadable profile.
    pub code: u8,
    /// The command's result.
    pub stdout: String,
    /// The command's messages.
    pub stderr: String,
}

impl Output {
    fn failed(stderr: String) -> Output {
        Output {
            code: 2,
            stdout: String::new(),
            stderr,
        }
    }
}

const USAGE: &str = "usage: sim profile show <file> [--view <view>] [--diff <other>]\n";

/// The option that prints the help text ([`help`]) instead of running the command, wherever it stands.
const HELP: &str = "--help";

/// The `--help` text (docs/reference/cli.md): the usage line, what the command does, its options (`--view` with the
/// view names of [`View::NAMES`], and `--diff`), and the exit status.
fn help() -> String {
    let views = View::NAMES.map(|(n, _)| n).join(", ");
    format!(
        "Usage: sim profile show <file> [--view <view>] [--diff <other>]\n\
         \n\
         Show a profile written by --profile (or any pprof file) as text.\n\
         \n\
         Options:\n\
         \x20 --view <view>   The view to show: {views} (default: summary).\n\
         \x20                 --view=<view> is the same.\n\
         \x20 --diff <other>  Show <other> against <file>: the diff view.\n\
         \x20                 --diff=<other> is the same.\n\
         \n\
         Exit status: 0, or 2 for a bad command line or an unreadable profile.\n"
    )
}

/// What `sim profile show` was asked to show.
#[derive(Debug, PartialEq)]
enum Show<'a> {
    /// One view of a profile.
    View(&'a str, View),
    /// View 8: the second file against the first.
    Diff(&'a str, &'a str),
}

/// The value of the option `name` (`--name <value>` or `--name=<value>`) if `arg` is it; `""` if the value is missing.
fn option_value<'a>(
    arg: &'a str,
    name: &str,
    rest: &mut std::slice::Iter<'a, String>,
) -> Option<&'a str> {
    match arg.strip_prefix(name)?.strip_prefix('=') {
        Some(value) => Some(value),
        None if arg == name => Some(rest.next().map_or("", String::as_str)),
        None => None,
    }
}

/// The file (the one argument that is not an option), `--view` (a view of [`View::NAMES`] or `diff`) and
/// `--diff <other>`; `--diff` alone selects the diff view.
fn show_options(options: &[String]) -> Result<Show<'_>, String> {
    let (mut file, mut view, mut other) = (None, None, None);
    let mut args = options.iter();
    while let Some(arg) = args.next() {
        if let Some(name) = option_value(arg, "--view", &mut args) {
            view = Some(name);
        } else if let Some(path) = option_value(arg, "--diff", &mut args) {
            other = Some(path);
        } else if arg.starts_with("--") {
            return Err(format!("sim: unknown option {arg}\n{USAGE}"));
        } else if file.is_some() {
            return Err(USAGE.to_owned());
        } else {
            file = Some(arg.as_str());
        }
    }
    let file = file.ok_or_else(|| USAGE.to_owned())?;
    match (view, other) {
        (None | Some("diff"), Some(other)) => Ok(Show::Diff(file, other)),
        (Some("diff"), None) => Err(format!("sim: --view diff needs --diff <other>\n{USAGE}")),
        (Some(name), Some(_)) => Err(format!("sim: --diff shows the diff view, not '{name}'\n")),
        (Some(name), None) => View::parse(name)
            .map(|v| Show::View(file, v))
            .ok_or_else(|| unknown_view(name)),
        (None, None) => Ok(Show::View(file, View::Summary)),
    }
}

fn unknown_view(name: &str) -> String {
    let known = View::NAMES.map(|(n, _)| n).join(", ");
    format!("sim: unknown view '{name}' (known: {known}, diff)\n")
}

/// The profile in `file`, or the message why not.
fn load(file: &str, read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Result<Profile, String> {
    read(file)
        .map_err(|e| e.to_string())
        .and_then(|bytes| Profile::read(&bytes).map_err(|e| e.to_string()))
        .map_err(|message| format!("sim: {file}: {message}\n"))
}

/// Runs `sim` with `args` (without the program name), reading files with `read`. With `--help` among `args` it
/// prints the help text and reads nothing.
pub fn sim(args: &[String], read: &dyn Fn(&str) -> io::Result<Vec<u8>>) -> Output {
    if args.iter().any(|a| a == HELP) {
        return Output {
            code: 0,
            stdout: help(),
            stderr: String::new(),
        };
    }
    let [profile, show, options @ ..] = args else {
        return Output::failed(USAGE.to_owned());
    };
    if (profile.as_str(), show.as_str()) != ("profile", "show") {
        return Output::failed(USAGE.to_owned());
    }
    let shown = show_options(options).and_then(|show| match show {
        Show::View(file, view) => Ok(render(&load(file, read)?, view, file)),
        Show::Diff(file, other) => {
            let (base, new) = (load(file, read)?, load(other, read)?);
            Ok(render_diff(&base, &new, [file, other]))
        }
    });
    match shown {
        Ok(stdout) => Output {
            code: 0,
            stdout,
            stderr: String::new(),
        },
        Err(message) => Output::failed(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signed-off help text.
    const SIGNED_OFF: &str = "\
Usage: sim profile show <file> [--view <view>] [--diff <other>]

Show a profile written by --profile (or any pprof file) as text.

Options:
  --view <view>   The view to show: summary, mmio, models, irq, memory (default: summary).
                  --view=<view> is the same.
  --diff <other>  Show <other> against <file>: the diff view.
                  --diff=<other> is the same.

Exit status: 0, or 2 for a bad command line or an unreadable profile.
";

    fn run(args: &[&str]) -> Output {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        sim(&args, &|f| Err(io::Error::other(format!("read {f}"))))
    }

    #[test]
    fn d89a_help_prints_the_signed_off_text_on_stdout_with_status_0() {
        let out = run(&["--help"]);
        assert_eq!(out.stdout, SIGNED_OFF);
        assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    }

    #[test]
    fn d89b_help_wins_over_the_other_arguments_and_reads_nothing() {
        for args in [
            &["profile", "show", "--help"][..],
            &["profile", "show", "p.pb.gz", "--help"],
            &["profile", "--help"],
            &["--help", "profile", "show", "p.pb.gz", "--view=nope"],
        ] {
            let out = run(args);
            let got = (out.code, out.stdout.as_str(), out.stderr.as_str());
            assert_eq!(got, (0, SIGNED_OFF, ""), "{args:?}");
        }
    }

    #[test]
    fn d89a_the_help_names_the_views_and_the_default_of_the_parser() {
        let names = View::NAMES.map(|(n, _)| n).join(", ");
        assert!(help().contains(&format!("show: {names} (default: summary)")));
        assert_eq!(
            show_options(&["p".to_owned()]),
            Ok(Show::View("p", View::Summary))
        );
        assert_eq!(View::parse("summary"), Some(View::Summary));
    }

    #[test]
    fn d89b_without_help_a_bad_command_line_prints_the_usage_with_status_2() {
        let out = run(&["profile"]);
        assert_eq!((out.code, out.stderr.as_str()), (2, USAGE));
        let out = run(&["profile", "show", "p.pb.gz"]);
        assert_eq!(
            (out.code, out.stderr.as_str()),
            (2, "sim: p.pb.gz: read p.pb.gz\n")
        );
    }
}
