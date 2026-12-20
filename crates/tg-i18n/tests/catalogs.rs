//! The catalogs checked against each other and against the code that reads
//! them.
//!
//! Fluent identifiers are strings, so the compiler cannot say that a message
//! exists, that a translation is complete, or that a caller passes the
//! variables a sentence needs. These tests do instead: every `t!("…")` in
//! the workspace is found, and checked against every language.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use fluent_syntax::ast;

/// Messages read by `tg-i18n` itself rather than through `t!`.
const INTERNAL: &[&str] = &["language-name", "number-decimal-separator"];

/// One language: message identifier → the variables it reads, including
/// those of the messages it refers to.
type Messages = BTreeMap<String, BTreeSet<String>>;

struct Parsed {
    variables: BTreeSet<String>,
    /// The variables whose value appears in the text: all of them but those
    /// read only to choose a variant (a plural selector).
    shown: BTreeSet<String>,
    references: BTreeSet<String>,
}

/// Every language's messages and the variables each reads, parsed once for
/// all the tests in this binary.
fn catalogs() -> &'static [(&'static str, Messages)] {
    static CATALOGS: LazyLock<Vec<(&'static str, Messages)>> = LazyLock::new(|| {
        tg_i18n::sources()
            .iter()
            .map(|(code, files)| (*code, messages(code, files, |parsed| &parsed.variables)))
            .collect()
    });
    &CATALOGS
}

/// Every language's messages and the variables whose value each shows.
fn shown_catalogs() -> &'static [(&'static str, Messages)] {
    static SHOWN: LazyLock<Vec<(&'static str, Messages)>> = LazyLock::new(|| {
        tg_i18n::sources()
            .iter()
            .map(|(code, files)| (*code, messages(code, files, |parsed| &parsed.shown)))
            .collect()
    });
    &SHOWN
}

/// A language's messages, each with the variables `which` picks from what
/// it and the messages it refers to read.
fn messages(
    code: &str,
    files: &[(&str, &str)],
    which: fn(&Parsed) -> &BTreeSet<String>,
) -> Messages {
    let mut parsed: BTreeMap<String, Parsed> = BTreeMap::new();
    for (name, source) in files {
        let resource = fluent_syntax::parser::parse(*source)
            .unwrap_or_else(|(_, errors)| panic!("{code}/{name} does not parse: {errors:?}"));
        for entry in resource.body {
            match entry {
                ast::Entry::Message(message) => {
                    let id = message.id.name.to_owned();
                    // `tg_i18n::message` formats a message's value and
                    // nothing else, so an attribute would never be shown,
                    // and nothing here would check the variables it reads.
                    assert!(
                        message.attributes.is_empty(),
                        "{code}/{name}: {id} has attributes, which Lingram never reads"
                    );
                    let mut found = Parsed {
                        variables: BTreeSet::new(),
                        shown: BTreeSet::new(),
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
                variables.extend(which(found).iter().cloned());
                stack.extend(found.references.iter().map(String::as_str));
            }
            (id.clone(), variables)
        })
        .collect()
}

fn walk_pattern(pattern: &ast::Pattern<&str>, found: &mut Parsed) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            walk_expression(expression, found, true);
        }
    }
}

/// `shown` is false inside a selector, whose value chooses a variant and is
/// not itself part of the text.
fn walk_expression(expression: &ast::Expression<&str>, found: &mut Parsed, shown: bool) {
    match expression {
        ast::Expression::Select { selector, variants } => {
            walk_inline(selector, found, false);
            for variant in variants {
                walk_pattern(&variant.value, found);
            }
        }
        ast::Expression::Inline(inline) => walk_inline(inline, found, shown),
    }
}

fn walk_inline(inline: &ast::InlineExpression<&str>, found: &mut Parsed, shown: bool) {
    match inline {
        ast::InlineExpression::VariableReference { id } => {
            found.variables.insert(id.name.to_owned());
            if shown {
                found.shown.insert(id.name.to_owned());
            }
        }
        ast::InlineExpression::MessageReference { id, .. } => {
            found.references.insert(id.name.to_owned());
        }
        ast::InlineExpression::FunctionReference { arguments, .. } => {
            walk_arguments(arguments, found, shown)
        }
        // A term's own variables are the named arguments it is given, which
        // Fluent only accepts as literals; but its positional arguments are
        // resolved against the caller's variables like a function's are.
        ast::InlineExpression::TermReference {
            arguments: Some(arguments),
            ..
        } => walk_arguments(arguments, found, shown),
        ast::InlineExpression::Placeable { expression } => {
            walk_expression(expression, found, shown)
        }
        ast::InlineExpression::TermReference {
            arguments: None, ..
        }
        | ast::InlineExpression::StringLiteral { .. }
        | ast::InlineExpression::NumberLiteral { .. } => {}
    }
}

