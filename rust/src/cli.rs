//! The command line.

use std::io::{self, Write};
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::model::Analysis;
use crate::{analyze, render_html, write_bundle, Options, RenderOptions, View};

#[derive(Parser)]
#[command(
    name = "chartedcode",
    version,
    about = "How a Python project fits together: package dependencies and their direction, its HTTP and RPC \
             surface, and the flow from its entry points with where configuration comes from"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Package dependency graph: which package imports which, cycles, layers and declared rules
    Deps(Common),
    /// HTTP and RPC routes served (FastAPI, Flask, Django, gRPC) and requests made
    Api(Common),
    /// From each entry point: the packages it reaches, and the configuration they get
    Flow(Common),
    /// Check imports against the `[tool.chartedcode]` rules in pyproject.toml; exits 1 on a violation
    Check(CheckArgs),
    /// Every page and the analysis as JSON, in one directory with a manifest of what was written
    All(AllArgs),
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Html,
    Json,
}

#[derive(Clone, Copy, ValueEnum)]
enum CheckFormat {
    Text,
    Json,
}

#[derive(Args)]
struct Source {
    /// A Python file or a directory of Python files
    path: PathBuf,
    /// Do not skip files matched by .gitignore
    #[arg(long)]
    no_gitignore: bool,
    /// The pyproject.toml to read rules and scripts from (default: the nearest at or above PATH)
    #[arg(long, value_name = "FILE")]
    pyproject: Option<PathBuf>,
}

impl Source {
    fn analyze(&self) -> Result<Analysis, String> {
        analyze(
            &self.path,
            &Options {
                respect_gitignore: !self.no_gitignore,
                pyproject: self.pyproject.clone(),
            },
        )
        .map_err(|e| e.to_string())
    }
}

#[derive(Args)]
struct Common {
    #[command(flatten)]
    source: Source,
    /// Where to write the result (default: `<name>-<view>.chartedcode.html` in the current directory for html,
    /// standard output for json)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Output format: the page, or the whole analysis as JSON
    #[arg(long, value_enum, default_value = "html")]
    format: Format,
    /// Start with standard-library packages shown in the dependency graph
    #[arg(long)]
    stdlib: bool,
}

#[derive(Args)]
struct CheckArgs {
    #[command(flatten)]
    source: Source,
    /// Output format
    #[arg(long, value_enum, default_value = "text")]
    format: CheckFormat,
}

#[derive(Args)]
struct AllArgs {
    #[command(flatten)]
    source: Source,
    /// The directory to write into, created if needed (default: `<name>-chartedcode` in the current directory)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Start with standard-library packages shown in the dependency graph
    #[arg(long)]
    stdlib: bool,
    /// Open `index.html` in the default browser (`$BROWSER` if set) when done
    #[arg(long)]
    open: bool,
}

/// Run the command line with `argv` (the program name first), writing to `out` and `err`; returns the exit status.
pub fn execute(argv: Vec<String>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let cli = match Cli::try_parse_from(with_default_command(argv)) {
        Ok(cli) => cli,
        Err(e) => {
            let target: &mut dyn Write = if e.use_stderr() { err } else { out };
            let _ = write!(target, "{e}");
            return u8::try_from(e.exit_code()).unwrap_or(2);
        }
    };
    let result = match cli.command {
        Command::All(args) => run_all(&args, out, err).map(|()| 0),
        Command::Check(args) => run_check(&args, out),
        Command::Deps(common) => run_view(View::Deps, &common, out).map(|()| 0),
        Command::Api(common) => run_view(View::Api, &common, out).map(|()| 0),
        Command::Flow(common) => run_view(View::Flow, &common, out).map(|()| 0),
    };
    match result {
        Ok(status) => status,
        Err((status, message)) => {
            let _ = writeln!(err, "chartedcode: {message}");
            status
        }
    }
}

type Failure = (u8, String);

fn fail(message: String) -> Failure {
    (1, message)
}

const SUBCOMMANDS: [&str; 6] = ["deps", "api", "flow", "check", "all", "help"];

/// `chartedcode PATH ...` means `chartedcode all PATH ...` when PATH exists; a path named like a subcommand needs
/// `./`, and anything else (a mistyped subcommand) is left for the parser to reject.
fn with_default_command(mut argv: Vec<String>) -> Vec<String> {
    let bare = argv.get(1).is_some_and(|a| {
        !a.starts_with('-')
            && !SUBCOMMANDS.contains(&a.as_str())
            && std::path::Path::new(a).exists()
    });
    if bare {
        argv.insert(1, "all".to_owned());
    }
    argv
}

