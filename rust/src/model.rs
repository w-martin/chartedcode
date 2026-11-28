//! Plain data the analysis builds: what was read from the source, and the JSON layout of the result.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub(crate) enum Binding {
    Mod(String),
    Sym(String, String),
}

/// Whether an import runs when the module is imported, only under `TYPE_CHECKING`, or inside a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ImportKind {
    Runtime,
    TypeChecking,
    Deferred,
}

impl ImportKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::TypeChecking => "type-checking",
            Self::Deferred => "deferred",
        }
    }
}

/// One `import` or `from ... import` statement, with relative imports made absolute.
pub(crate) struct ImportStmt {
    pub(crate) base: String,
    /// The names of a `from` import (`*` for a star import); empty for `import x`.
    pub(crate) names: Vec<String>,
    pub(crate) is_from: bool,
    pub(crate) line: usize,
    pub(crate) kind: ImportKind,
}

pub(crate) struct Module {
    pub(crate) rel: String,
    pub(crate) scope: PathBuf,
    pub(crate) dotted: String,
    pub(crate) is_init: bool,
    pub(crate) bindings: HashMap<String, Binding>,
    pub(crate) stars: Vec<String>,
    pub(crate) imports: Vec<ImportStmt>,
}

pub(crate) struct Attr {
    pub(crate) name: String,
    pub(crate) refs: Vec<String>,
    pub(crate) line: usize,
}

pub(crate) struct Class {
    pub(crate) module: usize,
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) bases: Vec<String>,
    pub(crate) methods: Vec<String>,
    pub(crate) attrs: Vec<Attr>,
    pub(crate) ctor_attrs: Vec<(String, String)>,
    /// `env_prefix` of a pydantic settings class, when written as a literal.
    pub(crate) env_prefix: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) enum Callee {
    Name(String),
    Dotted(Vec<String>),
    Super(String),
    Other,
}

/// Something an expression's value comes from: a name or attribute chain, a call (by index into the
/// function's call sites), or a subscript of a chain with a literal key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ref {
    Chain(Vec<String>),
    Call(usize),
    Sub(Vec<String>, Option<String>),
}

/// An argument of a call or decorator.
#[derive(Clone, Debug)]
pub(crate) struct Arg {
    pub(crate) keyword: Option<String>,
    /// A string literal's value.
    pub(crate) literal: Option<String>,
    /// The source text, for f-strings and other expressions.
    pub(crate) text: String,
    pub(crate) is_fstring: bool,
    pub(crate) chain: Option<Vec<String>>,
    pub(crate) refs: Vec<Ref>,
    /// The string literals of a list or tuple (`methods=["GET", "POST"]`).
    pub(crate) list: Vec<String>,
}

pub(crate) struct CallSite {
    pub(crate) callee: Callee,
    pub(crate) passed: Vec<Callee>,
    pub(crate) args: Vec<Arg>,
    pub(crate) line: usize,
    /// For a method called on the result of another call (`build()`.`parse_args()`), that call and the method.
    pub(crate) on_call: Option<(usize, String)>,
}

/// Where an assigned value goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Name(String),
    SelfAttr(String),
}

pub(crate) struct Assign {
    pub(crate) target: Target,
    pub(crate) refs: Vec<Ref>,
}

/// An attribute chain (`a.b.c`) or a subscript with a literal key (`a["k"]`) read in a function.
pub(crate) struct Read {
    pub(crate) chain: Vec<String>,
    pub(crate) key: Option<String>,
    pub(crate) line: usize,
}

pub(crate) struct Decorator {
    pub(crate) chain: Vec<String>,
    pub(crate) is_call: bool,
    pub(crate) args: Vec<Arg>,
    pub(crate) line: usize,
}

pub(crate) struct Param {
    pub(crate) name: String,
    pub(crate) refs: Vec<String>,
    /// The callee chain of a default value that is a call (`typer.Option(...)`).
    pub(crate) default_call: Option<Vec<String>>,
}