fn walk_arguments(arguments: &ast::CallArguments<&str>, found: &mut Parsed, shown: bool) {
    for argument in &arguments.positional {
        walk_inline(argument, found, shown);
    }
    for named in &arguments.named {
        walk_inline(&named.value, found, shown);
    }
}

/// English, which every other language is checked against. `sources()`
/// lists it first; this says so rather than trusting it.
fn english<'a>(catalogs: &'a [(&'static str, Messages)]) -> &'a Messages {
    let Some((code, english)) = catalogs.first() else {
        panic!("there is no catalog at all; the first must be English");
    };
    assert_eq!(*code, "en", "the first catalog must be English");
    english
}

#[test]
fn every_language_translates_every_english_message() {
    let catalogs = catalogs();
    let english = english(catalogs);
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

/// A translation shows every value English shows. A Turkish message that
/// dropped `{ $error }` would hide the reason TDLib gave, and every other
/// test would pass: the call still hands the variable over. A variable
/// English reads only to choose a form (a plural selector) may go unread.
#[test]
fn every_translation_shows_what_english_shows() {
    let shown = shown_catalogs();
    let (code, english) = &shown[0];
    assert_eq!(*code, "en", "the first catalog must be English");
    for (code, read) in &catalogs()[1..] {
        let dropped: Vec<String> = english
            .iter()
            .flat_map(|(id, variables)| {
                let translated = read.get(id);
                variables
                    .iter()
                    .filter(move |variable| {
                        !translated.is_some_and(|read| read.contains(*variable))
                    })
                    .map(move |variable| format!("{id}: ${variable}"))
            })
            .collect();
        assert!(
            dropped.is_empty(),
            "{code} drops values English shows: {dropped:?}"
        );
    }
}

/// The check above, on a value against a selector: `$count` is shown once
/// it appears in a variant, and a selector alone shows nothing.
#[test]
fn a_selector_alone_shows_no_value() {
    let source = "\
shown = { $count ->
    [one] one file
   *[other] { NUMBER($count) } files
}
chosen = { $count ->
    [one] a file
   *[other] files
}
named = Saved to { $path }
";
    let messages = messages("test", &[("test.ftl", source)], |parsed| &parsed.shown);
    let shown = |id: &str| messages[id].iter().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(shown("shown"), ["count"]);
    assert!(shown("chosen").is_empty());
    assert_eq!(shown("named"), ["path"]);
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
            let value = bundle
                .get_message(id)
                .and_then(|message| message.value())
                .unwrap_or_else(|| panic!("{code}: the bundle has no value for {id}"));
            // The samples select only some variants: `[0]`, `[today]` and the
            // like would never be formatted. Each variant is formatted on its
            // own as well, so a mistake inside one cannot hide behind the
            // selector.
            let mut patterns = vec![value];
            collect_variants(value, &mut patterns);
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
                for pattern in &patterns {
                    let mut errors = Vec::new();
                    let text = bundle.format_pattern(pattern, Some(&args), &mut errors);
                    assert!(errors.is_empty(), "{code}: {id}: {errors:?}");
                    assert!(!text.trim().is_empty(), "{code}: {id} formats to nothing");
                }
            }
        }
    }
}

/// The value of every variant of every selector in `pattern`, those nested
/// inside other variants included.
fn collect_variants<'a>(
    pattern: &'a ast::Pattern<&'a str>,
    found: &mut Vec<&'a ast::Pattern<&'a str>>,
) {
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression } = element {
            collect_expression_variants(expression, found);
        }
    }
}

