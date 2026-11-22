//! The web window against the installed engine, a real HTTPS server and the
//! accessibility bus: what the pure decisions in `tg_core::web` cannot show.
//!
//! A Python HTTPS server on the loopback serves a checkout page with a field,
//! a button and a frame from another origin, a file, an attachment and an
//! untrusted address; its certificate is trusted for this one network
//! session only. Each step drives the page with script (never a key), waits
//! for what the window says or hands back, and records what it saw. The
//! accessibility tree is walked from a second process, as a screen reader
//! does, while this one answers it. Every observation is printed; the test
//! fails on the first wrong one only once all have run.
//!
//! Run deliberately, under a display and a private bus:
//!
//! ```sh
//! xvfb-run -a dbus-run-session -- \
//!     cargo test -p tg-gtk web_window::live_tests -- --ignored --nocapture
//! ```

use std::cell::RefCell;
use std::ffi::{c_char, c_void};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::gio;
use gtk::prelude::*;
use tg_core::web::WebPurpose;
use tg_i18n::t;

use super::{WebWindow, WebWindowConfig};
use crate::announcer::Announcer;

const SERVER: &str = r#"
import http.server, ssl, sys, threading
cert, key, log_path = sys.argv[1:4]
log = open(log_path, "a", buffering=1)

PAY = """<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Test shop</title></head><body><main>
<h1>Card details</h1>
<form onsubmit="return false">
<label for="card">Card number</label><input id="card" autocomplete="cc-number">
<button id="pay" type="button">Pay 5 USD</button>
</form>
<iframe id="ad" title="Advertisement" src="https://localhost:PORT/frame"></iframe>
</main><script>
window.addEventListener("message", function (event) {
  TelegramWebviewProxy.postEvent("lingram_frame_report", String(event.data));
});
var handler = window.webkit && window.webkit.messageHandlers
  && window.webkit.messageHandlers.lingram;
TelegramWebviewProxy.postEvent("lingram_page_report",
  JSON.stringify({ pageHandler: typeof handler }));
TelegramWebviewProxy.postEvent("payment_form_submit",
  JSON.stringify({ credentials: { token: "tok_live_test" }, title: "Visa ending in 4242" }));
</script></body></html>"""

FRAME = """<!doctype html><html><body><p>Advertisement</p><script>
var report = {};
report.ownProxy = typeof window.TelegramWebviewProxy;
var own = window.webkit && window.webkit.messageHandlers
  && window.webkit.messageHandlers.lingram;
report.ownHandler = typeof own;
try { report.topProxy = typeof window.top.TelegramWebviewProxy; }
catch (e) { report.topProxy = "blocked " + e.name; }
try {
  window.top.document.documentElement.setAttribute("data-lingram-bridge", "[]");
  report.topDocument = "written";
} catch (e) { report.topDocument = "blocked " + e.name; }
window.top.postMessage(JSON.stringify(report), "*");
setTimeout(function () { location.href = "tg://resolve?domain=lingram_frame_test"; }, 300);
</script></body></html>"""

MINIAPP = """<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Test app</title></head><body><h1>Test app</h1><script>
function act(tag) {
  TelegramWebviewProxy.postEvent("lingram_activation",
    JSON.stringify({ tag: tag, active: navigator.userActivation.isActive }));
  location.href = "tg://resolve?domain=" + tag;
}
window.Telegram = { WebView: { receiveEvent: function (name, data) {
  var hop = data && data.hop;
  if (hop === "sync" || hop === "sync_control") { act("hop_" + hop); }
  else if (hop === "timeout") { setTimeout(function () { act("hop_timeout"); }, 0); }
} } };
</script></body></html>"""

BLANK = """<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Links</title></head><body><p>Links</p><script>
setTimeout(function () {
  var a = document.createElement("a");
  a.href = "https://127.0.0.1:PORT/elsewhere?anchor";
  a.target = "_blank";
  document.body.appendChild(a);
  a.click();
  var f = document.createElement("form");
  f.action = "https://127.0.0.1:PORT/elsewhere";
  f.target = "_blank";
  f.method = "get";
  document.body.appendChild(f);
  f.submit();
}, 300);
</script></body></html>"""

