//! The `sharexcli` command line. The contract for scripts and agents (see `docs/SHAREXCLI.md`):
//!
//! - stdout holds only the result: a bare URL or a short text, or with `--json` exactly one JSON object.
//! - Exit codes: 0 ok, 1 failed, 2 wrong usage, 3 not configured. Unknown options are errors.
//! - Nothing prompts, opens a window or needs a display. Secrets are read from stdin only and are never printed.

use crate::ops::{self, Context};
use serde_json::{Map, Value, json};
use sharex_destination_extensions::DestinationExtensionRuntime;
use sharex_uploaders::extensions::{self, ExtensionFieldKind};
use sharex_uploaders::instance_secrets::{
    SEALED_MARKER, extract_instance_secrets, load_instance_secrets, save_instance_secrets,
    snapshot_with_secrets_from_config,
};
use sharex_uploaders::instance_validate::validate_target_config;
use sharex_uploaders::instances::DestinationInstance;
use sharex_uploaders::oauth::secrets::{SecretError, SecretStore};
use sharex_uploaders::routes::{FileTypeRouteTable, RouteOutcome, RouteStore, RouteTarget};
use sharex_uploaders::url::url_decode;
use sharex_uploaders::{DataKind, UploaderService};
use std::ffi::OsString;
use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const USAGE: &str = "sharexcli: upload files with ShareX from scripts and agents.

Usage:
  sharexcli upload <file> [options]
  sharexcli upload --text <text> [options]
  sharexcli upload --pipe [options]              (reads stdin)
  sharexcli instance list
  sharexcli instance add <uploader> [name] [--set key=value] [--secret-stdin key]
  sharexcli instance set <instance> [--set key=value] [--secret-stdin key]
  sharexcli instance duplicate <source> [new-name]
  sharexcli instance rename <source> <new-name>
  sharexcli instance remove <instance> [--replace-with <other>]
  sharexcli route list
  sharexcli route set <extension|file-type> <uploader|instance>
  sharexcli route remove <extension|file-type>
  sharexcli route explain [--as-file] <file>
  sharexcli route migrate [--apply | --repair-hotkeys]
  sharexcli providers list
  sharexcli doctor

Upload options:
  --name <name>                  Upload under this file name
  --instance <name-or-id>        Upload to this destination (also --uploader <target>)
  --as-file                      Use the file destination, whatever the extension
  --explain                      Print where the upload would go, and do not upload
  --randomize                    Upload under a random name that keeps the extension
  --no-randomize                 Keep the name (the default)
  --timeout <seconds>            Give up after this long (default 300)

Options of every command:
  --json          Print one JSON object
  --quiet         No warnings on stderr
  --portable, -p  Keep settings in the ShareX folder beside the executable
  --sandbox       Do not write settings or data files
  -h, --help      Print this help
  -V, --version   Print the version

A value that starts with '-' is written with '=', as in --text=-n.

Exit codes: 0 ok, 1 failed, 2 wrong usage, 3 not configured.";

const DEFAULT_TIMEOUT_SECONDS: u64 = 300;

/// Why a command failed: a stable `code` for programs, a message for people, and the exit code.
struct Failure {
    code: &'static str,
    message: String,
    exit: i32,
}

impl Failure {
    fn failed(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), exit: 1 }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self { code: "usage", message: message.into(), exit: 2 }
    }

    fn not_configured(message: impl Into<String>) -> Self {
        Self { code: "not_configured", message: message.into(), exit: 3 }
    }
}

/// What a command reports: the text form, the JSON form and the exit code.
struct Report {
    text: String,
    json: Value,
    exit: i32,
}

impl Report {
    fn ok(text: impl Into<String>, json: Value) -> Self {
        Self { text: text.into(), json, exit: 0 }
    }
}

/// Prints the one result, whether it comes from the command or from the time limit.
struct Emitter {
    json: bool,
    done: AtomicBool,
}

impl Emitter {
    fn emit(&self, result: Result<Report, Failure>) -> i32 {
        if self.done.swap(true, Ordering::SeqCst) {
            // The time limit got here first and is ending the process.
            loop {
                std::thread::park();
            }
        }
        let mut out = std::io::stdout();
        let exit = match result {
            Ok(report) => {
                if self.json {
                    let _ = writeln!(out, "{}", report.json);
                } else if !report.text.is_empty() {
                    let _ = writeln!(out, "{}", report.text);
                }
                report.exit
            }
            Err(failure) => {
                if self.json {
                    let _ = writeln!(out, "{}", json!({ "error": failure.message, "code": failure.code }));
                } else {
                    eprintln!("{}", failure.message);
                }
                failure.exit
            }
        };
        let _ = out.flush();
        exit
    }
}

/// Ends the process with a `timeout` error unless the command reports within `limit`. This also covers a secret store
/// or an extension that never answers.
fn start_time_limit(emitter: &Arc<Emitter>, limit: Duration) {
    let emitter = emitter.clone();
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        if emitter.done.load(Ordering::SeqCst) {
            return;
        }
        let message = format!("The upload did not finish within {} seconds.", limit.as_secs());
        let code = emitter.emit(Err(Failure::failed("timeout", message)));
        std::process::exit(code);
    });
}

