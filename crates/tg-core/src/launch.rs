//! What this client is willing to hand to the desktop, and what it asks
//! about first.
//!
//! Two surfaces, one rule: a file or a URI chosen by a stranger must not
//! reach `gio` unexamined. `gio::AppInfo::launch_default_for_uri` and
//! `gtk::UriLauncher` refuse nothing, executable types included, so no
//! platform guarantee stands behind them and the rule has to be enforced
//! here rather than inherited.
//!
//! It matters more than in a sighted client. Enter on a document downloads it
//! and launches the desktop's handler for whatever extension the sender
//! chose; the only feedback was a `Chatter`-class "Opened in your default
//! application", and `Chatter` is silent at the default verbosity tier. A
//! user who expected a document to be read to them had no signal at all that
//! something ran.

/// Why a file is not opened without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRisk {
    /// The desktop would run it: a script, a binary, an installer, or a
    /// `.desktop` entry — which is also the shape of the autostart attack a
    /// crafted file name aims at.
    Executable,
    /// The browser would open it with a `file://` origin, from which a page
    /// can read local files and reveal the reader's address.
    LocalWebPage,
}

/// Extensions the desktop executes, or hands to an interpreter that does.
///
/// Ported from tdesktop's `Data::IsExecutableName`
/// (`data/data_document_resolver.cpp`), which is the same decision on the
/// same platform. Its Linux list is extended with the interpreted-script and
/// Windows-executable extensions, because a `.py` runs here through its
/// shebang handler and a `.exe` runs through Wine where that is installed —
/// tdesktop only omits them because it applies a per-platform list.
const EXECUTABLE: &[&str] = &[
    "action",
    "apk",
    "app",
    "appimage",
    "awk",
    "bash",
    "bat",
    "bin",
    "cjs",
    "cmd",
    "com",
    "command",
    "cpl",
    "csh",
    "deb",
    "desktop",
    "elf",
    "exe",
    "fish",
    "flatpak",
    "flatpakref",
    "flatpakrepo",
    "hta",
    "jar",
    "jnlp",
    "js",
    "jse",
    "kdelnk",
    "ksh",
    "lnk",
    "mjs",
    "msc",
    "msi",
    "msp",
    "out",
    "pet",
    "php",
    "pif",
    "pkg",
    "pl",
    "ps1",
    "ps1xml",
    "psd1",
    "psm1",
    "pup",
    "py",
    "pyc",
    "pyo",
    "pyw",
    "pyz",
    "pyzw",
    "rb",
    "reg",
    "rpm",
    "run",
    "scf",
    "scpt",
    "scr",
    "sct",
    "sh",
    "shar",
    "slp",
    "snap",
    "tcl",
    "url",
    "vb",
    "vbe",
    "vbs",
    "workflow",
    "wsf",
    "wsh",
    "zsh",
];

/// Extensions a browser opens as a page from a local origin.
///
/// tdesktop keeps this as a separate list (`IsIpRevealingName`) and so does
/// this client: the risk is different and so is the sentence the user hears.
const LOCAL_WEB_PAGE: &[&str] = &[
    "htm",
    "html",
    "mht",
    "mhtml",
    "shtm",
    "shtml",
    "svg",
    "svgz",
    "webarchive",
    "xht",
    "xhtm",
    "xhtml",
    "xml",
    "xsl",
    "xslt",
];

/// Content types the desktop runs, or hands to something that does. Checked
/// with "is a", so a subtype (a Python 3 script, a PIE executable) is caught
/// through its parent.
const EXECUTABLE_TYPES: &[&str] = &[
    "application/x-executable",
    "application/x-sharedlib",
    "application/x-shellscript",
    "application/x-desktop",
    "application/x-ms-dos-executable",
    "application/x-msdownload",
    "application/x-msi",
    "application/x-ms-shortcut",
    "application/x-mswinurl",
    "application/x-java-archive",
    "application/x-java-jnlp-file",
    "application/vnd.android.package-archive",
    "application/vnd.debian.binary-package",
    "application/x-rpm",
    "application/vnd.appimage",
    "application/vnd.flatpak",
    "application/vnd.flatpak.ref",
    "application/vnd.flatpak.repo",
    "application/vnd.snap",
    "application/x-perl",
    "application/x-php",
    "application/x-ruby",
    "application/javascript",
    "text/javascript",
    "text/x-python",
    "text/x-python3",
    "application/x-python-bytecode",
];