DIALOGS = """<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Questions</title></head><body><p>Asks</p><script>
function say(name, value) {
  TelegramWebviewProxy.postEvent("lingram_dialog", JSON.stringify({ step: name, value: value }));
}
setTimeout(function () {
  alert("Card declined");
  say("alert", true);
  say("confirm", confirm("Try another card?"));
  alert("Third question");
  say("third", true);
}, 500);
</script></body></html>"""

class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 5
    def setup(self):
        super().setup()
        try:
            self.request.do_handshake()
        except Exception as error:
            log.write("handshake %r\n" % (error,))
            raise
    def log_message(self, *args):
        pass
    def reply(self, ctype, body, extra=()):
        data = body.encode() if isinstance(body, str) else body
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        for name, value in extra:
            self.send_header(name, value)
        self.end_headers()
        try:
            self.wfile.write(data)
            log.write("sent %s %d\n" % (self.path, len(data)))
        except Exception as error:
            log.write("cut %s %r\n" % (self.path, error))
    def do_GET(self):
        log.write("get %s %s\n" % (self.headers.get("Host"), self.path))
        port = str(self.server.server_address[1])
        if self.path in ("/pay", "/pay2"):
            self.reply("text/html; charset=utf-8", PAY.replace("PORT", port))
        elif self.path == "/frame":
            self.reply("text/html; charset=utf-8", FRAME)
        elif self.path == "/file":
            self.reply("application/octet-stream", b"x" * (4 * 1024 * 1024),
                       [("Content-Disposition", "attachment; filename=lingram-live-test.bin")])
        elif self.path == "/attachment":
            self.reply("text/html; charset=utf-8", "<p>attached</p>",
                       [("Content-Disposition", "attachment; filename=lingram-live-test.html")])
        elif self.path == "/binary":
            self.reply("application/x-lingram-test", b"y" * 1024)
        elif self.path == "/miniapp":
            self.reply("text/html; charset=utf-8", MINIAPP)
        elif self.path == "/blank":
            self.reply("text/html; charset=utf-8", BLANK.replace("PORT", port))
        elif self.path == "/dialogs":
            self.reply("text/html; charset=utf-8", DIALOGS)
        else:
            self.send_error(404)

def serve(host, port):
    server = http.server.ThreadingHTTPServer((host, port), Handler)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(cert, key)
    # The handshake runs in each request's thread: in `accept` one client
    # that never sends its hello would stop the whole server.
    server.socket = context.wrap_socket(
        server.socket, server_side=True, do_handshake_on_connect=False)
    return server

main = serve("127.0.0.1", 0)
port = main.server_address[1]
try:
    other = serve("127.0.0.2", port)
    threading.Thread(target=other.serve_forever, daemon=True).start()
except OSError as error:
    log.write("no second address %r\n" % (error,))
print(port, flush=True)
main.serve_forever()
"#;

/// Walks the accessibility tree of process `argv[1]`, as a screen reader
/// sees it, one `depth role|name|states` line per node.
const WALKER: &str = r#"
import sys, gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
pid = int(sys.argv[1])
lines = []
budget = [4000]
def walk(node, depth):
    if budget[0] <= 0 or depth > 80:
        return
    budget[0] -= 1
    try:
        role = node.get_role_name()
        name = (node.get_name() or "").replace("\n", " ")
        states = node.get_state_set()
        flags = "".join(flag for flag, state in (
            ("F", Atspi.StateType.FOCUSABLE), ("f", Atspi.StateType.FOCUSED),
            ("S", Atspi.StateType.SHOWING)) if states.contains(state))
    except Exception as error:
        lines.append("%d <error %s>" % (depth, error))
        return
    lines.append("%d %s|%s|%s" % (depth, role, name, flags))
    try:
        count = node.get_child_count()
    except Exception:
        count = 0
    for index in range(min(count, 300)):
        try:
            child = node.get_child_at_index(index)
        except Exception:
            continue
        if child is not None:
            walk(child, depth + 1)
desktop = Atspi.get_desktop(0)
for index in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(index)
    try:
        if app is None or app.get_process_id() != pid:
            continue
    except Exception:
        continue
    walk(app, 0)
print("\n".join(lines))
"#;

