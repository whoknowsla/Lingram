//! The catalogs checked against each other and against the code that reads
//! them.
//!
//! Fluent identifiers are strings, so the compiler cannot say that a message
//! exists, that a translation is complete, or that a caller passes the
//! variables a sentence needs. These tests do instead: every `t!("…")` in
//! the workspace is found, and checked against every language.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use fluent_syntax::ast;

/// Messages read by `tg-i18n` itself rather than through `t!`.
const INTERNAL: [&str; 2] = ["language-name", "number-decimal-separator"];

/// One language: message identifier → the variables it reads, including
/// those of the messages it refers to.
type Messages = BTreeMap<String, BTreeSet<String>>;

struct Parsed {
    variables: BTreeSet<String>,
    references: BTreeSet<String>,
}

fn catalogs() -> Vec<(&'static str, Messages)> {
    tg_i18n::sources()
        .iter()
        .map(|(code, files)| (*code, messages(code, files)))
        .collect()
}

fn messages(code: &str, files: &[(&str, &str)]) -> Messages {
    let mut parsed: BTreeMap<String, Parsed> = BTreeMap::new();
    for (name, source) in files {
        let resource = fluent_syntax::parser::parse(*source)
            .unwrap_or_else(|(_, errors)| panic!("{code}/{name} does not parse: {errors:?}"));
        for entry in resource.body {
            match entry {
                ast::Entry::Message(message) => {
                    let id = message.id.name.to_owned();
                    let mut found = Parsed {
                        variables: BTreeSet::new(),
                        references: BTreeSet::new(),
                    };
                    let value = message
                        .value
                        .as_ref()
                        .unwrap_or_else(|| panic!("{code}/{name}: {id} has no value"));
                    walk_pattern(value, &mut found);
                    assert!(
                        parsed.insert(id.clone(), found).is_none(),
                        "{code}: {id} is defined twice (again in {name})"
                    );
                }
                ast::Entry::Junk { content } => panic!("{code}/{name}: junk {content:?}"),
                _ => {}
            }
        }
    }
    // Fold in what referenced messages read: they are formatted with the
    // same arguments as the message that includes them.
    parsed
        .keys()
        .map(|id| {
            let mut variables = BTreeSet::new();
            let mut stack = vec![id.as_str()];
            let mut seen = BTreeSet::new();
            while let Some(next) = stack.pop() {
                if !seen.insert(next) {
                    continue;
                }
                let found = parsed
                    .get(next)
                    .unwrap_or_else(|| panic!("{code}: {id} refers to missing {next}"));
                variables.extend(found.variables.iter().cloned());
                stack.extend(found.references.iter().map(String::as_str));
            }
            (id.clone(), variables)
        })
        .collect()
}

fn walk_pattern(pattern: &ast::Pattern<&str>, found: &mut Parsed) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            walk_expression(expression, found);
        }
    }
}

fn walk_expression(expression: &ast::Expression<&str>, found: &mut Parsed) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            walk_inline(selector, found);
            for variant in variants {
                walk_pattern(&variant.value, found);
            }
        }
        ast::Expression::Inline(inline) => walk_inline(inline, found),
    }
}

fn walk_inline(inline: &ast::InlineExpression<&str>, found: &mut Parsed) {
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            found.variables.insert(id.name.to_owned());
        }
        ast::InlineExpression::MessageReference { id, .. } => {
            found.references.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            for argument in &arguments.positional {
                walk_inline(argument, found);
            }
            for named in &arguments.named {
                walk_inline(&named.value, found);
            }
        }
        ast::InlineExpression::Placeable { expression } => walk_expression(expression, found),
        _ => {}
    }
}

#[test]
fn every_language_translates_every_english_message() {
    let catalogs = catalogs();
    let (_, english) = &catalogs[0];
    for (code, messages) in &catalogs[1..] {
        let missing: Vec<&String> = english
            .keys()
            .filter(|id| !messages.contains_key(*id))
            .collect();
        let extra: Vec<&String> = messages
            .keys()
            .filter(|id| !english.contains_key(*id))
            .collect();
        assert!(
            missing.is_empty(),
            "{code} lacks {} messages: {missing:?}",
            missing.len()
        );
        assert!(
            extra.is_empty(),
            "{code} has messages English does not: {extra:?}"
        );
    }
}