/// Content types a browser opens as a page from a local origin.
const LOCAL_WEB_PAGE_TYPES: &[&str] = &[
    "text/html",
    "application/xhtml+xml",
    "application/xml",
    "text/xml",
    "image/svg+xml",
    // Not a subtype of the one above — shared-mime-info files it under
    // gzip — and the type `drawing.svg.gz` resolves to, a name whose own
    // extension says nothing.
    "image/svg+xml-compressed",
    "application/x-mimearchive",
    "multipart/related",
];

/// Whether opening this file should be confirmed first, judged by its name.
///
/// The name alone is not the whole answer: a name with no extension, or one
/// the desktop does not know, is typed by *sniffing the bytes*, and bytes
/// that look like HTML open in the browser. [`content_type_risk`] is the
/// other half, and the launcher asks both.
///
/// Trailing dots and spaces are dropped before the extension is read:
/// `update.desktop.` is still a desktop entry to everything that matters, and
/// a name ending in a dot must not slip past the list with an empty
/// extension. Control characters and the invisible formatting characters
/// spoken names are cleaned of ([`crate::text::sanitize_spoken`]) go too,
/// trailing or inside the extension: `update.desktop` followed by a
/// zero-width space or a bidi override is read to the user as
/// `update.desktop`, so that is the name judged. Letter case is folded in
/// full rather than in ASCII only.
pub fn file_risk(name: &str) -> Option<FileRisk> {
    let unseen = |c: char| c.is_control() || crate::text::is_invisible_formatting(c);
    let extension = name
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace() || unseen(c))
        .rsplit_once('.')
        .map(|(_, extension)| {
            let seen: String = extension.chars().filter(|c| !unseen(*c)).collect();
            seen.trim().to_lowercase()
        })?;
    if extension.is_empty() {
        return None;
    }
    if EXECUTABLE.contains(&extension.as_str()) {
        return Some(FileRisk::Executable);
    }
    if LOCAL_WEB_PAGE.contains(&extension.as_str()) {
        return Some(FileRisk::LocalWebPage);
    }
    None
}

/// Whether a file of the content type the desktop resolved should be
/// confirmed first. `is_a` answers "is the resolved type this one, or a
/// subtype of it" — `gio::content_type_is_a` in the launcher — so this stays
/// free of GIO and testable.
pub fn content_type_risk(is_a: impl Fn(&str) -> bool) -> Option<FileRisk> {
    if EXECUTABLE_TYPES.iter().any(|kind| is_a(kind)) {
        return Some(FileRisk::Executable);
    }
    if LOCAL_WEB_PAGE_TYPES.iter().any(|kind| is_a(kind)) {
        return Some(FileRisk::LocalWebPage);
    }
    None
}

/// What to do with a URI a message wants opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UriPolicy {
    /// Hand it to the desktop as it stands.
    Open(String),
    /// Ask first, naming the whole URI. The scheme is not one this client
    /// vouches for, and the label the user read may say nothing about it.
    Confirm(String),
}

/// Schemes this client hands over without asking.
///
/// Deliberately short. `http`/`https` are what a link in a message is for;
/// `mailto` and `tel` are what the e-mail and phone-number entities build
/// themselves, so they are this client's own strings rather than a sender's.
const ALLOWED_SCHEMES: &[&str] = &["http", "https", "mailto", "tel"];