/// Start the system's way of opening `target`; `$BROWSER` wins when set.
fn open_in_browser(target: &std::path::Path) -> Result<(), String> {
    let mut command = match std::env::var_os("BROWSER").filter(|b| !b.is_empty()) {
        Some(browser) => std::process::Command::new(browser),
        None if cfg!(target_os = "macos") => std::process::Command::new("open"),
        None if cfg!(windows) => {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        }
        None => std::process::Command::new("xdg-open"),
    };
    command
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open {}: {e}", target.display()))
}

fn run_all(args: &AllArgs, out: &mut dyn Write, err: &mut dyn Write) -> Result<(), Failure> {
    let analysis = args.source.analyze().map_err(fail)?;
    let dir = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{}-chartedcode", analysis.root)));
    let manifest = write_bundle(
        &analysis,
        &dir,
        &RenderOptions {
            show_stdlib: args.stdlib,
        },
    )
    .map_err(fail)?;
    writeln!(
        out,
        "wrote {} files and manifest.json to {}\nstart at {}",
        manifest.files.len(),
        dir.display(),
        dir.join("index.html").display()
    )
    .map_err(|e| fail(e.to_string()))?;
    if args.open {
        if let Err(message) = open_in_browser(&dir.join("index.html")) {
            let _ = writeln!(err, "chartedcode: {message}");
        }
    }
    Ok(())
}

/// 0 when every import follows the rules, 1 when one does not or a rule names nothing, 2 when there are no rules.
fn run_check(args: &CheckArgs, out: &mut dyn Write) -> Result<u8, Failure> {
    let analysis = args.source.analyze().map_err(fail)?;
    let Some(report) = &analysis.contracts else {
        return Err((
            2,
            "no [tool.chartedcode] rules found: add `layers` or `forbidden` to pyproject.toml, or pass --pyproject"
                .into(),
        ));
    };
    let failed = !report.violations.is_empty() || !report.unmatched.is_empty();
    let write = |out: &mut dyn Write| -> io::Result<()> {
        match args.format {
            CheckFormat::Json => {
                let text = serde_json::to_string_pretty(report).map_err(io::Error::other)?;
                writeln!(out, "{text}")
            }
            CheckFormat::Text => {
                for v in &report.violations {
                    let kind = if v.kind == "runtime" {
                        String::new()
                    } else {
                        format!(" ({} import)", v.kind)
                    };
                    writeln!(out, "{}:{}: {}{kind}", v.file, v.line, v.message)?;
                }
                for name in &report.unmatched {
                    writeln!(
                        out,
                        "{}: `{name}` matches no module or imported package",
                        report.config_file
                    )?;
                }
                let plural =
                    |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
                writeln!(
                    out,
                    "{} in {} checked against {} and {} from {}",
                    plural(report.violations.len(), "violation"),
                    plural(report.imports_checked, "import statement"),
                    plural(report.layers.len(), "layer"),
                    plural(report.forbidden.len(), "forbidden import"),
                    report.config_file
                )
            }
        }
    };
    write(out).map_err(|e| fail(e.to_string()))?;
    Ok(u8::from(failed))
}

fn run_view(view: View, common: &Common, out: &mut dyn Write) -> Result<(), Failure> {
    let analysis = common.source.analyze().map_err(fail)?;
    let (text, default_name) = match common.format {
        Format::Json => (
            serde_json::to_string(&analysis).map_err(|e| fail(e.to_string()))?,
            None,
        ),
        Format::Html => (
            render_html(
                view,
                &analysis,
                &RenderOptions {
                    show_stdlib: common.stdlib,
                },
            )
            .map_err(|e| fail(e.to_string()))?,
            Some(format!(
                "{}-{}.chartedcode.html",
                analysis.root,
                view.name()
            )),
        ),
    };
    let written = match (&common.output, default_name) {
        (Some(path), _) => write_file(path, &text),
        (None, Some(name)) => {
            let path = PathBuf::from(name);
            write_file(&path, &text)
                .and_then(|()| writeln!(out, "wrote {}", path.display()).map_err(|e| e.to_string()))
        }
        (None, None) => writeln!(out, "{text}").map_err(|e| e.to_string()),
    };
    written.map_err(fail)
}

fn write_file(path: &std::path::Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Run the command line with `argv` against the process's standard streams.
#[must_use]
pub fn run(argv: Vec<String>) -> u8 {
    execute(argv, &mut io::stdout(), &mut io::stderr())
}

/// Like [`run`], but returns the status, standard output and standard error instead of writing them.
#[must_use]
pub fn run_captured(argv: Vec<String>) -> (u8, Vec<u8>, Vec<u8>) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = execute(argv, &mut out, &mut err);
    (status, out, err)
}