#[derive(Default)]
struct Args {
    words: Vec<String>,
    switches: Vec<&'static str>,
    values: Vec<(&'static str, String)>,
}

const SWITCHES: &[&str] = &[
    "--json", "--quiet", "--help", "--version", "--portable", "--sandbox", "--pipe", "--as-file", "--explain",
    "--randomize", "--no-randomize", "--apply", "--repair-hotkeys",
];
const VALUED: &[&str] =
    &["--name", "--text", "--instance", "--uploader", "--set", "--secret-stdin", "--replace-with", "--timeout"];
const GLOBAL: &[&str] = &["--json", "--quiet", "--help", "--version", "--portable", "--sandbox"];

impl Args {
    /// Errors never repeat a value: it may be a secret typed in the wrong place.
    fn parse(raw: &[String]) -> Result<Self, Failure> {
        let mut args = Self::default();
        let mut rest = raw.iter();
        let mut literal = false;
        while let Some(arg) = rest.next() {
            if literal || arg == "-" || !arg.starts_with('-') {
                args.words.push(arg.clone());
                continue;
            }
            if arg == "--" {
                literal = true;
                continue;
            }
            let (name, attached) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (arg.as_str(), None),
            };
            let name = match name {
                "-h" | "-?" => "--help",
                "-V" => "--version",
                "-p" | "-portable" => "--portable",
                "-sandbox" => "--sandbox",
                other => other,
            };
            if let Some(switch) = SWITCHES.iter().find(|s| **s == name) {
                if attached.is_some() {
                    return Err(Failure::usage(format!("{switch} takes no value.")));
                }
                args.switches.push(switch);
            } else if let Some(option) = VALUED.iter().find(|s| **s == name) {
                let value = match attached {
                    Some(value) => value,
                    None => match rest.next() {
                        // The next option is not this one's value: acting on it could upload by mistake.
                        Some(next) if next == "-" || !next.starts_with('-') => next.clone(),
                        _ => {
                            return Err(Failure::usage(format!(
                                "{option} needs a value. For a value that starts with '-', write {option}=<value>."
                            )));
                        }
                    },
                };
                if *option != "--set" && args.value(option).is_some() {
                    return Err(Failure::usage(format!("{option} was given twice.")));
                }
                args.values.push((option, value));
            } else {
                // Only the part that looks like an option name is repeated.
                let shown: String = name.chars().take_while(|c| *c == '-' || c.is_ascii_alphabetic()).take(30).collect();
                return Err(Failure::usage(format!("Unknown option '{shown}'. See sharexcli --help.")));
            }
        }
        Ok(args)
    }

    fn has(&self, switch: &str) -> bool {
        self.switches.contains(&switch)
    }

    fn value(&self, option: &str) -> Option<&str> {
        self.values.iter().find(|(o, _)| *o == option).map(|(_, v)| v.as_str())
    }

    /// Refuses options the command does not have.
    fn allow(&self, command: &str, options: &[&str]) -> Result<(), Failure> {
        let used = self.switches.iter().copied().chain(self.values.iter().map(|(o, _)| *o));
        for option in used {
            if !GLOBAL.contains(&option) && !options.contains(&option) {
                return Err(Failure::usage(format!("{option} is not an option of 'sharexcli {command}'.")));
            }
        }
        Ok(())
    }

    /// The words after the command, which must number between `min` and `max`.
    fn operands(&self, skip: usize, min: usize, max: usize, usage: &str) -> Result<&[String], Failure> {
        let operands = &self.words[skip.min(self.words.len())..];
        if operands.len() < min || operands.len() > max {
            return Err(Failure::usage(format!("Usage: sharexcli {usage}")));
        }
        Ok(operands)
    }

    /// The settings switches, in the form `AppPaths` reads.
    fn location(&self) -> Vec<String> {
        self.switches.iter().filter(|s| matches!(**s, "--portable" | "--sandbox")).map(|s| s.to_string()).collect()
    }
}

/// Runs `sharexcli` with `args` (without the program name) and returns the exit code.
pub fn run(args: Vec<OsString>) -> i32 {
    let raw: Result<Vec<String>, OsString> = args.into_iter().map(OsString::into_string).collect();
    let wants_json = raw.as_ref().is_ok_and(|r| r.iter().take_while(|a| *a != "--").any(|a| a == "--json"));
    let emitter = Arc::new(Emitter { json: wants_json, done: AtomicBool::new(false) });
    let parsed = raw
        .map_err(|_| Failure::usage("An argument is not valid UTF-8."))
        .and_then(|raw| Args::parse(&raw));
    let args = match parsed {
        Ok(args) => args,
        Err(failure) => return emitter.emit(Err(failure)),
    };
    init_logger(args.has("--quiet"));
    let result = dispatch(&args, &emitter);
    emitter.emit(result)
}

/// Warnings and errors only, on stderr, and no `RUST_LOG`: debug logs of the network libraries can hold credentials.
fn init_logger(quiet: bool) {
    let level = if quiet { log::LevelFilter::Off } else { log::LevelFilter::Warn };
    let _ = env_logger::Builder::new().filter_level(level).try_init();
}

fn dispatch(args: &Args, emitter: &Arc<Emitter>) -> Result<Report, Failure> {
    if args.has("--version") {
        let version = env!("CARGO_PKG_VERSION");
        return Ok(Report::ok(format!("sharexcli {version}"), json!({ "name": "sharexcli", "version": version })));
    }
    let command = args.words.first().map(String::as_str);
    if args.has("--help") || command == Some("help") {
        return Ok(Report::ok(USAGE, json!({ "usage": USAGE })));
    }
    let sub = args.words.get(1).map(String::as_str).unwrap_or_default();
    match command {
        Some("upload") => upload(args, emitter),
        Some("instance") => instance(args, sub),
        Some("route") => route(args, sub),
        Some("providers") => providers(args, sub),
        Some("doctor") => doctor(args),
        Some(_) => Err(Failure::usage("Unknown command. See sharexcli --help.")),
        None => Err(Failure::usage(USAGE)),
    }
}

/// Starts the destination extensions, the same ones the app loads. Only for commands that need them.
fn start_extensions(paths: &sharex_core::AppPaths) -> Result<Arc<DestinationExtensionRuntime>, String> {
    let base = if paths.portable {
        paths.personal_folder.clone()
    } else {
        sharex_core::paths::default_personal_folder()
    };
    let extra = base.join("extensions").join("destinations");
    let config_file = paths.application_config_file();
    let runtime = DestinationExtensionRuntime::start_default(Some(&extra), move || {
        ops::job_proxy(&sharex_core::settings::load(&config_file, None))
    })?;
    runtime.install_global();
    Ok(runtime)
}

fn extensions_or_fail(paths: &sharex_core::AppPaths) -> Result<Arc<DestinationExtensionRuntime>, Failure> {
    start_extensions(paths)
        .map_err(|e| Failure::failed("extensions_failed", format!("The destination extensions did not start: {e}")))
}

/// The secret values of an instance, to keep them out of everything that is printed.
fn secrets_of(context: &Context, instance: Option<&DestinationInstance>) -> Vec<String> {
    instance
        .and_then(|i| load_instance_secrets(&context.secrets, i.secret_ref.as_deref()).ok())
        .map(|map| map.into_values().collect())
        .unwrap_or_default()
}

/// A credential shorter than this counts only where it stands alone, or it would match inside ordinary words.
const SHORT_SECRET: usize = 4;