pub(crate) struct Func {
    pub(crate) module: usize,
    pub(crate) owner: Option<usize>,
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) params: Vec<Param>,
    /// The names the return annotation mentions.
    pub(crate) returns: Vec<String>,
    pub(crate) decorators: Vec<Decorator>,
    pub(crate) calls: Vec<CallSite>,
    pub(crate) locals: HashMap<String, Vec<String>>,
    pub(crate) assigns: Vec<Assign>,
    pub(crate) reads: Vec<Read>,
    /// A module's top-level code that holds `if __name__ == "__main__":`.
    pub(crate) main_guard: bool,
}

/// Everything read from the source files, before names are resolved.
pub(crate) struct Project {
    pub(crate) mods: Vec<Module>,
    pub(crate) classes: Vec<Class>,
    pub(crate) funcs: Vec<Func>,
    pub(crate) parse_failures: Vec<String>,
    pub(crate) files: usize,
}

/// The version of the JSON layout below; it changes when a field is renamed, removed or reinterpreted.
pub const SCHEMA_VERSION: u32 = 2;

/// The result of analysing a project: how its packages depend on each other, what it serves and calls over
/// HTTP and RPC, where it starts, what it calls from there, and where its configuration comes from.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Analysis {
    pub schema_version: u32,
    pub root: String,
    pub files: usize,
    pub parse_failures: Vec<String>,
    pub modules: Vec<ModuleNode>,
    pub imports: Vec<ImportEdge>,
    pub externals: Vec<ExternalPackage>,
    pub deps: Vec<DepLevel>,
    pub contracts: Option<ContractReport>,
    pub functions: Vec<FunctionNode>,
    pub calls: Vec<CallEdge>,
    pub call_stats: CallStats,
    pub entry_points: Vec<EntryPoint>,
    pub routes: Vec<Route>,
    pub outbound: Vec<OutboundCall>,
    pub config_sources: Vec<ConfigSource>,
    pub config_uses: Vec<ConfigUse>,
    pub config_stats: ConfigStats,
}

/// A module of the project. `id` is its dotted name; modules outside any package that sit in a
/// subdirectory are named after that directory (`tests.test_x`), and a name found under two source roots
/// is prefixed with the root (`copy2/app.core`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ModuleNode {
    pub id: String,
    pub file: String,
    pub package: bool,
}

/// A package outside the project, by its top-level import name.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ExternalPackage {
    pub id: String,
    pub name: String,
    /// `stdlib` or `third-party`.
    pub kind: String,
}

/// The import statements from one module to another (or to an external package), of one kind
/// (`runtime`, `type-checking` or `deferred`, for imports inside a function).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ImportEdge {
    pub from: String,
    pub to: String,
    pub kind: String,
    /// The names imported (`from x import a, b`); empty when the whole module is imported.
    pub names: Vec<String>,
    pub file: String,
    pub lines: Vec<usize>,
}

/// The dependency graph with modules merged into packages of `depth` dotted segments.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DepLevel {
    pub depth: usize,
    pub nodes: Vec<DepNode>,
    pub edges: Vec<DepEdge>,
    /// Groups of packages that import each other, directly or through others (runtime imports only).
    pub cycles: Vec<Vec<String>>,
}

/// A package at one depth. `layer` 0 imports no other package of the project; each layer above imports
/// only layers below it, once the edges marked `back` are set aside.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DepNode {
    pub id: String,
    pub modules: usize,
    pub layer: usize,
    pub cycle: Option<usize>,
    /// `stdlib` or `third-party` for a package outside the project.
    pub external: Option<String>,
}

/// One package importing another. `back` marks an import that points up against the layering (part of a
/// cycle, or a type-checking import of a higher layer); `via` indexes the module-level `imports` behind it.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DepEdge {
    pub from: String,
    pub to: String,
    pub statements: usize,
    pub kinds: Vec<String>,
    pub names: Vec<String>,
    pub back: bool,
    pub violation: bool,
    pub via: Vec<usize>,
}

