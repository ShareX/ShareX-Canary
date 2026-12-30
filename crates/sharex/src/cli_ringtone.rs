//! `sharex ringtone`: finds the best ringtone in a song or a video and saves it, without a window. For scripts and agents.
//!
//! ```text
//!   sharex ringtone <file> [--limit <30|40>] [--pick <1-3>] [--output <file.m4r>] [--json]
//! ```
//!
//! Without `--output` it only says what it found.

use serde_json::json;
use sharex_audio_editor::export::{ExportSettings, Format, Outcome, export};
use sharex_audio_editor::library::{Library, probe};
use sharex_audio_editor::measure::Measures;
use sharex_audio_editor::model::Project;
use sharex_audio_editor::ringtone::{Found, LIMITS, Part, find, longest};
use sharex_audio_editor::time::Time;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub(crate) const USAGE: &str = "sharex ringtone <file> [--limit <30|40>] [--pick <1-3>] [--output <file.m4r>] [--json]

Finds the parts of a song or a video that repeat best as a ringtone, at most one second shorter than the limit.
  --limit   The longest ringtone the phone takes, in seconds: 30 (default) or 40.
  --pick    Which of the parts found is saved. The best is 1 (default).
  --output  Saves the part as an iPhone ringtone, and replaces that file if it is there. The source file is never changed.
  --json    Prints what was found as JSON.";

#[derive(Debug, PartialEq)]
struct Options {
    file: PathBuf,
    limit: u32,
    pick: usize,
    output: Option<PathBuf>,
    json: bool,
}

impl Options {
    fn read(args: &[String]) -> Result<Self, String> {
        let (mut file, mut limit, mut pick, mut output, mut json) =
            (None, LIMITS[0], 1, None, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--limit" => {
                    limit = value()?
                        .parse()
                        .ok()
                        .filter(|l| LIMITS.contains(l))
                        .ok_or("--limit is 30 or 40")?
                }
                "--pick" => {
                    pick = value()?
                        .parse()
                        .ok()
                        .filter(|p| *p >= 1)
                        .ok_or("--pick is a number from 1")?
                }
                "--output" | "-o" => output = Some(PathBuf::from(value()?)),
                "--json" => json = true,
                a if a.starts_with('-') => return Err(format!("unknown option {a}")),
                a if file.is_none() => file = Some(PathBuf::from(a)),
                a => return Err(format!("only one file at a time: {a}")),
            }
        }
        let file = file.ok_or("no file was given")?;
        if output
            .as_ref()
            .is_some_and(|o| !o.extension().is_some_and(|e| e.eq_ignore_ascii_case("m4r")))
        {
            return Err("--output has to end in .m4r".into());
        }
        Ok(Self {
            file,
            limit,
            pick,
            output,
            json,
        })
    }
}

/// Runs it when the command line asks for it. Gives the exit code: 0, 1 for a wrong command line or a failure, and 2 when
/// there is no ringtone in the file.
pub fn try_run(args: &[String]) -> Option<i32> {
    let verb = crate::cli_routes::verb_index(args)?;
    if args[verb] != "ringtone" || crate::cli_routes::is_switch_value(args, verb) {
        return None;
    }
    let rest = &args[verb + 1..];
    if rest.iter().any(|a| a == "--help" || a == "-h") {
        println!("Usage: {USAGE}");
        return Some(0);
    }
    let options = match Options::read(rest) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\n\nUsage: {USAGE}");
            return Some(1);
        }
    };
    Some(run(&options).unwrap_or_else(|e| {
        eprintln!("{}: {e:#}", options.file.display());
        1
    }))
}

