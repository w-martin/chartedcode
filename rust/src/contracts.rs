//! Checking imports against the declared layers and forbidden imports.

use std::collections::BTreeSet;

use crate::model::{ContractReport, ImportEdge, ImportKind, Violation};
use crate::pyproject::Rules;

/// Whether the module or external package `key` is `name` or inside it.
fn under(key: &str, name: &str) -> bool {
    let key = key.strip_prefix("ext:").unwrap_or(key);
    key == name
        || key
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('.'))
}

/// The layer `key` belongs to and the most specific name that put it there.
fn layer_of<'a>(rules: &'a Rules, key: &str) -> Option<(usize, &'a str)> {
    rules
        .layers
        .iter()
        .enumerate()
        .flat_map(|(i, names)| names.iter().map(move |n| (i, n.as_str())))
        .filter(|(_, n)| under(key, n))
        .max_by_key(|(_, n)| n.len())
}

/// The report for `imports` under `rules`, and the indices of `imports` that break one.
pub(crate) fn check(
    rules: &Rules,
    config_file: String,
    module_keys: &[String],
    imports: &[ImportEdge],
) -> (ContractReport, BTreeSet<usize>) {
    let mut violations = vec![];
    let mut violating = BTreeSet::new();
    let mut checked = 0;
    for (i, e) in imports.iter().enumerate() {
        if rules.ignore_type_checking && e.kind == ImportKind::TypeChecking.name() {
            continue;
        }
        checked += e.lines.len();
        let mut found: Vec<(&str, String)> = vec![];
        if let (Some((lf, nf)), Some((lt, nt))) = (layer_of(rules, &e.from), layer_of(rules, &e.to))
        {
            if lt < lf {
                found.push((
                    "layers",
                    format!(
                        "{} imports {}: layer `{nf}` may not import `{nt}`, which is above it",
                        e.from, e.to
                    ),
                ));
            } else if lt == lf && nf != nt {
                found.push((
                    "layers",
                    format!(
                        "{} imports {}: `{nf}` and `{nt}` are peers in one layer",
                        e.from, e.to
                    ),
                ));
            }
        }
        for rule in &rules.forbidden {
            if under(&e.from, &rule.from) && under(&e.to, &rule.to) {
                found.push((
                    "forbidden",
                    format!(
                        "{} imports {}: `{}` may not import `{}`",
                        e.from, e.to, rule.from, rule.to
                    ),
                ));
            }
        }
        if found.is_empty() {
            continue;
        }
        let shown = |k: &str| k.strip_prefix("ext:").unwrap_or(k).to_string();
        let found: Vec<(&str, String)> = found
            .into_iter()
            .map(|(r, m)| (r, m.replacen(&e.to, &shown(&e.to), 1)))
            .collect();
        violating.insert(i);
        for (rule, message) in found {
            for &line in &e.lines {
                violations.push(Violation {
                    rule: rule.into(),
                    from: e.from.clone(),
                    to: e.to.clone(),
                    kind: e.kind.clone(),
                    file: e.file.clone(),
                    line,
                    message: message.clone(),
                });
            }
        }
    }
    violations.sort_by(|a, b| (&a.file, a.line, &a.message).cmp(&(&b.file, b.line, &b.message)));
    let externals: BTreeSet<&str> = imports
        .iter()
        .filter_map(|e| e.to.strip_prefix("ext:"))
        .collect();
    let matches_anything = |name: &str| {
        module_keys.iter().any(|k| under(k, name)) || externals.iter().any(|x| under(x, name))
    };
    let named: BTreeSet<&str> = rules
        .layers
        .iter()
        .flatten()
        .map(String::as_str)
        .chain(
            rules
                .forbidden
                .iter()
                .flat_map(|r| [r.from.as_str(), r.to.as_str()]),
        )
        .collect();
    let unmatched = named
        .into_iter()
        .filter(|n| !matches_anything(n))
        .map(str::to_string)
        .collect();
    (
        ContractReport {
            config_file,
            layers: rules.layers.clone(),
            forbidden: rules.forbidden.clone(),
            ignore_type_checking: rules.ignore_type_checking,
            unmatched,
            imports_checked: checked,
            violations,
        },
        violating,
    )
}