/// Presses, through its accessibility action as a screen reader's command
/// would, the first `argv[2]` named `argv[3]` in process `argv[1]`; prints
/// the names of every dialog's labels and buttons first.
const PRESSER: &str = r#"
import sys, gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
pid, role, name, scope = int(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
found = []
def walk(node, depth, in_dialog):
    if node is None or depth > 60:
        return
    try:
        node_role = node.get_role_name()
        node_name = node.get_name() or ""
    except Exception:
        return
    dialog = in_dialog or scope == "any" or node_role in ("dialog", "alert", "alert dialog")
    if scope == "dialog" and dialog and node_role in ("dialog", "alert", "alert dialog", "label", "button", "push button", "heading"):
        print("seen %s|%s" % (node_role, node_name))
    if dialog and node_role in (role, "push button" if role == "button" else role) and node_name == name:
        found.append(node)
    try:
        count = node.get_child_count()
    except Exception:
        count = 0
    for index in range(min(count, 300)):
        try:
            walk(node.get_child_at_index(index), depth + 1, dialog)
        except Exception:
            pass
desktop = Atspi.get_desktop(0)
for index in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(index)
    try:
        if app is not None and app.get_process_id() == pid:
            walk(app, 0, False)
    except Exception:
        pass
if found:
    action = found[0].get_action_iface()
    print("pressed %s" % (action.do_action(0) if action else "no action"))
else:
    print("not found")
"#;

/// Kills the server however the test ends.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[derive(Default)]
struct Seen {
    links: Vec<String>,
    bridge: Vec<String>,
}

struct Checks {
    failed: Vec<String>,
}

impl Checks {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        eprintln!("{} {name}: {detail}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.failed.push(name.to_owned());
        }
    }
}

/// Runs the main loop until `done` or `limit`; whether `done` became true.
fn pump_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let context = glib::MainContext::default();
    let end = Instant::now() + limit;
    loop {
        while context.iteration(false) {}
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn pump_for(time: Duration) {
    pump_until(time, || false);
}

/// Trusts the test certificate for `host` in the window's network session
/// alone.
fn trust(window: &WebWindow, certificate: &gio::TlsCertificate, host: &str) {
    let session = window
        .view()
        .object()
        .property::<glib::Object>("network-session");
    let host = std::ffi::CString::new(host).expect("host");
    // SAFETY: the C signature of
    // `webkit_network_session_allow_tls_certificate_for_host`; a live
    // session and certificate, and a NUL-terminated host, for the call.
    unsafe {
        let allow: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) =
            std::mem::transmute(crate::webkit::test_symbol(
                c"webkit_network_session_allow_tls_certificate_for_host",
            ));
        allow(
            session.as_ptr().cast(),
            certificate.as_ptr().cast(),
            host.as_ptr(),
        );
    }
}

fn make_certificate(dir: &Path) -> Option<gio::TlsCertificate> {
    let status = Command::new("openssl")
        .args([
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
        ])
        .args(["-subj", "/CN=127.0.0.1"])
        .args(["-addext", "subjectAltName=IP:127.0.0.1,DNS:localhost"])
        .arg("-keyout")
        .arg(dir.join("key.pem"))
        .arg("-out")
        .arg(dir.join("cert.pem"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }
    let pem = std::fs::read_to_string(dir.join("cert.pem")).ok()?;
    gio::TlsCertificate::from_pem(&pem).ok()
}

fn start_server(dir: &Path) -> Option<(Server, u16)> {
    let script = dir.join("server.py");
    std::fs::write(&script, SERVER).ok()?;
    let mut child = Command::new("python3")
        .arg("-I")
        .arg(&script)
        .arg(dir.join("cert.pem"))
        .arg(dir.join("key.pem"))
        .arg(dir.join("server.log"))
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let server = Server(child);
    let mut line = String::new();
    BufReader::new(stdout).read_line(&mut line).ok()?;
    let port = line.trim().parse().ok()?;
    Some((server, port))
}

/// The tree as the walker printed it, the main loop answering meanwhile.
fn accessibility_tree(dir: &Path) -> String {
    let script = dir.join("walker.py");
    let out = dir.join("tree.txt");
    std::fs::write(&script, WALKER).expect("walker script");
    let file = std::fs::File::create(&out).expect("tree file");
    let mut child = Command::new("python3")
        .arg("-I")
        .arg(&script)
        .arg(std::process::id().to_string())
        .stdout(file)
        .spawn()
        .expect("python3 runs");
    let finished = pump_until(Duration::from_secs(90), || {
        matches!(child.try_wait(), Ok(Some(_)))
    });
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
    }
    std::fs::read_to_string(&out).unwrap_or_default()
}