/// Where `secret` is in `text`.
fn secret_positions<'a>(text: &'a str, secret: &'a str) -> impl Iterator<Item = usize> + 'a {
    let alone = move |at: usize| {
        !text[..at].chars().next_back().is_some_and(char::is_alphanumeric)
            && !text[at + secret.len()..].chars().next().is_some_and(char::is_alphanumeric)
    };
    text.match_indices(secret).map(|(at, _)| at).filter(move |&at| secret.len() >= SHORT_SECRET || alone(at))
}

fn redact(text: &str, secrets: &[String]) -> String {
    secrets.iter().filter(|s| !s.is_empty()).fold(text.to_string(), |text, secret| {
        let mut out = String::new();
        let mut done = 0;
        for at in secret_positions(&text, secret) {
            out.push_str(&text[done..at]);
            out.push_str("<redacted>");
            done = at + secret.len();
        }
        out.push_str(&text[done..]);
        out
    })
}

/// Every credential an upload to `uploader` can use: the instance's own and those of the account behind it.
fn credentials_of(context: &Context, uploader: &str, instance: Option<&DestinationInstance>) -> Vec<String> {
    let (mut settings, oauth) = snapshot_with_secrets_from_config(uploader, &context.uploaders);
    let mut secrets = secrets_of(context, instance);
    secrets.extend(oauth.into_values());
    secrets.extend(extract_instance_secrets(&mut settings).into_values());
    if let Some(mut inline) = instance.map(|i| i.settings.clone()) {
        secrets.extend(extract_instance_secrets(&mut inline).into_values());
    }
    secrets.retain(|s| s != SEALED_MARKER);
    secrets
}

/// Whether `link` holds one of `secrets`, as it is or percent-encoded.
fn shows_secret(link: &str, secrets: &[String]) -> bool {
    // A `+` is a plus in a path and a space in a query, so the link is read both ways.
    let forms = [link.to_string(), url_decode(&link.replace('+', "%2B")), url_decode(link)];
    secrets.iter().filter(|s| !s.is_empty()).any(|s| forms.iter().any(|f| secret_positions(f, s).next().is_some()))
}

fn file_name_of(path: &str) -> Option<String> {
    Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned())
}

/// A random name that keeps the extension.
fn random_name(name: &str) -> String {
    let stem: String = sharex_uploaders::crypto::uuid_v4().chars().filter(char::is_ascii_alphanumeric).take(12).collect();
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem,
    }
}

fn read_stdin(what: &str) -> Result<Vec<u8>, Failure> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(Failure::usage(format!("{what} reads stdin: pipe the input in.")));
    }
    let mut data = Vec::new();
    stdin
        .lock()
        .read_to_end(&mut data)
        .map_err(|e| Failure::failed("read_failed", format!("Cannot read stdin: {e}")))?;
    Ok(data)
}

fn upload(args: &Args, emitter: &Arc<Emitter>) -> Result<Report, Failure> {
    args.allow(
        "upload",
        &[
            "--name", "--text", "--pipe", "--instance", "--uploader", "--as-file", "--explain", "--randomize",
            "--no-randomize", "--timeout",
        ],
    )?;
    let usage = "upload <file> | --text <text> | --pipe";
    let file = args.operands(1, 0, 1, usage)?.first().cloned();
    let text = args.value("--text");
    let pipe = args.has("--pipe");
    if usize::from(file.is_some()) + usize::from(text.is_some()) + usize::from(pipe) != 1 {
        return Err(Failure::usage(format!("Give one of a file, --text or --pipe. Usage: sharexcli {usage}")));
    }
    if args.has("--randomize") && args.has("--no-randomize") {
        return Err(Failure::usage("Give either --randomize or --no-randomize."));
    }
    if args.value("--instance").is_some() && args.value("--uploader").is_some() {
        return Err(Failure::usage("Give either --instance or --uploader."));
    }
    let timeout = match args.value("--timeout") {
        Some(value) => value
            .parse::<u64>()
            .ok()
            .filter(|s| *s > 0)
            .ok_or_else(|| Failure::usage("--timeout takes a number of seconds above 0."))?,
        None => DEFAULT_TIMEOUT_SECONDS,
    };
    let given_name = match args.value("--name") {
        Some(name) => Some(
            file_name_of(name)
                .filter(|n| n == name)
                .ok_or_else(|| Failure::usage("--name takes a file name, not a path."))?,
        ),
        None => None,
    };
    let explain = args.has("--explain");
    start_time_limit(emitter, Duration::from_secs(timeout));

    let context = Context::load(&args.location());
    // Checked before anything is read.
    if !explain && let Some(message) = ops::upload_disabled_message(&context) {
        return Err(Failure::failed("upload_disabled", message));
    }
    let _extensions = extensions_or_fail(&context.paths)?;

    let data: Option<Vec<u8>> = if explain {
        None
    } else if let Some(text) = text {
        Some(text.as_bytes().to_vec())
    } else if pipe {
        Some(read_stdin("--pipe")?)
    } else {
        let path = file.as_deref().unwrap_or_default();
        Some(std::fs::read(path).map_err(|e| {
            let code = if e.kind() == std::io::ErrorKind::NotFound { "file_not_found" } else { "read_failed" };
            Failure::failed(code, format!("Cannot read '{path}': {e}"))
        })?)
    };

    let mut name = match (given_name, &file) {
        (Some(name), _) => name,
        (None, Some(path)) => file_name_of(path).unwrap_or_else(|| path.clone()),
        (None, None) if pipe => {
            let binary = data.as_deref().is_some_and(|d| std::str::from_utf8(d).is_err() || d.contains(&0));
            if binary { "stdin.bin" } else { "stdin.txt" }.to_string()
        }
        (None, None) => "text.txt".to_string(),
    };
    if args.has("--randomize") {
        name = random_name(&name);
    }
    let kind = match text {
        Some(_) if !args.has("--as-file") => DataKind::Text,
        _ => ops::data_kind_for(Path::new(&name), &context.app_config, args.has("--as-file")),
    };

    let table = context.routes.snapshot();
    let explicit = match args.value("--instance").or_else(|| args.value("--uploader")) {
        Some(query) => Some(
            RouteTarget::resolve_with_table(query, &context.uploaders, &table)
                .map_err(|e| Failure::not_configured(e.to_string()))?,
        ),
        None => None,
    };
    let (target, rule) = match ops::resolve_route(&context, &table, &name, kind, explicit.as_ref()) {
        RouteOutcome::Resolved(resolution) => (resolution.target, resolution.rule_description),
        RouteOutcome::BrokenRoute { extension, missing_target } => {
            return Err(Failure::not_configured(format!(
                "The route for '{extension}' points to a missing destination '{missing_target}'. Fix it with: sharexcli route set {extension} <instance>"
            )));
        }
    };
    let destination = target.display_name();
    let uploader = target.canonical_target();
    if explain {
        return Ok(Report::ok(
            format!("{name} -> {} ({uploader})\nRule: {rule}", target.describe()),
            json!({ "filename": name, "destination": destination, "target": uploader, "rule": rule }),
        ));
    }

    let instance = match &target {
        RouteTarget::Instance { id, .. } => table.instance_by_id(id),
        _ => None,
    };
    let account = instance.map_or(uploader.as_str(), |i| i.uploader.as_str());
    let mut secrets = credentials_of(&context, account, instance);
    if let Err(problem) = validate_target_config(&context.uploaders, &table, Some(&context.secrets), &target) {
        return Err(Failure::not_configured(format!(
            "{} Run sharexcli doctor to see how to fix it.",
            redact(&problem, &secrets)
        )));
    }

    let data: Arc<[u8]> = data.unwrap_or_default().into();
    let size = data.len();
    let mime_type = sharex_uploaders::http::mime_type(&name);
    let result = ops::upload(&context, &table, &name, data, kind, explicit.as_ref());
    // Again: the upload can have refreshed a token.
    secrets.extend(credentials_of(&context, account, instance));
    // A built-in account's refreshed token is saved to disk, not into the settings read at the start.
    if let Some(refreshed) = &result.refreshed_oauth {
        secrets.extend([refreshed.token.access_token.clone(), refreshed.token.refresh_token.clone()]);
    }
    if !result.errors.is_empty() {
        let message = redact(&result.errors_text(), &secrets);
        return Err(Failure::failed(upload_error_code(&message), message));
    }
    let url = result.best_url().to_string();
    if url.is_empty() {
        return Err(Failure::failed("no_link", format!("{destination} returned no link.")));
    }
    if [url.as_str(), result.deletion_url.as_str()].iter().any(|link| shows_secret(link, &secrets)) {
        return Err(Failure::failed(
            "secret_in_link",
            format!(
                "{destination} returned a link that holds a stored credential, so it was not printed. \
                 The file may have been uploaded."
            ),
        ));
    }
    let mut out = json!({
        "url": url,
        "filename": name,
        "size": size,
        "type": mime_type,
        "destination": destination,
    });
    if !result.deletion_url.is_empty() {
        out["deletionUrl"] = Value::String(result.deletion_url.clone());
    }
    Ok(Report::ok(url, out))
}

