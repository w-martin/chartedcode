//! Writing the self-contained HTML pages.
//!
//! Each page holds its data, the layout engine and the viewer code, so it works offline and needs no server.

use serde::Serialize;

use crate::bundle::{summary, Summary};
use crate::model::{
    Analysis, CallEdge, ConfigSource, ConfigUse, ContractReport, DepLevel, EntryPoint,
    ExternalPackage, FunctionNode, ImportEdge, ModuleNode, OutboundCall, Route,
};

/// elkjs 0.11.0, unmodified (EPL-2.0; see NOTICE). Its checksum is recorded beside it and tested.
const ELK: &str = include_str!("../assets/elk.bundled.js");
const DEPS: &str = include_str!("../assets/deps.html");
const API: &str = include_str!("../assets/api.html");
const FLOW: &str = include_str!("../assets/flow.html");
const INDEX: &str = include_str!("../assets/index.html");

/// Which page to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Packages and the direction of their imports, with cycles, layers and declared rules.
    Deps,
    /// The HTTP and RPC routes served and the requests made.
    Api,
    /// From each entry point: the packages it reaches and the configuration they get.
    Flow,
}

impl View {
    /// The name used in file names and messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Deps => "deps",
            Self::Api => "api",
            Self::Flow => "flow",
        }
    }
}

/// How the page starts out.
#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    /// Start with standard-library packages shown in the dependency graph.
    pub show_stdlib: bool,
}

#[derive(Serialize)]
struct Config {
    #[serde(rename = "showStdlib")]
    show_stdlib: bool,
}

#[derive(Serialize)]
struct DepsData<'a> {
    root: &'a str,
    files: usize,
    modules: &'a [ModuleNode],
    imports: &'a [ImportEdge],
    externals: &'a [ExternalPackage],
    deps: &'a [DepLevel],
    contracts: &'a Option<ContractReport>,
}

#[derive(Serialize)]
struct ApiData<'a> {
    root: &'a str,
    files: usize,
    routes: &'a [Route],
    outbound: &'a [OutboundCall],
    config_sources: &'a [ConfigSource],
}

#[derive(Serialize)]
struct FlowData<'a> {
    root: &'a str,
    files: usize,
    functions: &'a [FunctionNode],
    calls: &'a [CallEdge],
    entry_points: &'a [EntryPoint],
    config_sources: &'a [ConfigSource],
    config_uses: &'a [ConfigUse],
    max_depth: usize,
}

/// JSON that is safe inside a `<script>` element: `<` is written as `<`, so `</script>` and `<!--` cannot appear.
fn script_safe(json: &str) -> String {
    json.replace('<', "\\u003c")
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Fill the `@@NAME@@` slots of `template` in one pass: the values are never searched for slots themselves,
/// so source text that happens to contain `@@ELK@@` stays text.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out =
        String::with_capacity(template.len() + values.iter().map(|(_, v)| v.len()).sum::<usize>());
    let mut rest = template;
    while let Some((at, slot, value)) = values
        .iter()
        .filter_map(|(slot, value)| rest.find(slot).map(|at| (at, *slot, *value)))
        .min_by_key(|(at, _, _)| *at)
    {
        out.push_str(&rest[..at]);
        out.push_str(value);
        rest = &rest[at + slot.len()..];
    }
    out.push_str(rest);
    out
}

/// The page for `view` over `analysis`.
///
/// # Errors
///
/// If the analysis cannot be written as JSON.
pub fn render_html(
    view: View,
    analysis: &Analysis,
    options: &RenderOptions,
) -> Result<String, serde_json::Error> {
    let root = analysis.root.as_str();
    let files = analysis.files;
    let (template, data) = match view {
        View::Deps => (
            DEPS,
            serde_json::to_string(&DepsData {
                root,
                files,
                modules: &analysis.modules,
                imports: &analysis.imports,
                externals: &analysis.externals,
                deps: &analysis.deps,
                contracts: &analysis.contracts,
            })?,
        ),
        View::Api => (
            API,
            serde_json::to_string(&ApiData {
                root,
                files,
                routes: &analysis.routes,
                outbound: &analysis.outbound,
                config_sources: &analysis.config_sources,
            })?,
        ),
        View::Flow => (
            FLOW,
            serde_json::to_string(&FlowData {
                root,
                files,
                functions: &analysis.functions,
                calls: &analysis.calls,
                entry_points: &analysis.entry_points,
                config_sources: &analysis.config_sources,
                config_uses: &analysis.config_uses,
                max_depth: analysis.deps.len().max(1),
            })?,
        ),
    };
    let config = serde_json::to_string(&Config {
        show_stdlib: options.show_stdlib,
    })?;
    Ok(fill(
        template,
        &[
            ("@@TITLE@@", &escape_html(root)),
            ("@@CONFIG@@", &script_safe(&config)),
            ("@@DATA@@", &script_safe(&data)),
            ("@@ELK@@", ELK),
        ],
    ))
}

#[derive(Serialize)]
struct IndexData<'a> {
    root: &'a str,
    version: &'static str,
    summary: Summary,
}

/// The front page: totals, and tabs that show the other pages (which sit beside it in the same directory).
///
/// # Errors
///
/// If the summary cannot be written as JSON.
pub(crate) fn render_index(analysis: &Analysis) -> Result<String, serde_json::Error> {
    let data = serde_json::to_string(&IndexData {
        root: &analysis.root,
        version: env!("CARGO_PKG_VERSION"),
        summary: summary(analysis),
    })?;
    Ok(fill(
        INDEX,
        &[
            ("@@TITLE@@", &escape_html(&analysis.root)),
            ("@@DATA@@", &script_safe(&data)),
        ],
    ))
}