/// Classifies a URI before it reaches `gtk::UriLauncher`.
///
/// The gap this closes is specific. TDLib validates `textEntityTypeTextUrl`
/// — `LinkManager::check_link` reaches `parse_url`, which rejects everything
/// but `http`/`https` and its own host-restricted `tg:`/`ton:` — but
/// `textEntityTypeUrl` carries only an offset and a length, and *the URL is
/// the message text*. Nothing re-checks its content on the server-supplied
/// path, so the safety of the link surface rested entirely on a Telegram
/// *server* behaviour this repository never asserts. TDLib's own detector
/// also accepts `ftp`, so a non-web URI reaching gvfs is reachable by design
/// rather than by exploit.
///
/// A bare host with no scheme is a shape TDLib's detector really does
/// produce (`example.com` with no `https://`), and it is read as `https`
/// rather than refused — every Telegram client treats it that way, and
/// leaving it schemeless would hand `gio` something it resolves as a path.
/// Only something shaped like a host is opened that way without a question,
/// though: no scheme also describes an empty string, a `//path`, and text
/// with a space or a line break inside it, which `str::trim` cannot remove.
/// Those still go out as `https` if the user agrees, but they are asked
/// about first, naming the whole address.
pub fn uri_policy(uri: &str) -> UriPolicy {
    let trimmed = uri.trim();
    match scheme_of(trimmed) {
        Some(scheme)
            if ALLOWED_SCHEMES
                .iter()
                .any(|allowed| scheme.eq_ignore_ascii_case(allowed)) =>
        {
            UriPolicy::Open(trimmed.to_owned())
        }
        Some(_) => UriPolicy::Confirm(trimmed.to_owned()),
        // No scheme at all: a bare host from TDLib's URL detector.
        None if starts_with_host(trimmed) => UriPolicy::Open(format!("https://{trimmed}")),
        None => UriPolicy::Confirm(format!("https://{trimmed}")),
    }
}

/// Whether `uri` is an `http` or `https` address — the only thing a payment
/// provider's terms or verification page may be. Those URLs come from the
/// bot's invoice and the provider's answer, and are opened at a moment the
/// user expects a browser; anything else is refused rather than asked about.
/// So is a web scheme with no host after its `//`, and an address with a
/// space or a control character inside it.
///
/// Returns the address as it was checked, surrounding whitespace removed, so
/// the caller launches exactly the string that passed rather than the one it
/// was handed.
pub fn web_url(uri: &str) -> Option<&str> {
    let trimmed = uri.trim();
    let scheme = scheme_of(trimmed)?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return None;
    }
    // `scheme_of` answers with the start of `trimmed`, up to its `:`.
    let rest = trimmed[scheme.len() + 1..].strip_prefix("//")?;
    starts_with_host(rest).then_some(trimmed)
}

/// Whether `text` — an address after its `scheme://`, or one written
/// without a scheme — begins with a host: something before the first `/`,
/// `\`, `?` or `#`, past any user information, that is more than a port.
/// Text with whitespace or a control character anywhere in it is no address
/// a browser takes as written, whatever it begins with.
fn starts_with_host(text: &str) -> bool {
    if text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let authority = text.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    !host.is_empty() && !host.starts_with(':')
}

/// The scheme of `uri` as it is written there — compare it ignoring ASCII
/// case — or `None` when it has none.
///
/// Parsed by hand rather than by string search, because the point is to
/// answer the same question `gio` will: RFC 3986 says a scheme is a letter
/// followed by letters, digits, `+`, `-` or `.`, terminated by `:`. A `:`
/// that appears after a `/`, `?` or `#` is inside a path or a query and is
/// not a scheme at all.
///
/// A host with a port and no scheme (`example.com:8080/x`, `localhost:3000`)
/// also fits that grammar, and TDLib's URL detector produces exactly that
/// shape. Read as a scheme it would be confirmed as something strange and
/// then handed to a handler for "example.com"; so a candidate that is a host
/// name (it has a dot, or is `localhost`) followed by a port is no scheme.
fn scheme_of(uri: &str) -> Option<&str> {
    let mut chars = uri.char_indices();
    let (_, first) = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (index, c) in chars {
        match c {
            ':' => {
                let candidate = &uri[..index];
                if is_host_with_port(candidate, &uri[index + 1..]) {
                    return None;
                }
                return Some(candidate);
            }
            c if c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.' => {}
            _ => return None,
        }
    }
    None
}

