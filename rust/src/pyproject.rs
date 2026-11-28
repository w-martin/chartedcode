//! Reading `pyproject.toml`: the `[project.scripts]` entry points and the rules of `[tool.chartedcode]`.

use std::path::{Path, PathBuf};

use toml::{Table, Value};

use crate::model::ForbiddenRule;

/// The import rules a project declares.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Rules {
    /// Top layer first; the names in one entry are peers.
    pub(crate) layers: Vec<Vec<String>>,
    pub(crate) forbidden: Vec<ForbiddenRule>,
    pub(crate) ignore_type_checking: bool,
}

pub(crate) struct Pyproject {
    /// The file, as given or as found.
    pub(crate) path: PathBuf,
    /// `name = "module:function"` from `[project.scripts]` and `[project.gui-scripts]`.
    pub(crate) scripts: Vec<(String, String)>,
    pub(crate) rules: Option<Rules>,
}

/// The nearest `pyproject.toml` at or above `start`, stopping at the top of a git checkout.
pub(crate) fn find(start: &Path) -> Option<PathBuf> {
    let mut dir = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    loop {
        let candidate = dir.join("pyproject.toml");
        if candidate.is_file() {
            return Some(candidate);
        }
        if dir.join(".git").exists() {
            return None;
        }
        dir = dir.parent()?.to_path_buf();
    }
}

fn strings(value: &Value, what: &str) -> Result<Vec<String>, String> {
    match value {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(items) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{what}: expected a string, found {v}"))
            })
            .collect(),
        other => Err(format!(
            "{what}: expected a string or a list of strings, found {other}"
        )),
    }
}

fn rules(table: &Table) -> Result<Rules, String> {
    const KNOWN: [&str; 3] = ["layers", "forbidden", "ignore_type_checking"];
    if let Some(unknown) = table.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(format!(
            "[tool.chartedcode]: unknown key `{unknown}` (known: {})",
            KNOWN.join(", ")
        ));
    }
    let layers = match table.get("layers") {
        None => vec![],
        Some(Value::Array(entries)) => entries
            .iter()
            .enumerate()
            .map(|(i, e)| strings(e, &format!("[tool.chartedcode] layers[{i}]")))
            .collect::<Result<_, _>>()?,
        Some(other) => {
            return Err(format!(
                "[tool.chartedcode] layers: expected a list, found {other}"
            ))
        }
    };
    let forbidden = match table.get("forbidden") {
        None => vec![],
        Some(Value::Array(entries)) => entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let what = format!("[tool.chartedcode] forbidden[{i}]");
                let t = e.as_table().ok_or_else(|| {
                    format!("{what}: expected {{ from = \"...\", to = \"...\" }}")
                })?;
                let get = |k: &str| {
                    t.get(k)
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| format!("{what}: `{k}` must be a string"))
                };
                Ok(ForbiddenRule {
                    from: get("from")?,
                    to: get("to")?,
                })
            })
            .collect::<Result<_, String>>()?,
        Some(other) => {
            return Err(format!(
                "[tool.chartedcode] forbidden: expected a list, found {other}"
            ))
        }
    };
    let ignore_type_checking = match table.get("ignore_type_checking") {
        None => true,
        Some(Value::Boolean(b)) => *b,
        Some(other) => {
            return Err(format!(
                "[tool.chartedcode] ignore_type_checking: expected true or false, found {other}"
            ))
        }
    };
    Ok(Rules {
        layers,
        forbidden,
        ignore_type_checking,
    })
}

/// Read `path`.
///
/// # Errors
///
/// A message when the file cannot be read, is not TOML, or `[tool.chartedcode]` is malformed.
pub(crate) fn load(path: &Path) -> Result<Pyproject, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read: {e}"))?;
    let doc: Table = text
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_string())?;
    let mut scripts = vec![];
    if let Some(project) = doc.get("project").and_then(Value::as_table) {
        for key in ["scripts", "gui-scripts"] {
            if let Some(t) = project.get(key).and_then(Value::as_table) {
                scripts.extend(
                    t.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))),
                );
            }
        }
    }
    let rules = match doc
        .get("tool")
        .and_then(Value::as_table)
        .and_then(|t| t.get("chartedcode"))
    {
        None => None,
        Some(Value::Table(t)) => Some(rules(t)?),
        Some(other) => {
            return Err(format!(
                "[tool.chartedcode]: expected a table, found {other}"
            ))
        }
    };
    Ok(Pyproject {
        path: path.to_path_buf(),
        scripts,
        rules,
    })
}