fn run(options: &Options) -> Result<i32, Box<dyn std::error::Error>> {
    let (source, rate) = probe(&options.file)?;
    let mut project = Project::default();
    project.set_rate(Project::usual_rate(rate));
    let source = project.add_source(source);
    let track = project.add_track(String::new());
    let clip = project.new_clip(source).ok_or("the file has no sound")?;
    project.insert(track, clip, Time::ZERO);
    let project = Arc::new(project);
    let (library, measures) = (Arc::new(Library::new(|| {})), Arc::new(Measures::default()));
    let never = AtomicBool::new(false);
    let nothing = |status: &str, text: &str| {
        if options.json {
            println!("{}", json!({ "status": status, "parts": [] }));
        }
        eprintln!("{text}");
        Ok(2)
    };
    let parts = match find(
        &project,
        &library,
        &measures,
        longest(options.limit),
        &never,
        |_| {},
    )? {
        Found::Parts(parts) => parts,
        Found::Silent => return nothing("silent", "The file is silent."),
        Found::TooShort | Found::Cancelled => {
            return nothing("too-short", "The file is too short for a ringtone.");
        }
    };
    let part = parts
        .get(options.pick - 1)
        .ok_or_else(|| format!("only {} found", parts.len()))?;
    let status = if parts[0].loops { "loop" } else { "phrase" };
    if !options.json {
        if status == "phrase" {
            println!(
                "No clean loop was found. This is a good part between two quiet places, with short fades."
            );
        }
        for (n, p) in parts.iter().enumerate() {
            println!(
                "{}: {:.3} s to {:.3} s, {:.3} s long (join {:.0}%, quiet cuts {:.0}%, strength {:.0}%)",
                n + 1,
                p.from.seconds(),
                p.to.seconds(),
                p.length().seconds(),
                p.join * 100.0,
                p.quiet * 100.0,
                p.strength * 100.0
            );
        }
    }
    let mut saved = None;
    if let Some(output) = &options.output {
        let mut project = (*project).clone();
        project.use_ringtone(part);
        let range = project.ringtone.map(|r| (r.from, r.to));
        let settings = ExportSettings {
            format: Format::M4r,
            range,
            ..Default::default()
        };
        if export(
            &Arc::new(project),
            &library,
            &measures,
            &settings,
            output,
            &never,
            |_| {},
        )? == Outcome::Saved
        {
            saved = Some(output);
        }
    }
    // Only now is it known whether the file was saved.
    if options.json {
        println!(
            "{}",
            json!({ "status": status, "parts": parts.iter().map(describe).collect::<Vec<_>>(), "saved": saved })
        );
    } else if let Some(output) = saved {
        println!("Saved part {} to {}", options.pick, output.display());
    }
    Ok(0)
}

fn describe(p: &Part) -> serde_json::Value {
    let round = |v: f32| (f64::from(v) * 1000.0).round() / 1000.0;
    json!({
        "start": p.from.seconds(), "end": p.to.seconds(), "length": p.length().seconds(), "loops": p.loops,
        "join": round(p.join), "quiet": round(p.quiet), "strength": round(p.strength),
        "fadeIn": p.fade_in.seconds(), "fadeOut": p.fade_out.seconds(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &str) -> Result<Options, String> {
        Options::read(
            &args
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn the_options_are_read() {
        assert_eq!(
            read("a.mp3").unwrap(),
            Options {
                file: "a.mp3".into(),
                limit: 30,
                pick: 1,
                output: None,
                json: false
            }
        );
        assert_eq!(
            read("--json a.mp3 --limit 40 --pick 2 -o b.m4r").unwrap(),
            Options {
                file: "a.mp3".into(),
                limit: 40,
                pick: 2,
                output: Some("b.m4r".into()),
                json: true
            }
        );
        for wrong in [
            "",
            "a.mp3 b.mp3",
            "a.mp3 --limit 35",
            "a.mp3 --pick 0",
            "a.mp3 -o b.mp3",
            "a.mp3 --limit",
            "a.mp3 --loud",
            "-x",
        ] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn only_its_own_verb_is_taken() {
        let run = |args: &str| {
            try_run(
                &args
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(run("ringtone.mp3"), None);
        assert_eq!(run("-task ringtone"), None);
        assert_eq!(run("ringtone --help"), Some(0));
        assert_eq!(run("ringtone"), Some(1));
    }
}