fn upload_error_code(message: &str) -> &'static str {
    let status = |code: &str| message.contains(&format!("(HTTP {code})")) || message.contains(&format!("HTTP {code}:"));
    if status("401") || status("403") {
        "auth_failed"
    } else if status("413") {
        "too_large"
    } else if status("429") {
        "rate_limited"
    } else {
        "upload_failed"
    }
}

fn instance_json(instance: &DestinationInstance) -> Value {
    json!({
        "id": instance.id,
        "name": instance.name,
        "uploader": instance.uploader,
        "accepts": instance.accepts.iter().map(|a| a.display_name()).collect::<Vec<_>>(),
    })
}

fn instance_line(instance: &DestinationInstance) -> String {
    let accepts: Vec<&str> = instance.accepts.iter().map(|a| a.display_name()).collect();
    format!("{}  [{}]  id={}  accepts={}", instance.name, instance.uploader, instance.id, accepts.join(", "))
}

fn find_instance<'a>(table: &'a FileTypeRouteTable, query: &str) -> Result<&'a DestinationInstance, Failure> {
    table
        .find_instance(query)
        .ok_or_else(|| Failure::not_configured("No such instance. See: sharexcli instance list"))
}

fn writable(context: &Context) -> Result<(), Failure> {
    if context.paths.sandbox {
        return Err(Failure::failed("sandbox", "Sandbox mode does not save settings, so nothing was written."));
    }
    Ok(())
}

fn store_failure(message: String) -> Failure {
    Failure::failed("failed", message)
}

/// The secret store, remembering what each entry held before this command wrote it.
struct Journal<'a> {
    store: &'a dyn SecretStore,
    before: Mutex<Vec<(String, Option<String>)>>,
}

impl Journal<'_> {
    fn remember(&self, key: &str) -> Result<(), SecretError> {
        let value = self.store.get(key)?;
        self.before.lock().unwrap_or_else(|e| e.into_inner()).push((key.to_string(), value));
        Ok(())
    }

    /// Puts every written entry back.
    fn undo(&self) {
        let before = std::mem::take(&mut *self.before.lock().unwrap_or_else(|e| e.into_inner()));
        for (key, value) in before.into_iter().rev() {
            let restored = match &value {
                Some(value) => self.store.set(&key, value),
                None => self.store.delete(&key),
            };
            if let Err(e) = restored {
                log::warn!("A secret store entry could not be put back: {e}");
            }
        }
    }
}

impl SecretStore for Journal<'_> {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.store.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.remember(key)?;
        self.store.set(key, value)
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.remember(key)?;
        self.store.delete(key)
    }
}

/// Changes the route table and the secret store together: when `f` fails or the table cannot be written, both stay as
/// they were.
fn change<R>(
    context: &Context,
    f: impl FnOnce(&mut FileTypeRouteTable, &dyn SecretStore) -> Result<R, String>,
) -> Result<R, Failure> {
    change_in(&context.routes, &context.secrets, f).map_err(store_failure)
}

fn change_in<R>(
    routes: &RouteStore,
    secrets: &dyn SecretStore,
    f: impl FnOnce(&mut FileTypeRouteTable, &dyn SecretStore) -> Result<R, String>,
) -> Result<R, String> {
    let journal = Journal { store: secrets, before: Mutex::new(Vec::new()) };
    routes.update_or_undo(|t| f(t, &journal), || journal.undo())
}

/// The `--set` and `--secret-stdin` options of `instance add|set`, checked against what the instance has.
struct Changes {
    settings: Vec<(String, Value)>,
    secret: Option<(String, String)>,
}