/// The rules of `[tool.chartedcode]` and the imports that break them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ContractReport {
    pub config_file: String,
    /// Top layer first; packages in one entry are peers and may not import each other.
    pub layers: Vec<Vec<String>>,
    pub forbidden: Vec<ForbiddenRule>,
    pub ignore_type_checking: bool,
    /// Names in the rules that match no module or external package.
    pub unmatched: Vec<String>,
    pub imports_checked: usize,
    pub violations: Vec<Violation>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ForbiddenRule {
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Violation {
    /// `layers` or `forbidden`.
    pub rule: String,
    pub from: String,
    pub to: String,
    pub kind: String,
    pub file: String,
    pub line: usize,
    pub message: String,
}

/// A function or method, a module's top-level code (`<module>`), or the implicit constructor of a class (`synthetic`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct FunctionNode {
    pub id: String,
    pub name: String,
    pub module: String,
    pub file: String,
    pub line: usize,
    pub unresolved: usize,
    pub unresolved_examples: Vec<String>,
    pub synthetic: bool,
}

/// Calls from one function to another, merged by kind and evidence, with the order of each call in the caller.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CallEdge {
    pub kind: String,
    pub from: String,
    pub to: String,
    pub evidence: String,
    pub count: usize,
    pub steps: Vec<usize>,
    pub written: String,
}

/// Totals over all calls.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct CallStats {
    pub functions: usize,
    pub call_sites_resolved: usize,
    pub unresolved: usize,
    pub ignored_builtin_or_complex: usize,
    pub evidence: BTreeMap<String, usize>,
}

/// Where the program starts: a `[project.scripts]` entry, a `__main__` module or guard, a click or typer
/// command, or a route handler. `reach` indexes `functions` reachable from it through traced calls.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct EntryPoint {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub function: Option<String>,
    pub file: String,
    pub line: usize,
    pub reach: Vec<usize>,
    pub modules: Vec<String>,
}

/// An HTTP route or RPC method the project serves.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Route {
    pub framework: String,
    pub method: String,
    pub path: String,
    pub handler: Option<String>,
    pub handler_text: String,
    pub file: String,
    pub line: usize,
    /// False when the router or blueprint was never seen being mounted, so the path may lack a prefix.
    pub mounted: bool,
    /// Modules the handler reaches through traced calls.
    pub modules: Vec<String>,
    /// Indices into `outbound` of calls made from the handler or anything it reaches.
    pub outbound: Vec<usize>,
    /// Ids of the configuration the handler or anything it reaches reads.
    pub config: Vec<String>,
}

/// An HTTP request the project makes.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct OutboundCall {
    pub library: String,
    pub method: String,
    pub url: String,
    /// `literal`, `template` (an f-string) or `dynamic`.
    pub url_kind: String,
    pub function: String,
    pub file: String,
    pub line: usize,
}

/// Where a setting comes from: an environment variable, a command-line argument or option, a field of a
/// settings class, or a file that is loaded. Members of a group (`group`) are the arguments of one parser,
/// or the fields of one settings class.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ConfigSource {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub group: Option<String>,
    pub file: String,
    pub line: usize,
    pub function: Option<String>,
}

/// A function that gets a setting: it reads it itself (`direct`), is handed it as a parameter (`param`), or
/// reads it from an attribute of `self` (`attribute`). `field` is the field read from a group, when known.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ConfigUse {
    pub source: String,
    pub function: String,
    pub how: String,
    pub field: Option<String>,
    pub line: usize,
}

/// How far the configuration could be followed.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct ConfigStats {
    pub sources: usize,
    pub uses: usize,
    /// Settings passed to a call the tool could not follow.
    pub passed_to_untraced: usize,
}

/// Make `names` unique by numbering repeats (`name`, `name#2`, ...), keeping their order.
pub(crate) fn unique_ids(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    names
        .map(|base| {
            let n = seen.entry(base.clone()).or_default();
            *n += 1;
            if *n == 1 {
                base
            } else {
                format!("{base}#{n}")
            }
        })
        .collect()
}