fn collect_expression_variants<'a>(
    expression: &'a ast::Expression<&'a str>,
    found: &mut Vec<&'a ast::Pattern<&'a str>>,
) {
    match expression {
        ast::Expression::Select { variants, .. } => {
            for variant in variants {
                found.push(&variant.value);
                collect_variants(&variant.value, found);
            }
        }
        ast::Expression::Inline(ast::InlineExpression::Placeable { expression }) => {
            collect_expression_variants(expression, found)
        }
        ast::Expression::Inline(_) => {}
    }
}

/// The en dash and the em dash. Speech-dispatcher, which Orca speaks
/// through, says both out loud by name ("em dash", Turkish "uzuntire") from
/// Orca's "most" punctuation level up, so a sentence that joins its parts
/// with one is read with a word in the middle. A comma or a full stop does
/// the same job and is said only at "all".
const SPOKEN_DASHES: [char; 2] = ['\u{2013}', '\u{2014}'];

/// The messages and terms in `source` with any of `chars` in their value or
/// an attribute: in the text itself, in a string literal (escaped or not),
/// and in every variant of every selector.
fn entries_containing(source: &str, chars: &[char]) -> Vec<String> {
    let resource = fluent_syntax::parser::parse(source)
        .unwrap_or_else(|(_, errors)| panic!("does not parse: {errors:?}"));
    let mut found = Vec::new();
    for entry in &resource.body {
        let (id, value, attributes) = match entry {
            ast::Entry::Message(message) => (
                message.id.name.to_owned(),
                message.value.as_ref(),
                &message.attributes,
            ),
            ast::Entry::Term(term) => (
                format!("-{}", term.id.name),
                Some(&term.value),
                &term.attributes,
            ),
            _ => continue,
        };
        let has = value.is_some_and(|value| pattern_contains(value, chars))
            || attributes
                .iter()
                .any(|attribute| pattern_contains(&attribute.value, chars));
        if has {
            found.push(id);
        }
    }
    found
}

fn pattern_contains(pattern: &ast::Pattern<&str>, chars: &[char]) -> bool {
    pattern.elements.iter().any(|element| match element {
        ast::PatternElement::TextElement { value } => value.contains(chars),
        ast::PatternElement::Placeable { expression } => expression_contains(expression, chars),
    })
}

fn expression_contains(expression: &ast::Expression<&str>, chars: &[char]) -> bool {
    match expression {
        ast::Expression::Select { selector, variants } => {
            inline_contains(selector, chars)
                || variants
                    .iter()
                    .any(|variant| pattern_contains(&variant.value, chars))
        }
        ast::Expression::Inline(inline) => inline_contains(inline, chars),
    }
}

fn inline_contains(inline: &ast::InlineExpression<&str>, chars: &[char]) -> bool {
    match inline {
        // `{ "—" }` is the same character as one typed in.
        ast::InlineExpression::StringLiteral { value } => {
            fluent_syntax::unicode::unescape_unicode_to_string(value).contains(chars)
        }
        ast::InlineExpression::FunctionReference { arguments, .. }
        | ast::InlineExpression::TermReference {
            arguments: Some(arguments),
            ..
        } => arguments
            .positional
            .iter()
            .chain(arguments.named.iter().map(|named| &named.value))
            .any(|argument| inline_contains(argument, chars)),
        ast::InlineExpression::Placeable { expression } => expression_contains(expression, chars),
        // A message or term referred to is checked as an entry of its own.
        ast::InlineExpression::MessageReference { .. }
        | ast::InlineExpression::TermReference {
            arguments: None, ..
        }
        | ast::InlineExpression::VariableReference { .. }
        | ast::InlineExpression::NumberLiteral { .. } => false,
    }
}

#[test]
fn no_message_joins_its_parts_with_a_dash_said_aloud() {
    let mut found = Vec::new();
    for (code, files) in tg_i18n::sources() {
        for (name, source) in *files {
            for id in entries_containing(source, &SPOKEN_DASHES) {
                found.push(format!("{code}/{name}: {id}"));
            }
        }
    }
    assert!(
        found.is_empty(),
        "an en or em dash is read out as a word at Orca's \"most\" punctuation \
         level; join with a comma or a full stop instead:\n{}",
        found.join("\n")
    );
}