impl Changes {
    fn parse(args: &Args, instance: &DestinationInstance, known_secrets: &[String]) -> Result<Self, Failure> {
        let provider = extensions::strip_ext_prefix(&instance.uploader).and_then(extensions::provider);
        if extensions::strip_ext_prefix(&instance.uploader).is_some() && provider.is_none() {
            return Err(Failure::not_configured("The extension of this instance is not loaded."));
        }
        let looks_secret = |key: &str| {
            let key = key.to_ascii_lowercase();
            ["password", "secret", "token", "apikey", "api_key", "passphrase"].iter().any(|w| key.contains(w))
        };
        let mut settings = Vec::new();
        for (_, pair) in args.values.iter().filter(|(o, _)| *o == "--set") {
            let Some((key, value)) = pair.split_once('=') else {
                return Err(Failure::usage("--set takes key=value."));
            };
            let secret_message = |key: &str| {
                Failure::usage(format!("'{key}' is a secret. Pipe it in with --secret-stdin {key}, not --set."))
            };
            let value = match &provider {
                Some(provider) => {
                    let Some(field) = provider.fields.iter().find(|f| f.key == key) else {
                        let keys: Vec<&str> = provider.fields.iter().map(|f| f.key.as_str()).collect();
                        return Err(Failure::usage(format!("Unknown setting. {} has: {}", provider.name, keys.join(", "))));
                    };
                    match field.kind {
                        ExtensionFieldKind::Secret => return Err(secret_message(key)),
                        ExtensionFieldKind::Boolean => Value::Bool(
                            value.parse().map_err(|_| Failure::usage(format!("'{key}' is true or false.")))?,
                        ),
                        ExtensionFieldKind::Number => serde_json::from_str::<serde_json::Number>(value)
                            .map(Value::Number)
                            .map_err(|_| Failure::usage(format!("'{key}' is a number.")))?,
                        _ => Value::String(value.to_string()),
                    }
                }
                None => {
                    if looks_secret(key) || known_secrets.iter().any(|k| k == key) {
                        return Err(secret_message(key));
                    }
                    let current = instance.settings.get(key);
                    match current {
                        Some(Value::String(s)) if s == SEALED_MARKER => {
                            return Err(secret_message(key));
                        }
                        Some(Value::String(_)) => Value::String(value.to_string()),
                        Some(Value::Bool(_)) => Value::Bool(
                            value.parse().map_err(|_| Failure::usage(format!("'{key}' is true or false.")))?,
                        ),
                        Some(Value::Number(_)) => serde_json::from_str::<serde_json::Number>(value)
                            .map(Value::Number)
                            .map_err(|_| Failure::usage(format!("'{key}' is a number.")))?,
                        _ => return Err(Failure::usage("This instance has no such setting that can be set here.")),
                    }
                }
            };
            settings.push((key.to_string(), value));
        }
        let secret = match args.value("--secret-stdin") {
            Some(key) => {
                let known = match &provider {
                    Some(provider) => provider.secret_keys().iter().any(|k| k == key),
                    None => known_secrets.iter().any(|k| k == key),
                };
                if !known {
                    let keys = provider.as_ref().map(|p| p.secret_keys()).unwrap_or_else(|| known_secrets.to_vec());
                    return Err(Failure::usage(format!(
                        "--secret-stdin takes the name of a secret setting. This instance has: {}",
                        if keys.is_empty() { "none".to_string() } else { keys.join(", ") }
                    )));
                }
                let data = read_stdin("--secret-stdin")?;
                let value = String::from_utf8(data)
                    .map_err(|_| Failure::usage("The secret on stdin is not text."))?
                    .trim()
                    .to_string();
                if value.is_empty() {
                    return Err(Failure::usage("The secret on stdin is empty."));
                }
                Some((key.to_string(), value))
            }
            None => None,
        };
        Ok(Self { settings, secret })
    }

    /// Writes the changes into `table`'s instance `id` and the secret store.
    fn apply(&self, table: &mut FileTypeRouteTable, secrets: &dyn SecretStore, id: &str) -> Result<(), String> {
        let Some(instance) = table.instances.iter_mut().find(|i| i.id == id) else {
            return Err("The instance was removed.".to_string());
        };
        if !instance.settings.is_object() {
            instance.settings = Value::Object(Map::new());
        }
        for (key, value) in &self.settings {
            instance.settings[key.as_str()] = value.clone();
        }
        if let Some((key, value)) = &self.secret {
            let mut map = load_instance_secrets(secrets, instance.secret_ref.as_deref()).map_err(|e| e.to_string())?;
            map.insert(key.clone(), value.clone());
            instance.secret_ref =
                save_instance_secrets(secrets, &instance.uploader, &instance.id, &map).map_err(|e| e.to_string())?;
            if instance.settings.get(key.as_str()).is_some() {
                instance.settings[key.as_str()] = Value::String(String::new());
            }
        }
        Ok(())
    }
}