/// Presses `role` named `name` in a dialog through the accessibility bus,
/// the main loop answering meanwhile; what the presser printed.
fn press(dir: &Path, role: &str, name: &str, scope: &str) -> String {
    let script = dir.join("presser.py");
    let out = dir.join("pressed.txt");
    std::fs::write(&script, PRESSER).expect("presser script");
    let file = std::fs::File::create(&out).expect("presser output");
    let mut child = Command::new("python3")
        .arg("-I")
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(role)
        .arg(name)
        .arg(scope)
        .stdout(file)
        .spawn()
        .expect("python3 runs");
    let finished = pump_until(Duration::from_secs(60), || {
        matches!(child.try_wait(), Ok(Some(_)))
    });
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
    }
    std::fs::read_to_string(&out).unwrap_or_default()
}

fn status(window: &WebWindow) -> String {
    window.inner.status.label().to_string()
}

fn has_node(tree: &str, role: &str, name: &str) -> bool {
    tree.lines().any(|line| {
        line.split_once(' ')
            .map(|(_, rest)| rest.starts_with(&format!("{role}|{name}|")))
            .unwrap_or(false)
    })
}

#[test]
#[ignore = "requires WebKitGTK 6.0, a display, a session bus, Python 3 with AT-SPI and OpenSSL"]
fn a_checkout_page_runs_in_the_real_engine() {
    let failed = crate::process_globals::with_gtk(web_pages_in_the_real_engine);
    assert!(failed.is_empty(), "failed: {failed:?}");
}