/// The dash check looks wherever a dash could reach the screen reader, and
/// not in comments, which never do.
#[test]
fn the_dash_check_reads_every_part_of_a_message() {
    let source = r#"# A comment — never shown.
plain = Nothing to see, here. Really.
text = one — two
en = one – two
escaped = one { "—" } two
selector = { $count ->
    [one] one
   *[other] { $count } – many
}
attribute = Fine
    .label = Not — fine
nested = { NUMBER($count, style: "—") }
-term = A — term
uses-term = { -term }
"#;
    assert_eq!(
        entries_containing(source, &SPOKEN_DASHES),
        [
            "text",
            "en",
            "escaped",
            "selector",
            "attribute",
            "nested",
            "-term"
        ]
    );
}

/// A `t!` call in the source: where it is, the message, the variables given.
#[derive(Debug)]
struct Call {
    at: String,
    id: String,
    args: BTreeSet<String>,
}

/// Every `.rs` file in a `src` directory of a workspace crate: the code that
/// ships. Tests, benches and examples are left out, and so is this file.
fn workspace_sources() -> Vec<PathBuf> {
    sources_under(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."))
}

/// The `.rs` files below `crates` that lie in a `src` directory.
fn sources_under(crates: &Path) -> Vec<PathBuf> {
    let crates = crates.to_path_buf();
    let mut found = Vec::new();
    let mut stack = vec![crates.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy();
            // The entry's own type, not its target's: a link back up the
            // tree would otherwise be walked for ever.
            if entry.file_type().unwrap().is_dir() {
                if name != "target" && !name.starts_with('.') {
                    stack.push(path);
                }
                continue;
            }
            // Only the part of the path below `crates/` decides: a checkout
            // under `~/src/` would otherwise make every file a source file.
            let in_src = path
                .strip_prefix(&crates)
                .is_ok_and(|below| below.components().any(|c| c.as_os_str() == "src"));
            if name.ends_with(".rs") && in_src {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// `text` with every comment, and the inside of every string and character
/// literal, overwritten with spaces. Byte offsets and line breaks stay where
/// they were, so a position in the mask is the same position in `text`;
/// what is left is code, where a `t!(` really is a call.
fn mask(text: &str) -> Vec<u8> {
    let source = text.as_bytes();
    let mut out = source.to_vec();
    let blank = |out: &mut [u8], range: std::ops::Range<usize>| {
        for byte in &mut out[range] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut i = 0;
    while i < source.len() {
        let rest = &source[i..];
        if rest.starts_with(b"//") {
            let end = rest
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(source.len(), |n| i + n);
            blank(&mut out, i..end);
            i = end;
        } else if rest.starts_with(b"/*") {
            // Block comments nest in Rust.
            let mut depth = 0usize;
            let mut j = i;
            while j < source.len() {
                if source[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else if source[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i..j);
            i = j;
        } else if (i == 0 || !ident(source[i - 1]))
            && [b"r\"".as_slice(), b"r#", b"br\"", b"br#", b"cr\"", b"cr#"]
                .iter()
                .any(|opening| rest.starts_with(opening))
        {
            // A raw string (plain, byte or C): no escapes, closed by a quote
            // and as many hashes as opened it.
            let open = i + rest.iter().position(|&byte| byte == b'r').unwrap() + 1;
            let hashes = source[open..]
                .iter()
                .take_while(|&&byte| byte == b'#')
                .count();
            let quote = open + hashes;
            if source.get(quote) != Some(&b'"') {
                // `r#ident`, a raw identifier.
                i = quote;
                continue;
            }
            let mut closing = vec![b'"'];
            closing.extend(std::iter::repeat_n(b'#', hashes));
            let end = source[quote + 1..]
                .windows(closing.len())
                .position(|window| window == closing.as_slice())
                .map_or(source.len(), |n| quote + 1 + n);
            blank(&mut out, quote + 1..end);
            i = end + closing.len();
        } else if rest[0] == b'"' {
            // An ordinary or byte string: `b` is left as it is.
            let mut j = i + 1;
            while j < source.len() && source[j] != b'"' {
                // An escape covers the whole character after the backslash.
                // Rust escapes only ASCII ones, but a file that is not valid
                // Rust must not have a character cut in two by the mask.
                j += if source[j] == b'\\' {
                    1 + text[j + 1..].chars().next().map_or(0, char::len_utf8)
                } else {
                    1
                };
            }
            blank(&mut out, i + 1..j.min(source.len()));
            i = j + 1;
        } else if rest[0] == b'\'' {
            // A character literal, or a lifetime or label, which has no
            // closing quote: `'a'` and `'\n'` are characters, `'a` is not.
            let close = if rest.get(1) == Some(&b'\\') {
                // The escaped character itself may be a quote: `'\''`.
                rest.iter()
                    .skip(3)
                    .position(|&byte| byte == b'\'')
                    .map(|n| n + 3)
            } else {
                let width = text[i + 1..].chars().next().map_or(1, char::len_utf8);
                (rest.get(1 + width) == Some(&b'\'')).then_some(1 + width)
            };
            match close {
                Some(close) => {
                    blank(&mut out, i + 1..i + close);
                    i += close + 1;
                }
                None => i += 1,
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Every `t!(…)` in `text`: calls in code, never in comments, documentation
/// or strings.
fn calls_in(path: &Path, text: &str) -> Vec<Call> {
    let masked = mask(text);
    let code = String::from_utf8(masked)
        .unwrap_or_else(|error| panic!("{}: masking cut a character: {error}", path.display()));
    let bytes = code.as_bytes();
    let mut calls = Vec::new();
    let mut from = 0;
    // The line `counted` is on, counted once rather than from the top of the
    // file for every call.
    let mut line = 1;
    let mut counted = 0;
    while let Some(offset) = code[from..].find("t!(") {
        let start = from + offset;
        from = start + 3;
        if start > 0 {
            let before = bytes[start - 1];
            if before.is_ascii_alphanumeric() || before == b'_' {
                continue;
            }
        }
        line += code[counted..start].matches('\n').count();
        counted = start;
        let at = format!("{}:{line}", path.display());
        let after = start + 3;
        let open = after + (code[after..].len() - code[after..].trim_start().len());
        // `t!` takes `$id:literal`, so the identifier is a string, ordinary
        // or raw (`r"…"`, `r#"…"#`). Anything else cannot be read here, and
        // a call this test cannot read is a call it cannot check.
        let hashes = match bytes.get(open) {
            Some(b'"') => None,
            Some(b'r') => Some(bytes[open + 1..].iter().take_while(|&&b| b == b'#').count()),
            // A macro passing on its own `$id`: the calls to that macro
            // carry the literals.
            Some(b'$') => continue,
            _ => panic!("{at}: the identifier given to t! is not a string literal"),
        };
        let quote = hashes.map_or(open, |hashes| open + 1 + hashes);
        assert_eq!(
            bytes.get(quote),
            Some(&b'"'),
            "{at}: the identifier given to t! is not a string literal"
        );
        // A raw string closes with as many hashes as opened it.
        let closing = format!("\"{}", "#".repeat(hashes.unwrap_or(0)));
        // The mask keeps the quotes and blanks what is between them, so the
        // closing quote is found in the mask and the identifier read from
        // the original text.
        let close = quote
            + 1
            + code[quote + 1..]
                .find(&closing)
                .unwrap_or_else(|| panic!("{at}: the identifier's string never closes"));
        let id = text[quote + 1..close].to_owned();
        let args = arguments(&code[close + closing.len()..]);
        calls.push(Call { at, id, args });
    }
    calls
}

/// The `name = value` pairs after the identifier, up to the closing paren.
/// `rest` is masked: no bracket or comma inside a literal or comment is
/// left to miscount.
fn arguments(rest: &str) -> BTreeSet<String> {
    let mut depth = 0usize;
    let mut segments = vec![String::new()];
    for c in rest.chars() {
        match c {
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

/// Every `t!` call in the workspace's sources, scanned once for all the
/// tests in this binary.
fn all_calls() -> &'static [Call] {
    static CALLS: LazyLock<Vec<Call>> = LazyLock::new(|| {
        workspace_sources()
            .iter()
            .flat_map(|path| calls_in(path, &std::fs::read_to_string(path).unwrap()))
            .collect()
    });
    &CALLS
}

/// Each call as (message, variables, where), for comparing the scanner's
/// findings with what a test expects.
fn summary(calls: &[Call]) -> Vec<(&str, Vec<&str>, &str)> {
    calls
        .iter()
        .map(|call| {
            (
                call.id.as_str(),
                call.args.iter().map(String::as_str).collect(),
                call.at.as_str(),
            )
        })
        .collect()
}

#[test]
fn every_call_names_an_english_message_and_gives_its_variables() {
    let catalogs = catalogs();
    let mut problems = Vec::new();
    for call in all_calls() {
        for (code, messages) in catalogs {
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
    let used: BTreeSet<&str> = all_calls().iter().map(|call| call.id.as_str()).collect();
    let catalogs = catalogs();
    let unused: Vec<&String> = english(catalogs)
        .keys()
        .filter(|id| !used.contains(id.as_str()) && !INTERNAL.contains(&id.as_str()))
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

/// Where the checkout lives does not decide what is source: under a
/// directory called `src` a test file is still a test file. A link back up
/// the tree is not followed.
#[cfg(unix)]
#[test]
fn only_crate_sources_are_scanned_wherever_the_checkout_is() {
    // Unique to this run: two test runs at once (two checkouts' worth of
    // `cargo test`, or a coverage build beside an ordinary one) must not
    // build their trees in the same place. Removed again even when an
    // assertion fails.
    struct RemoveOnDrop(PathBuf);
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let scan = RemoveOnDrop(
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("scan-{}-{nanos}", std::process::id())),
    );
    let root = scan.0.join("src/checkout");
    let crates = root.join("crates");
    for dir in ["a/src/nested", "a/tests", "a/benches", "a/examples"] {
        std::fs::create_dir_all(crates.join(dir)).unwrap();
    }
    for file in [
        "a/src/lib.rs",
        "a/src/nested/mod.rs",
        "a/tests/t.rs",
        "a/benches/b.rs",
        "a/examples/e.rs",
        "a/build.rs",
    ] {
        std::fs::write(crates.join(file), "").unwrap();
    }
    std::os::unix::fs::symlink("..", crates.join("a/src/up")).unwrap();
    let found: Vec<PathBuf> = sources_under(&crates)
        .into_iter()
        .map(|path| path.strip_prefix(&crates).unwrap().to_path_buf())
        .collect();
    assert_eq!(
        found,
        [
            PathBuf::from("a/src/lib.rs"),
            PathBuf::from("a/src/nested/mod.rs")
        ]
    );
}

/// A `t!(` that is not code is not a call: one in a comment or a string
/// would hide an unused message, and one in a character literal or a
/// string argument would cut the argument list short.
#[test]
fn the_scanner_finds_calls_only_in_code() {
    let text = r####"let a = t!("one"); // t!("trailing-comment")
/* t!("block") /* nested t!("nested") */ still t!("comment") */
/** t!("block-doc") */
let s = "t!(\"in-a-string\")";
let r = r#"t!("in-a-raw-string")"#;
let b = br"t!("; let e = cr#"t!("in-a-c-string")"#;
let c = t!("two", sep = '"', open = '(', quote = '\'', next = 'ş');
let d = t!("three", text = "a \" ( b", count = n);
macro_rules! forward { ($id:literal) => { t!($id) }; }
fn f<'a>(x: &'a str) -> String { t!("four", name = x) }
"####;
    let calls = calls_in(Path::new("x.rs"), text);
    let found = summary(&calls);
    assert_eq!(
        found,
        [
            ("one", vec![], "x.rs:1"),
            ("two", vec!["next", "open", "quote", "sep"], "x.rs:7"),
            ("three", vec!["count", "text"], "x.rs:8"),
            ("four", vec!["name"], "x.rs:10"),
        ]
    );
}

/// `t!` takes any string literal, raw ones too; and a stray escape of a
/// character that is not ASCII, which no valid Rust has but a file under
/// `src` might, neither cuts the character in two nor hides the next call.
#[test]
fn the_scanner_reads_raw_identifiers_and_survives_odd_escapes() {
    let text = r####"let a = t!(r"raw", count = n);
let b = t!(r#"hashed"#);
let s = "\ş"; let c = t!("after", name = s);
"####;
    let calls = calls_in(Path::new("x.rs"), text);
    let found = summary(&calls);
    assert_eq!(
        found,
        [
            ("raw", vec!["count"], "x.rs:1"),
            ("hashed", vec![], "x.rs:2"),
            ("after", vec!["name"], "x.rs:3"),
        ]
    );
}