#[test]
fn every_message_formats_cleanly_in_every_language() {
    let catalogs = catalogs();
    for (code, files) in tg_i18n::sources() {
        let (_, messages) = catalogs.iter().find(|(c, _)| c == code).unwrap();
        let mut bundle = FluentBundle::new(vec![code.parse().unwrap()]);
        bundle.set_use_isolating(false);
        for (name, source) in *files {
            let resource = FluentResource::try_new((*source).to_owned())
                .unwrap_or_else(|_| panic!("{code}/{name} does not parse"));
            bundle
                .add_resource(resource)
                .unwrap_or_else(|errors| panic!("{code}/{name}: {errors:?}"));
        }
        for (id, variables) in messages {
            // Numbers reach the plural selectors; text reaches the rest.
            for sample in [
                FluentValue::from(1),
                FluentValue::from(5),
                FluentValue::from("x"),
            ] {
                let mut args = FluentArgs::new();
                for variable in variables {
                    args.set(variable.clone(), sample.clone());
                }
                let pattern = bundle.get_message(id).unwrap().value().unwrap();
                let mut errors = Vec::new();
                let text = bundle.format_pattern(pattern, Some(&args), &mut errors);
                assert!(errors.is_empty(), "{code}: {id}: {errors:?}");
                assert!(!text.trim().is_empty(), "{code}: {id} formats to nothing");
            }
        }
    }
}

/// A `t!` call in the source: where it is, the message, the variables given.
#[derive(Debug)]
struct Call {
    at: String,
    id: String,
    args: BTreeSet<String>,
}

fn workspace_sources() -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let mut stack = vec![crates];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy();
            if path.is_dir() {
                if name != "target" && !name.starts_with('.') {
                    stack.push(path);
                }
            } else if name.ends_with(".rs") && path.components().any(|c| c.as_os_str() == "src") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Every `t!(…)` in `text`, comment lines aside.
fn calls_in(path: &Path, text: &str) -> Vec<Call> {
    // Blank out line comments so documentation examples are not calls.
    let code: String = text
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("//") {
                ""
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = code.as_bytes();
    let mut calls = Vec::new();
    let mut from = 0;
    while let Some(offset) = code[from..].find("t!(") {
        let start = from + offset;
        from = start + 3;
        if start > 0 {
            let before = bytes[start - 1];
            if before.is_ascii_alphanumeric() || before == b'_' {
                continue;
            }
        }
        let line = code[..start].matches('\n').count() + 1;
        let at = format!("{}:{line}", path.display());
        let rest = code[start + 3..].trim_start();
        let Some(rest) = rest.strip_prefix('"') else {
            panic!("{at}: t! takes a literal identifier");
        };
        let close = rest.find('"').unwrap();
        let id = rest[..close].to_owned();
        let args = arguments(&rest[close + 1..]);
        calls.push(Call { at, id, args });
    }
    calls
}

/// The `name = value` pairs after the identifier, up to the closing paren.
fn arguments(rest: &str) -> BTreeSet<String> {
    let mut depth = 0usize;
    let mut segments = vec![String::new()];
    let mut chars = rest.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            segments.last_mut().unwrap().push(c);
            match c {
                '\\' => {
                    if let Some(escaped) = chars.next() {
                        segments.last_mut().unwrap().push(escaped);
                    }
                }
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                segments.last_mut().unwrap().push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                segments.last_mut().unwrap().push(c);
            }
            ')' | ']' | '}' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                segments.last_mut().unwrap().push(c);
            }
            ',' if depth == 0 => segments.push(String::new()),
            _ => segments.last_mut().unwrap().push(c),
        }
    }
    segments
        .iter()
        .filter_map(|segment| {
            let (name, value) = segment.split_once('=')?;
            let name = name.trim();
            let is_ident =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (is_ident && !value.starts_with('=')).then(|| name.to_owned())
        })
        .collect()
}

fn all_calls() -> Vec<Call> {
    workspace_sources()
        .iter()
        .flat_map(|path| calls_in(path, &std::fs::read_to_string(path).unwrap()))
        .collect()
}

#[test]
fn every_call_names_an_english_message_and_gives_its_variables() {
    let catalogs = catalogs();
    let mut problems = Vec::new();
    for call in all_calls() {
        for (code, messages) in &catalogs {
            let Some(variables) = messages.get(&call.id) else {
                if *code == "en" {
                    problems.push(format!("{}: no message {}", call.at, call.id));
                }
                continue;
            };
            let missing: Vec<&String> = variables.difference(&call.args).collect();
            if !missing.is_empty() {
                problems.push(format!(
                    "{}: {code} {} reads {missing:?}, which the call does not give",
                    call.at, call.id
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_english_message_is_used() {
    let used: BTreeSet<String> = all_calls().into_iter().map(|call| call.id).collect();
    let catalogs = catalogs();
    let unused: Vec<&String> = catalogs[0]
        .1
        .keys()
        .filter(|id| !used.contains(*id) && !INTERNAL.contains(&id.as_str()))
        .collect();
    assert!(unused.is_empty(), "unused messages: {unused:?}");
}

#[test]
fn the_scanner_reads_names_and_skips_comments() {
    let text = "// t!(\"doc-example\")\nlet a = t!(\"one\");\nlet b = tg_i18n::t!(\"two\", count = n.len(), name = f(a, b));\nformat!(\"x\");";
    let calls = calls_in(Path::new("x.rs"), text);
    let found: Vec<(&str, Vec<&str>)> = calls
        .iter()
        .map(|call| {
            (
                call.id.as_str(),
                call.args.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(found, [("one", vec![]), ("two", vec!["count", "name"])]);
}
