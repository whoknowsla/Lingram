//! Asks the document portal where a file it handed Lingram really is, so
//! that the path read out is the user's, not the sandbox's
//! (`tg_core::document_portal`, invariant 185).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gtk::{gio, glib, prelude::*};

/// How long the portal may take before the announcement goes without it.
const ANSWER_TIMEOUT_MS: i32 = 5_000;

/// The path to read out for `path`: `path` itself when it is an ordinary
/// one, the host path the document portal reports when it lies in the
/// portal's mount, and `None` when the portal cannot say.
pub async fn spoken_path(path: &Path) -> Option<PathBuf> {
    let runtime_dir = glib::user_runtime_dir();
    let Some(document) = tg_core::document_portal::parse(path, Some(&runtime_dir)) else {
        return Some(path.to_owned());
    };
    let bus = match gio::bus_get_future(gio::BusType::Session).await {
        Ok(bus) => bus,
        Err(error) => {
            tracing::info!(%error, "no session bus to ask the document portal");
            return None;
        }
    };
    let answer = bus
        .call_future(
            Some("org.freedesktop.portal.Documents"),
            "/org/freedesktop/portal/documents",
            "org.freedesktop.portal.Documents",
            "GetHostPaths",
            Some(&(vec![document.id.as_str()],).to_variant()),
            Some(glib::VariantTy::new("(a{say})").expect("valid type string")),
            gio::DBusCallFlags::NONE,
            ANSWER_TIMEOUT_MS,
        )
        .await;
    let answer = match answer {
        Ok(answer) => answer,
        // GetHostPaths is in version 5 of the interface; an older portal
        // answers UnknownMethod, and then the folder goes unnamed.
        Err(error) => {
            tracing::info!(%error, "the document portal did not report a host path");
            return None;
        }
    };
    let (paths,) = answer.get::<(HashMap<String, Vec<u8>>,)>()?;
    tg_core::document_portal::host_path(&document, paths.get(&document.id)?)
}