fn instance(args: &Args, sub: &str) -> Result<Report, Failure> {
    match sub {
        "list" => {
            args.allow("instance list", &[])?;
            args.operands(2, 0, 0, "instance list")?;
            let context = Context::load(&args.location());
            let table = context.routes.snapshot();
            let text = if table.instances.is_empty() {
                "No destination instances configured. Add one with: sharexcli instance add <uploader>".to_string()
            } else {
                table.instances.iter().map(instance_line).collect::<Vec<_>>().join("\n")
            };
            Ok(Report::ok(text, json!({ "instances": table.instances.iter().map(instance_json).collect::<Vec<_>>() })))
        }
        "add" => {
            args.allow("instance add", &["--set", "--secret-stdin"])?;
            let operands = args.operands(2, 1, 2, "instance add <uploader> [name]")?;
            let context = Context::load(&args.location());
            writable(&context)?;
            let _extensions = extensions_or_fail(&context.paths)?;
            let uploader = ops::resolve_uploader_id(&operands[0]).map_err(|_| {
                Failure::usage("Unknown uploader type. See: sharexcli providers list")
            })?;
            let name = match operands.get(1) {
                Some(name) => name.clone(),
                None => extensions::display_name(&uploader)
                    .or_else(|| UploaderService::from_identifier(&uploader).map(|s| s.service_name().to_string()))
                    .unwrap_or_else(|| uploader.clone()),
            };
            // Check the options against what the instance will have, so that a wrong one adds nothing.
            let (settings, known_secrets): (Value, Vec<String>) = if extensions::strip_ext_prefix(&uploader).is_some() {
                (extensions::default_settings_for(&uploader), Vec::new())
            } else {
                let (settings, secrets) = snapshot_with_secrets_from_config(&uploader, &context.uploaders);
                (settings, secrets.into_keys().collect())
            };
            let shaped = context
                .routes
                .snapshot()
                .add_instance(&name, &uploader, settings, None)
                .map_err(store_failure)?;
            let changes = Changes::parse(args, &shaped, &known_secrets)?;
            let added = change(&context, |t, secrets| {
                let added = t.add_instance_from_config(&name, &uploader, &context.uploaders, None, Some(secrets))?;
                changes.apply(t, secrets, &added.id)?;
                Ok(added)
            })?;
            Ok(Report::ok(
                format!("Added instance '{}' [{}] ({})", added.name, added.uploader, added.id),
                instance_json(&added),
            ))
        }
        "set" => {
            args.allow("instance set", &["--set", "--secret-stdin"])?;
            let query = &args.operands(2, 1, 1, "instance set <instance>")?[0];
            if args.value("--set").is_none() && args.value("--secret-stdin").is_none() {
                return Err(Failure::usage("Give --set key=value or --secret-stdin key."));
            }
            let context = Context::load(&args.location());
            writable(&context)?;
            let _extensions = extensions_or_fail(&context.paths)?;
            let table = context.routes.snapshot();
            let found = find_instance(&table, query)?.clone();
            let known_secrets: Vec<String> = load_instance_secrets(&context.secrets, found.secret_ref.as_deref())
                .map_err(|e| Failure::failed("secret_store", e.to_string()))?
                .into_keys()
                .collect();
            let changes = Changes::parse(args, &found, &known_secrets)?;
            change(&context, |t, secrets| changes.apply(t, secrets, &found.id))?;
            Ok(Report::ok(format!("Updated instance '{}'.", found.name), instance_json(&found)))
        }
        "duplicate" => {
            args.allow("instance duplicate", &[])?;
            let operands = args.operands(2, 1, 2, "instance duplicate <source> [new-name]")?;
            let context = Context::load(&args.location());
            writable(&context)?;
            let _extensions = extensions_or_fail(&context.paths)?;
            find_instance(&context.routes.snapshot(), &operands[0])?;
            let copy = change(&context, |t, secrets| {
                t.duplicate_instance(&operands[0], operands.get(1).map(String::as_str), Some(secrets))
            })?;
            Ok(Report::ok(
                format!("Duplicated as '{}' [{}] ({})", copy.name, copy.uploader, copy.id),
                instance_json(&copy),
            ))
        }
        "rename" => {
            args.allow("instance rename", &[])?;
            let operands = args.operands(2, 2, 2, "instance rename <source> <new-name>")?;
            let context = Context::load(&args.location());
            writable(&context)?;
            let id = find_instance(&context.routes.snapshot(), &operands[0])?.id.clone();
            context.routes.update(|t| t.rename_instance(&operands[0], &operands[1])).map_err(store_failure)?;
            let table = context.routes.snapshot();
            let renamed = find_instance(&table, &id)?;
            Ok(Report::ok(format!("Renamed '{}' -> '{}'.", operands[0], renamed.name), instance_json(renamed)))
        }
        "remove" | "rm" => {
            args.allow("instance remove", &["--replace-with"])?;
            let query = &args.operands(2, 1, 1, "instance remove <instance> [--replace-with <other>]")?[0];
            let context = Context::load(&args.location());
            writable(&context)?;
            let _extensions = extensions_or_fail(&context.paths)?;
            let removed = find_instance(&context.routes.snapshot(), query)?.clone();
            change(&context, |t, secrets| t.remove_instance(query, args.value("--replace-with"), Some(secrets)))?;
            Ok(Report::ok(
                format!("Removed instance '{}'.", removed.name),
                json!({ "removed": instance_json(&removed) }),
            ))
        }
        _ => Err(Failure::usage("Usage: sharexcli instance list|add|set|duplicate|rename|remove")),
    }
}