/// Every step, on the GTK test thread; the names of the checks that failed.
fn web_pages_in_the_real_engine() -> Vec<String> {
    let dir = tg_core::private_files::Scratch::new("web-live");
    let certificate = make_certificate(&dir).expect("openssl makes a certificate");
    let (_server, port) = start_server(&dir).expect("the HTTPS server starts");
    let base = format!("https://127.0.0.1:{port}");
    let server_log = || std::fs::read_to_string(dir.join("server.log")).unwrap_or_default();
    let mut checks = Checks { failed: Vec::new() };

    let parent = gtk::Window::new();
    parent.present();
    let announcer = Announcer::new(&parent);
    let seen = Rc::new(RefCell::new(Seen::default()));
    let window = WebWindow::open(
        &parent,
        &announcer,
        WebWindowConfig {
            purpose: WebPurpose::PaymentForm,
            heading: "Payment".to_owned(),
            on_telegram_link: Rc::new({
                let seen = Rc::clone(&seen);
                move |link| seen.borrow_mut().links.push(link)
            }),
            on_bridge: Some(Rc::new({
                let seen = Rc::clone(&seen);
                move |raw| seen.borrow_mut().bridge.push(raw)
            })),
        },
    )
    .expect("the web window opens");
    trust(&window, &certificate, "127.0.0.1");
    trust(&window, &certificate, "localhost");

    // The page loads, and the window names its host.
    window.load_uri(&format!("{base}/pay"));
    let loaded = pump_until(Duration::from_secs(30), || {
        status(&window).contains("127.0.0.1")
    });
    checks.check(
        "the page loads and its host is said",
        loaded,
        format!("status {:?}", status(&window)),
    );
    let title = window.window().title().unwrap_or_default().to_string();
    checks.check(
        "the window's title names the host",
        title.contains("127.0.0.1"),
        format!("title {title:?}"),
    );

    // The bridge: what the top document posts arrives with its address,
    // and without the user's activation, since nothing was pressed.
    let submitted = pump_until(Duration::from_secs(10), || {
        seen.borrow().bridge.iter().any(|raw| {
            tg_core::web::parse_relay(raw).is_some_and(|relayed| {
                tg_core::web::payment_form_submit(&relayed.message).is_some()
            })
        })
    });
    let relayed = seen.borrow().bridge.iter().find_map(|raw| {
        tg_core::web::parse_relay(raw)
            .filter(|relayed| tg_core::web::payment_form_submit(&relayed.message).is_some())
    });
    checks.check(
        "the provider's card token arrives through the bridge",
        submitted,
        format!("{relayed:?}"),
    );
    if let Some(relayed) = &relayed {
        checks.check(
            "the message carries the document that sent it",
            relayed.document == format!("{base}/pay"),
            &relayed.document,
        );
        checks.check(
            "a message no one pressed for is not activated",
            relayed.user_activation == Some(false),
            format!("{:?}", relayed.user_activation),
        );
    }
    let report = |name: &str| -> Option<serde_json::Value> {
        seen.borrow().bridge.iter().find_map(|raw| {
            let envelope: serde_json::Value = serde_json::from_str(raw).ok()?;
            let message: serde_json::Value =
                serde_json::from_str(envelope.get(2)?.as_str()?).ok()?;
            (message.get(0)?.as_str()? == name)
                .then(|| serde_json::from_str(message.get(1)?.as_str()?).ok())
                .flatten()
        })
    };
    let page = report("lingram_page_report");
    checks.check(
        "the page's own world cannot reach the message handler",
        page.as_ref()
            .and_then(|page| page.get("pageHandler"))
            .and_then(|value| value.as_str())
            == Some("undefined"),
        format!("{page:?}"),
    );

    // The frame from another origin: no bridge of its own, no way into the
    // top document's.
    pump_until(Duration::from_secs(10), || {
        report("lingram_frame_report").is_some()
    });
    let frame = report("lingram_frame_report");
    let field = |name: &str| {
        frame
            .as_ref()
            .and_then(|frame| frame.get(name))
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_owned()
    };
    checks.check(
        "a frame has no bridge of its own",
        field("ownProxy") == "undefined" && field("ownHandler") == "undefined",
        format!("{frame:?}"),
    );
    checks.check(
        "a frame from another origin cannot reach the top document",
        field("topProxy").starts_with("blocked") && field("topDocument").starts_with("blocked"),
        format!(
            "proxy {:?}, document {:?}",
            field("topProxy"),
            field("topDocument")
        ),
    );

    // The frame then sends itself to a Telegram link, unasked.
    pump_for(Duration::from_secs(2));
    let frame_link = seen
        .borrow()
        .links
        .iter()
        .any(|link| link.contains("lingram_frame_test"));
    checks.check(
        "a frame going to a Telegram link by itself does not end the payment",
        !frame_link,
        format!("links {:?}", seen.borrow().links),
    );

    // The accessibility tree: the page's content is reachable, named.
    let tree = accessibility_tree(&dir);
    std::fs::write(dir.join("tree-kept.txt"), &tree).ok();
    eprintln!("accessibility tree: {} nodes", tree.lines().count());
    for (role, name) in [
        ("heading", "Card details"),
        ("entry", "Card number"),
        ("button", "Pay 5 USD"),
    ] {
        let alternative = match role {
            "button" => "push button",
            other => other,
        };
        let found = has_node(&tree, role, name) || has_node(&tree, alternative, name);
        checks.check(
            &format!("the page's {role} {name:?} is in the accessibility tree"),
            found,
            if found { "found" } else { "missing" },
        );
    }
    let web_document = tree.lines().any(|line| line.contains("document web|"));
    checks.check(
        "the page is a web document a screen reader can browse",
        web_document,
        if web_document { "found" } else { "missing" },
    );
    if !checks.failed.is_empty() || std::env::var_os("LINGRAM_WEB_LIVE_TREE").is_some() {
        eprintln!("--- tree ---\n{tree}\n--- end ---");
    }

    // A download link the page clicks for itself: cancelled, nothing kept.
    window.inner.status.set_label("");
    window.view().run_script(
        "var a = document.createElement('a'); a.href = '/file'; \
         a.download = 'lingram-live-test.bin'; document.body.appendChild(a); a.click();",
    );
    let refused = pump_until(Duration::from_secs(10), || {
        status(&window) == t!("web-download-refused")
    });
    let downloads = glib::user_special_dir(glib::UserDirectory::Downloads)
        .unwrap_or_else(|| glib::home_dir().join("Downloads"));
    let kept = downloads.join("lingram-live-test.bin").exists();
    checks.check(
        "a download link clicked in the page is cancelled and said",
        refused && !kept,
        format!("status {:?}, file kept {kept}", status(&window)),
    );

    // A navigation to a file the engine cannot show.
    window.inner.status.set_label("");
    window.load_uri(&format!("{base}/binary"));
    let refused = pump_until(Duration::from_secs(10), || {
        status(&window) == t!("web-download-refused")
    });
    checks.check(
        "a file the engine cannot show is refused and said",
        refused,
        format!("status {:?}", status(&window)),
    );

    // An attachment the engine could show.
    window.inner.status.set_label("");
    window.load_uri(&format!("{base}/attachment"));
    pump_for(Duration::from_secs(3));
    let kept = downloads.join("lingram-live-test.html").exists();
    checks.check(
        "an attachment is not saved",
        !kept,
        format!(
            "status {:?}, committed {:?}",
            status(&window),
            window.committed_uri()
        ),
    );

    // Plain HTTP is never loaded.
    window.inner.status.set_label("");
    window.load_uri(&format!("http://127.0.0.1:{port}/pay"));
    let address = format!("http://127.0.0.1:{port}/pay");
    let expected = t!("web-refused", address = address.as_str());
    let refused = pump_until(Duration::from_secs(5), || status(&window) == expected);
    checks.check(
        "plain HTTP is refused and said",
        refused,
        format!("status {:?}", status(&window)),
    );

    // A certificate this session does not trust.
    if !server_log().contains("no second address") {
        window.inner.status.set_label("");
        window.load_uri(&format!("https://127.0.0.2:{port}/pay"));
        let refused = pump_until(Duration::from_secs(10), || {
            status(&window) == t!("web-certificate-refused", host = "127.0.0.2")
        });
        checks.check(
            "an untrusted certificate is refused and said",
            refused,
            format!("status {:?}", status(&window)),
        );
    }

    // `window.open` without a click opens nothing, here or anywhere.
    window.load_uri(&format!("{base}/pay"));
    pump_until(Duration::from_secs(10), || {
        window.committed_uri() == format!("{base}/pay")
    });
    pump_for(Duration::from_secs(1));
    window
        .view()
        .run_script(&format!("window.open('{base}/pay2');"));
    pump_for(Duration::from_secs(3));
    checks.check(
        "a window the page opens unasked is not opened",
        window.committed_uri() == format!("{base}/pay") && !server_log().contains("/pay2"),
        format!("committed {:?}", window.committed_uri()),
    );

    // The top document going to a Telegram link by itself is the provider
    // being done.
    pump_for(Duration::from_secs(1));
    window
        .view()
        .run_script("location.href = 'tg://resolve?domain=lingram_top_test';");
    let handed = pump_until(Duration::from_secs(5), || {
        seen.borrow()
            .links
            .iter()
            .any(|link| link.contains("lingram_top_test"))
    });
    checks.check(
        "a Telegram link the top document goes to on a click is handed back",
        handed,
        format!("links {:?}", seen.borrow().links),
    );

    // Closing, as the window manager would.
    let closed = Rc::new(std::cell::Cell::new(false));
    window.connect_closed({
        let closed = Rc::clone(&closed);
        move || closed.set(true)
    });
    window.window().close();
    let gone = pump_until(Duration::from_secs(5), || closed.get());
    checks.check(
        "a close the window manager asks for closes it",
        gone,
        format!("closed {gone}"),
    );

    // A mini app's events: WebKit runs Lingram's own script as if the user
    // had just acted, and the page handling one must not inherit that.
    let seen = Rc::new(RefCell::new(Seen::default()));
    let app = WebWindow::open(
        &parent,
        &announcer,
        WebWindowConfig {
            purpose: WebPurpose::MiniApp,
            heading: "Mini app".to_owned(),
            on_telegram_link: Rc::new({
                let seen = Rc::clone(&seen);
                move |link| seen.borrow_mut().links.push(link)
            }),
            on_bridge: Some(Rc::new({
                let seen = Rc::clone(&seen);
                move |raw| seen.borrow_mut().bridge.push(raw)
            })),
        },
    )
    .expect("the mini app window opens");
    trust(&app, &certificate, "127.0.0.1");
    app.load_uri(&format!("{base}/miniapp"));
    pump_until(Duration::from_secs(15), || {
        app.committed_uri() == format!("{base}/miniapp") && status(&app).contains("loaded")
    });
    pump_for(Duration::from_secs(2));
    // What the page did for `tag`: whether its navigation was handed over,
    // and the activation the relay and the page saw, once it reported.
    let outcome = |tag: &str| {
        let handed = seen.borrow().links.iter().any(|link| link.contains(tag));
        let active = seen.borrow().bridge.iter().find_map(|raw| {
            let envelope: serde_json::Value = serde_json::from_str(raw).ok()?;
            let message: serde_json::Value =
                serde_json::from_str(envelope.get(2)?.as_str()?).ok()?;
            let data: serde_json::Value = serde_json::from_str(message.get(1)?.as_str()?).ok()?;
            (data.get("tag")?.as_str()? == tag)
                .then(|| (envelope.get(1).cloned(), data.get("active").cloned()))
        });
        (handed, active)
    };
    let inactive = Some((
        Some(serde_json::Value::Bool(false)),
        Some(serde_json::Value::Bool(false)),
    ));
    for hop in ["sync", "timeout"] {
        app.view()
            .run_bridge_script(&tg_core::web::receive_event_script(
                "viewport_changed",
                &serde_json::json!({ "hop": hop }),
            ));
        let tag = format!("hop_{hop}");
        pump_until(Duration::from_secs(5), || outcome(&tag).1.is_some());
        pump_for(Duration::from_millis(500));
        let (handed, active) = outcome(&tag);
        checks.check(
            &format!("an event handled {hop} gives the page no click"),
            !handed && active == inactive,
            format!("navigation handed over {handed}, activation (relay, page) {active:?}"),
        );
    }
    // The control: the same handler run straight from a script in the
    // page's world is taken for a click, so the checks above can fail.
    app.view().run_script(
        "window.Telegram.WebView.receiveEvent('viewport_changed', { hop: 'sync_control' });",
    );
    pump_until(Duration::from_secs(5), || {
        outcome("hop_sync_control").1.is_some()
    });
    pump_for(Duration::from_millis(500));
    let (handed, active) = outcome("hop_sync_control");
    checks.check(
        "control: a script in the page's world counts as a click",
        handed,
        format!("navigation handed over {handed}, activation (relay, page) {active:?}"),
    );

    // A `target=_blank` link or form the page uses by itself never reaches
    // the browser as a click. Measured here: the engine's popup blocking
    // reports none of them at all; one it did report would go to the
    // owner's rule (a mini app's: a click, one every two seconds) marked as
    // no click, never straight to the browser.
    let outside: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    app.set_open_outside(Some(Rc::new({
        let outside = Rc::clone(&outside);
        move |uri: String, gesture: bool| outside.borrow_mut().push((uri, gesture))
    })));
    app.load_uri(&format!("{base}/blank"));
    pump_until(Duration::from_secs(5), || outside.borrow().len() >= 2);
    pump_for(Duration::from_millis(500));
    let handed = outside.borrow().clone();
    eprintln!("new-window navigations handed to the owner: {handed:?}");
    checks.check(
        "a new-window link the page used by itself reaches the browser as no click",
        handed.iter().all(|(_, gesture)| !gesture),
        format!("{handed:?}"),
    );
    app.set_open_outside(None);

    // The page's own questions: asked as dialogs named by the host, and
    // from the second on with a way to stop them.
    let step = |name: &str| -> Option<serde_json::Value> {
        seen.borrow().bridge.iter().find_map(|raw| {
            let envelope: serde_json::Value = serde_json::from_str(raw).ok()?;
            let message: serde_json::Value =
                serde_json::from_str(envelope.get(2)?.as_str()?).ok()?;
            let data: serde_json::Value = serde_json::from_str(message.get(1)?.as_str()?).ok()?;
            (data.get("step")?.as_str()? == name).then(|| data.get("value").cloned())?
        })
    };
    app.load_uri(&format!("{base}/dialogs"));
    pump_for(Duration::from_secs(3));
    let first = press(&dir, "button", &t!("web-ok"), "dialog");
    let heading = t!("web-dialog-heading", host = "127.0.0.1");
    checks.check(
        "a page's alert is a dialog named by its host, with its message",
        first.contains(&heading)
            && first.contains("Card declined")
            && first.contains("pressed True"),
        first.replace('\n', " / "),
    );
    let answered = pump_until(Duration::from_secs(5), || step("alert").is_some());
    checks.check(
        "pressing OK answers the page",
        answered,
        format!("{:?}", step("alert")),
    );
    pump_for(Duration::from_secs(1));
    let second = press(&dir, "button", &t!("web-dialog-block"), "dialog");
    checks.check(
        "the page's second question offers to stop its questions",
        second.contains("Try another card?") && second.contains("pressed True"),
        second.replace('\n', " / "),
    );
    let stopped = pump_until(Duration::from_secs(5), || step("third").is_some());
    checks.check(
        "a stopped page's next question is dismissed unseen",
        stopped && step("confirm") == Some(serde_json::Value::Bool(false)),
        format!(
            "confirm {:?}, third {:?}, status {:?}",
            step("confirm"),
            step("third"),
            status(&app)
        ),
    );
    checks.check(
        "stopping the questions is said",
        status(&app) == t!("web-dialogs-blocked"),
        status(&app),
    );

    app.close();
    pump_for(Duration::from_secs(1));

    // An Instant View article: Lingram's own script-free HTML, read as a
    // document, its links followed the way a screen reader follows them.
    let seen = Rc::new(RefCell::new(Seen::default()));
    let plain = |text: &str| serde_json::json!({"@type": "richTextPlain", "text": text});
    let view = serde_json::json!({
        "@type": "webPageInstantView",
        "is_rtl": false,
        "blocks": [
            {"@type": "pageBlockTitle", "title": plain("Field notes")},
            {"@type": "pageBlockHeader", "header": plain("Part one")},
            {"@type": "pageBlockParagraph", "text": {"@type": "richTexts", "texts": [
                plain("Read "),
                {"@type": "richTextUrl", "text": plain("the channel"),
                 "url": "https://t.me/lingram_iv_test", "is_cached": false},
                plain("."),
            ]}},
            {"@type": "pageBlockList", "items": [
                {"@type": "pageBlockListItem", "label": "1.", "blocks": [
                    {"@type": "pageBlockParagraph", "text": plain("first")}],
                 "has_checkbox": false, "is_checked": false, "value": 1, "type": ""},
            ]},
        ],
    });
    let purpose = WebPurpose::InstantView;
    let article = tg_core::instant_view::render(
        &view,
        "example.com",
        purpose.content_security_policy().unwrap_or(""),
    );
    let reader = WebWindow::open(
        &parent,
        &announcer,
        WebWindowConfig {
            purpose,
            heading: article.title.clone(),
            on_telegram_link: Rc::new({
                let seen = Rc::clone(&seen);
                move |link| seen.borrow_mut().links.push(link)
            }),
            on_bridge: None,
        },
    )
    .expect("the article window opens");
    reader.load_html(&article.html, "about:blank");
    let loaded = pump_until(Duration::from_secs(15), || {
        status(&reader) == t!("web-loaded-article", title = "Field notes")
    });
    checks.check(
        "an article loads and is said by its title",
        loaded,
        format!("status {:?}", status(&reader)),
    );
    let tree = accessibility_tree(&dir);
    for (role, name) in [
        ("heading", "Field notes"),
        ("heading", "Part one"),
        ("link", "the channel"),
        ("list item", ""),
    ] {
        let found = if name.is_empty() {
            tree.lines().any(|line| line.contains(&format!(" {role}|")))
        } else {
            has_node(&tree, role, name)
        };
        checks.check(
            &format!("the article's {role} {name:?} is in the accessibility tree"),
            found,
            if found { "found" } else { "missing" },
        );
    }
    let pressed = press(&dir, "link", "the channel", "any");
    let followed = pump_until(Duration::from_secs(5), || {
        seen.borrow()
            .links
            .iter()
            .any(|link| link.contains("lingram_iv_test"))
    });
    checks.check(
        "a Telegram link pressed through the accessibility bus is handed to Lingram",
        followed,
        format!("{}, links {:?}", pressed.trim(), seen.borrow().links),
    );
    reader.close();
    pump_for(Duration::from_secs(1));

    eprintln!("server log:\n{}", server_log());
    checks.failed
}
