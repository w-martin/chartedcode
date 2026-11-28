//! chartedcode: how a Python project fits together — package dependencies and their direction, the HTTP
//! and RPC surface, and the flow from entry points, with where configuration comes from — as
//! self-contained HTML.

mod analysis;
mod bundle;
mod calls;
mod classes;
pub mod cli;
mod config;
mod contracts;
mod ctx;
mod deps;
mod discover;
mod entry;
mod http;
mod model;
mod modules;
mod parse;
mod pyproject;
mod render;
mod resolve;
mod stdlib;

pub use analysis::{analyze, Error, Options};
pub use bundle::{write_bundle, Manifest, ManifestFile, Summary, MANIFEST_VERSION};
pub use model::{
    Analysis, CallEdge, CallStats, ConfigSource, ConfigStats, ConfigUse, ContractReport, DepEdge,
    DepLevel, DepNode, EntryPoint, ExternalPackage, ForbiddenRule, FunctionNode, ImportEdge,
    ModuleNode, OutboundCall, Route, Violation, SCHEMA_VERSION,
};
pub use render::{render_html, RenderOptions, View};