fn route(args: &Args, sub: &str) -> Result<Report, Failure> {
    match sub {
        "list" => {
            args.allow("route list", &[])?;
            args.operands(2, 0, 0, "route list")?;
            let context = Context::load(&args.location());
            let table = context.routes.snapshot();
            let mut lines = Vec::new();
            let mut extension_routes = Vec::new();
            for r in &table.file_type_overrides {
                let target = RouteTarget::resolve_with_table(&r.target, &context.uploaders, &table).ok();
                let shown = target.as_ref().map(|t| t.display_name());
                lines.push(format!(
                    ".{} -> {}",
                    r.extension,
                    shown.clone().unwrap_or_else(|| format!("(missing target '{}')", r.target))
                ));
                extension_routes.push(json!({ "extension": r.extension, "target": r.target, "destination": shown }));
            }
            let mut file_type_routes = Vec::new();
            for r in &table.routes {
                let file_type = table.file_type_name(&r.file_type);
                let shown = table.instance_by_id(&r.instance_id).map(|i| i.name.clone());
                lines.push(format!(
                    "{file_type} -> {}",
                    shown.clone().unwrap_or_else(|| format!("(missing instance {})", r.instance_id))
                ));
                file_type_routes
                    .push(json!({ "fileType": file_type, "instanceId": r.instance_id, "destination": shown }));
            }
            let text = if lines.is_empty() {
                "No file type routes. Add one with: sharexcli route set <extension|file-type> <uploader|instance>".to_string()
            } else {
                lines.join("\n")
            };
            Ok(Report::ok(text, json!({ "extensions": extension_routes, "fileTypes": file_type_routes })))
        }
        "set" => {
            args.allow("route set", &[])?;
            let operands = args.operands(2, 2, 2, "route set <extension|file-type> <uploader|instance>")?;
            let context = Context::load(&args.location());
            writable(&context)?;
            let _extensions = extensions_or_fail(&context.paths)?;
            let set = ops::set_route(&context, &operands[0], &operands[1]).map_err(store_failure)?;
            let out = match &set {
                ops::RouteSet::FileType { name, instance } => json!({ "fileType": name, "destination": instance }),
                ops::RouteSet::Extension { extension, description, target } => {
                    json!({ "extension": extension, "destination": description, "target": target })
                }
            };
            Ok(Report::ok(set.summary(), out))
        }
        "remove" | "rm" => {
            args.allow("route remove", &[])?;
            let operands = args.operands(2, 1, 1, "route remove <extension|file-type>")?;
            let context = Context::load(&args.location());
            writable(&context)?;
            let (removed, key) = ops::remove_route(&context, &operands[0]).map_err(store_failure)?;
            if !removed {
                return Err(Failure::not_configured(format!("No route for {}.", key.quoted())));
            }
            Ok(Report::ok(format!("Removed the route for {}.", key.quoted()), json!({ "removed": operands[0] })))
        }
        "explain" => {
            args.allow("route explain", &["--as-file"])?;
            let file = &args.operands(2, 1, 1, "route explain [--as-file] <file>")?[0];
            let context = Context::load(&args.location());
            let _extensions = extensions_or_fail(&context.paths)?;
            let name = file_name_of(file).unwrap_or_else(|| file.clone());
            let kind = ops::data_kind_for(Path::new(&name), &context.app_config, args.has("--as-file"));
            let table = context.routes.snapshot();
            match ops::resolve_route(&context, &table, &name, kind, None) {
                RouteOutcome::Resolved(res) => {
                    let ready =
                        validate_target_config(&context.uploaders, &table, Some(&context.secrets), &res.target).is_ok();
                    Ok(Report::ok(
                        format!(
                            "{name} -> {} ({})\nRule: {}",
                            res.target.describe(),
                            res.target.canonical_target(),
                            res.rule_description
                        ),
                        json!({
                            "filename": name,
                            "destination": res.target.display_name(),
                            "target": res.target.canonical_target(),
                            "rule": res.rule_description,
                            "ready": ready,
                        }),
                    ))
                }
                RouteOutcome::BrokenRoute { extension, missing_target } => Err(Failure::not_configured(format!(
                    "The route for '{extension}' points to a missing destination '{missing_target}'."
                ))),
            }
        }
        "migrate" => {
            args.allow("route migrate", &["--apply", "--repair-hotkeys"])?;
            args.operands(2, 0, 0, "route migrate [--apply | --repair-hotkeys]")?;
            if args.has("--apply") && args.has("--repair-hotkeys") {
                return Err(Failure::usage("Give either --apply or --repair-hotkeys."));
            }
            let context = Context::load(&args.location());
            let _extensions = extensions_or_fail(&context.paths)?;
            match ops::migrate(&context, args.has("--apply"), args.has("--repair-hotkeys")) {
                Ok(ops::Migration::Preview { summary }) => Ok(Report::ok(
                    format!("{summary}Dry run only. Pass --apply to write."),
                    json!({ "applied": false, "summary": summary }),
                )),
                Ok(ops::Migration::Applied { summary, changed, .. }) => Ok(Report::ok(
                    format!("{summary}Applied. Changed {changed} hotkey(s)."),
                    json!({ "applied": true, "summary": summary, "changedHotkeys": changed }),
                )),
                Ok(ops::Migration::Repaired { unmatched, changed, .. }) => Ok(Report::ok(
                    format!("Repaired the route overrides of {changed} hotkey(s)."),
                    json!({ "applied": true, "changedHotkeys": changed, "unmatched": unmatched }),
                )),
                Err(e) => Err(Failure::failed("migration_failed", e.message)),
            }
        }
        _ => Err(Failure::usage("Usage: sharexcli route list|set|remove|explain|migrate")),
    }
}

fn providers(args: &Args, sub: &str) -> Result<Report, Failure> {
    if sub != "list" {
        return Err(Failure::usage("Usage: sharexcli providers list"));
    }
    args.allow("providers list", &[])?;
    args.operands(2, 0, 0, "providers list")?;
    let paths = sharex_core::AppPaths::app_settings(&args.location());
    let _extensions = extensions_or_fail(&paths)?;
    let mut lines = Vec::new();
    let mut list = Vec::new();
    for provider in extensions::list_providers() {
        let short = ops::short_name(&provider.id);
        let fields: Vec<Value> = provider
            .fields
            .iter()
            .map(|f| {
                json!({
                    "key": f.key,
                    "label": f.label,
                    "required": f.required,
                    "secret": f.kind == ExtensionFieldKind::Secret,
                    "default": f.default_value,
                })
            })
            .collect();
        lines.push(format!("{short}  {}  (ext:{})", provider.name, provider.id));
        list.push(json!({
            "id": format!("ext:{}", provider.id),
            "shortName": short,
            "name": provider.name,
            "kind": "extension",
            "fields": fields,
        }));
    }
    let builtin = UploaderService::all()
        .into_iter()
        .map(|s| (s.identifier(), s.service_name()))
        .chain([("CustomUploader", "Custom uploader")]);
    let mut seen = Vec::new();
    for (id, name) in builtin {
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        lines.push(format!("{id}  {name}"));
        list.push(json!({ "id": id, "name": name, "kind": "builtin" }));
    }
    Ok(Report::ok(lines.join("\n"), json!({ "providers": list })))
}

