//! Analysing a project: from a path to its dependency graph, routes, entry points and configuration.

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::ctx::Ctx;
use crate::model::{unique_ids, Analysis, EntryPoint, Route, SCHEMA_VERSION};
use crate::resolve::Resolver;
use crate::{calls, classes, config, contracts, deps, discover, entry, http, parse, pyproject};

/// What to analyse and which files to leave out.
#[derive(Clone, Debug)]
pub struct Options {
    /// Skip files matched by `.gitignore` and `.ignore` files.
    pub respect_gitignore: bool,
    /// The `pyproject.toml` to read rules and scripts from; by default the nearest one at or above the
    /// analysed path, within its git checkout.
    pub pyproject: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            respect_gitignore: true,
            pyproject: None,
        }
    }
}

/// Why a project could not be analysed.
#[derive(Debug)]
pub enum Error {
    /// The path could not be read.
    Io(PathBuf, io::Error),
    /// The path holds no Python files (after ignore files were applied).
    NoPythonFiles(PathBuf),
    /// The `pyproject.toml` could not be read, or its `[tool.chartedcode]` table is malformed.
    Config(PathBuf, String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(path, e) => write!(f, "cannot read {}: {e}", path.display()),
            Self::NoPythonFiles(path) => {
                write!(f, "no Python files found under {}", path.display())
            }
            Self::Config(path, message) => write!(f, "{}: {message}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// `path` relative to `root_dir`, climbing with `..` when it lies above it, so the result is the same on
/// every machine.
fn relative_to(path: &Path, root_dir: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    for (up, ancestor) in root_dir.ancestors().enumerate() {
        if let Ok(rest) = path.strip_prefix(ancestor) {
            let mut out = "../".repeat(up);
            out.push_str(&rest.to_string_lossy().replace('\\', "/"));
            return out;
        }
    }
    path.to_string_lossy().into_owned()
}

/// Analyse the Python file or directory at `path`.
///
/// # Errors
///
/// [`Error::Io`] if `path` cannot be read; [`Error::NoPythonFiles`] if it holds nothing to analyse;
/// [`Error::Config`] if the `pyproject.toml` is unreadable or its rules are malformed.
pub fn analyze(path: &Path, options: &Options) -> Result<Analysis, Error> {
    let sources = discover::python_files(path, options.respect_gitignore)
        .map_err(|e| Error::Io(path.to_path_buf(), e))?;
    if sources.files.is_empty() {
        return Err(Error::NoPythonFiles(path.to_path_buf()));
    }
    let root_dir = &sources.root_dir;
    let pyproject = options
        .pyproject
        .clone()
        .or_else(|| pyproject::find(root_dir))
        .map(|p| pyproject::load(&p).map_err(|m| Error::Config(p.clone(), m)))
        .transpose()?;
    let config_file = pyproject
        .as_ref()
        .map(|p| relative_to(&p.path, root_dir))
        .unwrap_or_default();

    let project = parse::load_project(root_dir, &sources.files);
    let resolver = Resolver::new(&project.mods, &project.classes, &project.funcs);
    let class_graph = classes::build(&project, &resolver);
    let dep_graph = deps::build(&project, &resolver, root_dir);
    let call_graph = calls::build(&project, &resolver, &class_graph, &dep_graph.keys);
    let (contracts, violating) = match pyproject.as_ref().and_then(|p| p.rules.as_ref()) {
        Some(rules) => {
            let (report, violating) = contracts::check(
                rules,
                config_file.clone(),
                &dep_graph.keys,
                &dep_graph.imports,
            );
            (Some(report), violating)
        }
        None => (None, BTreeSet::new()),
    };
    let levels = deps::levels(&dep_graph, &violating);

    let cx = Ctx::new(
        &project,
        &resolver,
        &class_graph,
        &call_graph,
        &dep_graph.keys,
    );
    let web = http::build(&cx);
    let commands = entry::commands(&cx);
    let settings = config::build(&cx, &commands);
    let scripts = pyproject
        .as_ref()
        .map(|p| p.scripts.clone())
        .unwrap_or_default();
    let raw_entries = entry::build(&cx, &scripts, &config_file, &web.routes, &commands);

    let routes = web
        .routes
        .iter()
        .map(|r| {
            let reach = r.handler.map(|h| cx.reach(h)).unwrap_or_default();
            Route {
                framework: r.framework.clone(),
                method: r.method.clone(),
                path: r.path.clone(),
                handler: r.handler.map(|h| cx.fid(h).to_string()),
                handler_text: r.handler_text.clone(),
                file: r.file.clone(),
                line: r.line,
                mounted: r.mounted,
                modules: cx.modules_of(&reach),
                outbound: web
                    .outbound_func
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| reach.contains(f))
                    .map(|(i, _)| i)
                    .collect(),
                config: reach
                    .iter()
                    .flat_map(|&f| settings.by_function[f].iter().cloned())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            }
        })
        .collect();
    let entry_ids = unique_ids(raw_entries.iter().map(|e| format!("{}:{}", e.kind, e.name)));
    let entry_points = raw_entries
        .iter()
        .zip(entry_ids)
        .map(|(e, id)| {
            let reach = e.func.map(|f| cx.reach(f)).unwrap_or_default();
            EntryPoint {
                id,
                kind: e.kind.into(),
                name: e.name.clone(),
                function: e.func.map(|f| cx.fid(f).to_string()),
                file: e.file.clone(),
                line: e.line,
                modules: cx.modules_of(&reach),
                reach: reach.into_iter().collect(),
            }
        })
        .collect();
    let root = root_dir.file_name().map_or_else(
        || "project".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    Ok(Analysis {
        schema_version: SCHEMA_VERSION,
        root,
        files: project.files,
        parse_failures: project.parse_failures.clone(),
        modules: dep_graph.modules,
        imports: dep_graph.imports,
        externals: dep_graph.externals,
        deps: levels,
        contracts,
        functions: call_graph.functions.clone(),
        calls: call_graph.calls.clone(),
        call_stats: call_graph.stats.clone(),
        entry_points,
        routes,
        outbound: web.outbound,
        config_sources: settings.sources,
        config_uses: settings.uses,
        config_stats: settings.stats,
    })
}