/// Whether `candidate:rest` is `host:port` rather than `scheme:…`: the
/// candidate looks like a host, and `rest` is digits up to the end or to a
/// path, query or fragment.
///
/// The grammar cannot tell the two apart — `com.vendor.app:1234` is a valid
/// reverse-DNS scheme and a valid host with a port, and `app` is a real
/// top-level domain — so no test of the labels would. The ambiguity is
/// settled in the safe direction: such a link opens as `https` in the
/// browser, where at worst it fails to load, and is never handed to
/// whatever application registered the scheme.
fn is_host_with_port(candidate: &str, rest: &str) -> bool {
    if !(candidate.contains('.') || candidate.eq_ignore_ascii_case("localhost")) {
        return false;
    }
    let port_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let port = &rest[..port_end];
    !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_payment_pages() {
        assert_eq!(
            web_url("https://pay.example/verify"),
            Some("https://pay.example/verify")
        );
        // What is launched is what was checked, not the padded original.
        assert_eq!(web_url(" HTTP://pay.example\n"), Some("HTTP://pay.example"));
        assert_eq!(web_url("file:///etc/passwd"), None);
        assert_eq!(web_url("smb://host/share"), None);
        assert_eq!(web_url("pay.example/verify"), None);
        assert_eq!(web_url("pay.example:8443/verify"), None);
    }

    /// A web scheme alone is not a web address: nothing after it, nothing
    /// but a port or user information, or a break inside that `trim` leaves.
    #[test]
    fn a_payment_page_needs_a_host_and_no_hidden_characters() {
        for uri in [
            "http://",
            "https://",
            "https:///path",
            "https:pay.example/verify",
            "https://:443/x",
            "https://user@/x",
            "https://pay.exa\nmple/verify",
            "https://pay.example/ver ify",
            "https://pay.example/\u{0}",
        ] {
            assert_eq!(web_url(uri), None, "{uri:?}");
        }
        assert_eq!(
            web_url("https://user@pay.example:8443/x"),
            Some("https://user@pay.example:8443/x")
        );
        assert_eq!(web_url("http://[::1]:8080/"), Some("http://[::1]:8080/"));
    }

    #[test]
    fn a_sniffed_page_or_script_is_confirmed_whatever_its_name() {
        // A name with no extension says nothing; the resolved type does.
        assert_eq!(file_risk("invoice"), None);
        assert_eq!(
            content_type_risk(|kind| kind == "text/html"),
            Some(FileRisk::LocalWebPage)
        );
        assert_eq!(
            content_type_risk(|kind| kind == "application/x-shellscript"),
            Some(FileRisk::Executable)
        );
        assert_eq!(content_type_risk(|kind| kind == "application/pdf"), None);
        assert_eq!(file_risk("page.xht"), Some(FileRisk::LocalWebPage));
        assert_eq!(file_risk("feed.xml"), Some(FileRisk::LocalWebPage));
        assert_eq!(file_risk("app.flatpakref"), Some(FileRisk::Executable));
    }

    #[test]
    fn ordinary_documents_open_without_a_question() {
        for name in ["report.pdf", "notes.txt", "photo.jpg", "archive.zip"] {
            assert_eq!(file_risk(name), None, "{name}");
        }
        // No extension at all is not a reason to ask: the desktop has
        // nothing to resolve a handler from either.
        assert_eq!(file_risk("README"), None);
        assert_eq!(file_risk("trailing."), None);
    }

    /// The attack the confirmation exists for: a file whose handler runs it.
    #[test]
    fn executables_and_scripts_are_confirmed() {
        for name in [
            "update.desktop",
            "invoice.jar",
            "notes.py",
            "setup.exe",
            "installer.msi",
            "start.sh",
            "tool.AppImage",
            "app.run",
            "script.PL",
        ] {
            assert_eq!(file_risk(name), Some(FileRisk::Executable), "{name}");
        }
    }

    #[test]
    fn local_pages_are_confirmed_for_their_own_reason() {
        for name in ["invoice.html", "page.htm", "drawing.svg"] {
            assert_eq!(file_risk(name), Some(FileRisk::LocalWebPage), "{name}");
        }
    }

    #[test]
    fn web_mail_and_phone_go_straight_to_the_desktop() {
        assert_eq!(
            uri_policy("https://example.com/a?b#c"),
            UriPolicy::Open("https://example.com/a?b#c".to_owned())
        );
        assert_eq!(
            uri_policy("HTTP://example.com"),
            UriPolicy::Open("HTTP://example.com".to_owned())
        );
        assert_eq!(
            uri_policy("mailto:a@b.co"),
            UriPolicy::Open("mailto:a@b.co".to_owned())
        );
        assert_eq!(
            uri_policy("tel:+15550100"),
            UriPolicy::Open("tel:+15550100".to_owned())
        );
    }

    /// `textEntityTypeUrl` is the message text itself and TDLib never
    /// re-checks it, so anything here is a scheme a sender picked.
    #[test]
    fn every_other_scheme_is_confirmed_first() {
        for uri in [
            "file:///etc/passwd",
            "smb://attacker.example/share",
            "nfs://attacker.example/export",
            "javascript:alert(1)",
            "ftp://files.example/x",
            "zoommtg://start",
            "data:text/html,<script>",
        ] {
            assert_eq!(uri_policy(uri), UriPolicy::Confirm(uri.to_owned()), "{uri}");
        }
    }

    #[test]
    fn a_bare_host_is_read_as_https() {
        assert_eq!(
            uri_policy("example.com/page"),
            UriPolicy::Open("https://example.com/page".to_owned())
        );
        // A colon inside a path is not a scheme.
        assert_eq!(
            uri_policy("example.com/a:b"),
            UriPolicy::Open("https://example.com/a:b".to_owned())
        );
        // Nor is a port after a host name.
        assert_eq!(
            uri_policy("example.com:8080/x"),
            UriPolicy::Open("https://example.com:8080/x".to_owned())
        );
        assert_eq!(
            uri_policy("localhost:8080"),
            UriPolicy::Open("https://localhost:8080".to_owned())
        );
        assert_eq!(
            uri_policy("example.com:8080?q=1"),
            UriPolicy::Open("https://example.com:8080?q=1".to_owned())
        );
        // A real scheme followed by digits stays a scheme.
        assert_eq!(
            uri_policy("tel:12345"),
            UriPolicy::Open("tel:12345".to_owned())
        );
        assert_eq!(
            uri_policy("ftp.example:21x"),
            UriPolicy::Confirm("ftp.example:21x".to_owned())
        );
    }

    /// No scheme is not proof of a host. What is not shaped like one is still
    /// sent as `https` — never schemeless, which `gio` reads as a path — but
    /// only once the user has heard the whole address and agreed.
    #[test]
    fn schemeless_text_that_is_no_host_is_asked_about() {
        for text in [
            "",
            "   ",
            "//evil.example/x",
            "\\\\evil.example/x",
            "ex ample.com/x",
            "example.com\n/x",
            "a\u{0}b.com",
            ":8080/x",
            "@/x",
        ] {
            assert_eq!(
                uri_policy(text),
                UriPolicy::Confirm(format!("https://{}", text.trim())),
                "{text:?}"
            );
        }
        assert_eq!(
            uri_policy("user@example.com/x"),
            UriPolicy::Open("https://user@example.com/x".to_owned())
        );
    }

    /// A reverse-DNS scheme followed by digits is indistinguishable from a
    /// host and a port, and is read as one: it opens in the browser, never
    /// in the application that registered the scheme.
    #[test]
    fn an_ambiguous_scheme_with_a_port_fails_toward_the_browser() {
        for uri in [
            "com.vendor.app:1234",
            "org.kde.foo:80/x",
            "Com.Vendor.App:1",
        ] {
            assert_eq!(
                uri_policy(uri),
                UriPolicy::Open(format!("https://{uri}")),
                "{uri}"
            );
        }
        assert_eq!(
            uri_policy("LOCALHOST:3000"),
            UriPolicy::Open("https://LOCALHOST:3000".to_owned())
        );
        // Not followed by a port, it is the scheme it says it is.
        assert_eq!(
            uri_policy("com.vendor.app:open?x=1"),
            UriPolicy::Confirm("com.vendor.app:open?x=1".to_owned())
        );
    }

    #[test]
    fn a_trailing_dot_or_space_does_not_hide_the_extension() {
        // Dots and spaces in any order: a space after the dot, too.
        for name in [
            "update.desktop.",
            "run.sh .",
            "setup.exe...",
            "page.html ",
            "run.sh. ",
            "setup.exe . .",
        ] {
            assert!(file_risk(name).is_some(), "{name}");
        }
        for name in [
            "x.bash", "x.fish", "x.mjs", "x.cjs", "x.pyz", "x.tcl", "x.awk", "x.psm1", "x.ps1xml",
            "x.pyo",
        ] {
            assert_eq!(file_risk(name), Some(FileRisk::Executable), "{name}");
        }
        assert_eq!(file_risk("x.shtm"), Some(FileRisk::LocalWebPage));
    }

    /// The reader hears a name with its invisible characters removed, so a
    /// zero-width space or a bidi override at the end must not carry the name
    /// past the list the extension they heard is on.
    #[test]
    fn invisible_characters_do_not_hide_the_extension() {
        for name in [
            "update.desktop\u{200b}",
            "run.sh\u{202e}",
            "run.s\u{200b}h",
            "setup.exe\u{feff}.",
            "setup.exe\u{0}",
            "tool.\u{2066}py\u{2069}",
        ] {
            assert_eq!(file_risk(name), Some(FileRisk::Executable), "{name:?}");
        }
        assert_eq!(file_risk("page.html\u{200d}"), Some(FileRisk::LocalWebPage));
        // Full case folding: the Kelvin sign lowercases to `k`.
        assert_eq!(file_risk("x.\u{212a}sh"), Some(FileRisk::Executable));
        assert_eq!(file_risk("notes.txt\u{200b}"), None);
    }

    /// Each half of the check covers the other's blind spot, so a type the
    /// desktop resolves from a name the list does not hold is listed.
    #[test]
    fn types_resolved_from_unlisted_names_are_still_caught() {
        assert_eq!(
            content_type_risk(|kind| kind == "image/svg+xml-compressed"),
            Some(FileRisk::LocalWebPage)
        );
        assert_eq!(
            content_type_risk(|kind| kind == "application/x-python-bytecode"),
            Some(FileRisk::Executable)
        );
    }

    #[test]
    fn scheme_parsing_follows_the_uri_grammar() {
        let open = |uri: &str| UriPolicy::Open(uri.to_owned());
        assert_eq!(uri_policy("https://x"), open("https://x"));
        assert_eq!(uri_policy("HTTPS://x"), open("HTTPS://x"));
        assert_eq!(
            uri_policy("view-source:https://x"),
            UriPolicy::Confirm("view-source:https://x".to_owned())
        );
        // No scheme: a scheme starts with a letter, and a colon after a
        // slash is inside a path. These are bare hosts.
        assert_eq!(uri_policy("1abc:x"), open("https://1abc:x"));
        assert_eq!(uri_policy("no-colon-here"), open("https://no-colon-here"));
        assert_eq!(uri_policy("path/to:file"), open("https://path/to:file"));
        assert_eq!(uri_policy(""), UriPolicy::Confirm("https://".to_owned()));
    }
}