/// `text` as one word of a shell command.
fn shell_word(text: &str) -> String {
    if text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The command that would make an extension instance ready.
fn fix_command(context: &Context, instance: &DestinationInstance) -> String {
    let shown = shell_word(&instance.name);
    let Some(provider) = extensions::strip_ext_prefix(&instance.uploader).and_then(extensions::provider) else {
        return "Set the destination up in ShareX under Destination settings.".to_string();
    };
    let stored = extensions::load_extension_secrets(instance, Some(&context.secrets));
    for field in provider.fields.iter().filter(|f| f.required) {
        if field.kind == ExtensionFieldKind::Secret {
            if stored.get(&field.key).is_none_or(|v| v.trim().is_empty()) {
                return format!("sharexcli instance set {shown} --secret-stdin {}  < token-file", field.key);
            }
        } else if instance.settings.get(&field.key).and_then(Value::as_str).is_some_and(|v| v.trim().is_empty()) {
            return format!("sharexcli instance set {shown} --set {}=<value>", field.key);
        }
    }
    format!("sharexcli instance set {shown} --set <key>=<value>")
}

fn doctor(args: &Args) -> Result<Report, Failure> {
    args.allow("doctor", &[])?;
    args.operands(1, 0, 0, "doctor")?;
    let context = Context::load(&args.location());
    let extensions_started = start_extensions(&context.paths);
    let store_error = context.secrets.get("sharexcli:doctor").err().map(|e| e.to_string());
    let disabled = ops::upload_disabled_message(&context);
    let table = context.routes.snapshot();

    let folder = context.paths.personal_folder.display().to_string();
    let mut lines = vec![
        format!("Settings folder: {folder}"),
        match &store_error {
            None => "Secret store: readable".to_string(),
            Some(e) => format!("Secret store: not readable ({e})"),
        },
    ];
    if let Err(e) = &extensions_started {
        lines.push(format!("Destination extensions: not started ({e})"));
    }
    if let Some(message) = disabled {
        lines.push(format!("Uploads: disabled ({message})"));
    }

    let mut all_ready = true;
    let mut instances = Vec::new();
    for instance in &table.instances {
        let target = RouteTarget::Instance {
            id: instance.id.clone(),
            name: instance.name.clone(),
            uploader: instance.uploader.clone(),
        };
        let problem = validate_target_config(&context.uploaders, &table, Some(&context.secrets), &target)
            .err()
            .map(|p| redact(&p, &secrets_of(&context, Some(instance))));
        let fix = problem.as_ref().map(|_| fix_command(&context, instance));
        all_ready &= problem.is_none();
        match (&problem, &fix) {
            (Some(problem), Some(fix)) => {
                lines.push(format!("Instance {}: not ready. {problem}\n  Fix: {fix}", instance.name))
            }
            _ => lines.push(format!("Instance {}: ready", instance.name)),
        }
        instances.push(json!({
            "id": instance.id,
            "name": instance.name,
            "uploader": instance.uploader,
            "ready": problem.is_none(),
            "problem": problem,
            "fix": fix,
        }));
    }
    if table.instances.is_empty() {
        lines.push("No destination instances. For KovaForge: sharexcli instance add kovaforge".to_string());
    }
    // What would send Markdown to an instance that is ready now.
    let route_fix = table
        .instances
        .iter()
        .zip(&instances)
        .find(|(i, report)| report["ready"] == true && i.uploader.ends_with("kovaforge"))
        .map(|(i, _)| format!("sharexcli route set md {}", shell_word(&i.name)));

    // Where the usual agent upload, a Markdown file, would go.
    let kind = ops::data_kind_for(Path::new("notes.md"), &context.app_config, false);
    let markdown = match ops::resolve_route(&context, &table, "notes.md", kind, None) {
        RouteOutcome::Resolved(res) => {
            let ready = validate_target_config(&context.uploaders, &table, Some(&context.secrets), &res.target).is_ok();
            let fix = if ready { None } else { route_fix.as_deref() };
            lines.push(format!(
                "A .md upload goes to: {}{}",
                res.target.display_name(),
                if ready { "" } else { " (not ready)" }
            ));
            if let Some(fix) = fix {
                lines.push(format!("  Fix: {fix}"));
            }
            all_ready &= ready;
            json!({
                "destination": res.target.display_name(),
                "target": res.target.canonical_target(),
                "ready": ready,
                "fix": fix,
            })
        }
        RouteOutcome::BrokenRoute { missing_target, .. } => {
            all_ready = false;
            lines.push(format!("A .md upload is refused: its route points to a missing '{missing_target}'."));
            if let Some(fix) = &route_fix {
                lines.push(format!("  Fix: {fix}"));
            }
            json!({ "destination": null, "target": missing_target, "ready": false, "fix": route_fix })
        }
    };

    let ok = all_ready && store_error.is_none() && extensions_started.is_ok() && disabled.is_none();
    let out = json!({
        "ok": ok,
        "version": env!("CARGO_PKG_VERSION"),
        "settingsFolder": folder,
        "secretStore": { "readable": store_error.is_none(), "error": store_error },
        "uploadsDisabled": disabled.is_some(),
        "instances": instances,
        "markdown": markdown,
    });
    let exit = if !all_ready {
        3
    } else if ok {
        0
    } else {
        1
    };
    Ok(Report { text: lines.join("\n"), json: out, exit })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct MemoryStore(Mutex<BTreeMap<String, String>>);

    impl SecretStore for MemoryStore {
        fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            Ok(self.0.lock().expect("lock").get(key).cloned())
        }

        fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
            self.0.lock().expect("lock").insert(key.to_string(), value.to_string());
            Ok(())
        }

        fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.0.lock().expect("lock").remove(key);
            Ok(())
        }
    }

    #[test]
    fn links_are_checked_for_short_and_encoded_credentials() {
        let secrets = |s: &str| vec![s.to_string()];
        for link in ["https://x.test/abc", "https://x.test/abc.md", "https://x.test/f?k=abc", "https://x.test/%61bc"] {
            assert!(shows_secret(link, &secrets("abc")), "{link}");
        }
        assert!(!shows_secret("https://x.test/abcdef", &secrets("abc")));
        assert!(shows_secret("https://x.test/a+b%20key", &secrets("a+b key")));
        assert!(shows_secret("https://x.test/f?k=my+key", &secrets("my key")));
        assert!(!shows_secret("https://x.test/abc", &secrets("")));
        assert_eq!(redact("key abc, not abcdef", &secrets("abc")), "key <redacted>, not abcdef");
    }

    #[test]
    fn a_route_write_that_fails_puts_the_secrets_back() {
        let folder = std::env::temp_dir().join(format!("sharexcli-undo-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        let path = folder.join("FileTypeRoutes.json");
        let routes = RouteStore::load(&path, false);
        let store = MemoryStore::default();
        store.set("kept", "old").expect("set");

        let result = change_in(&routes, &store, |_, secrets| {
            secrets.set("kept", "new").map_err(|e| e.to_string())?;
            secrets.set("added", "new").map_err(|e| e.to_string())?;
            // A folder where the route file goes, put there after the file was read: only its replacement fails.
            let _ = std::fs::remove_file(&path);
            std::fs::create_dir(&path).map_err(|e| e.to_string())
        });

        assert!(result.is_err());
        assert_eq!(*store.0.lock().expect("lock"), BTreeMap::from([("kept".to_string(), "old".to_string())]));
        std::fs::remove_dir_all(&folder).expect("removed");
    }
}
