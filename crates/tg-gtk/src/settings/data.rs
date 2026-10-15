//! Data and storage: cache, network use, auto-download, folders, stickers
//! and the default auto-delete timer. The language is its own category
//! (`language.rs`): it is this client's, not the account's.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::{NetworkKind, AUTO_DELETE_OPTIONS};
use tg_i18n::t;

use super::dialogs;
use super::{action_row, button_row, category, on_open, run, Ctx, DynamicRows};
use crate::announcer::Class;

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "data-and-storage",
        &t!("settings-data-title"),
        &t!("settings-data-subtitle"),
    )
    .with_icon(&["drive-harddisk-symbolic", "folder-symbolic"], 4);

    // -- Storage and network ----------------------------------------------
    let (storage_row, clear) = button_row(
        &t!("settings-data-storage"),
        &t!("common-reading"),
        &t!("settings-data-clear-cache"),
    );
    let (network_row, reset) = button_row(
        &t!("settings-data-network"),
        &t!("common-reading"),
        &t!("settings-data-reset-statistics"),
    );
    row.add_row(&storage_row);
    row.add_row(&network_row);

    clear.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, t!("settings-data-cache-cleared"), async move {
                ctx2.session.clear_cache().await
            });
        }
    ));
    reset.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, t!("settings-data-statistics-reset"), async move {
                ctx2.session.reset_network_statistics().await
            });
        }
    ));

    // -- Auto-download -----------------------------------------------------
    // TDLib takes these but cannot give them back — it offers presets, not the
    // values in force — so each switch shows the answer this client last
    // wrote and the server accepted (`AppSettings::auto_download`), and the
    // medium preset only until there is one. Nothing is drawn as "on" before
    // either is known.
    let mut auto_switches = Vec::new();
    for network in NetworkKind::ALL {
        let switch = adw::SwitchRow::builder()
            .title(match network {
                NetworkKind::WiFi => t!("settings-data-auto-download-wifi"),
                NetworkKind::Mobile => t!("settings-data-auto-download-mobile"),
                NetworkKind::Other => t!("settings-data-auto-download-other"),
            })
            .subtitle(t!("settings-data-auto-download-subtitle"))
            .sensitive(false)
            .build();
        row.add_row(&switch);
        switch.connect_active_notify(clone!(
            #[strong]
            ctx,
            move |switch| {
                if ctx.syncing.get() {
                    return;
                }
                let enabled = switch.is_active();
                let user_id = ctx.session.store.my_id();
                let ctx2 = Rc::clone(&ctx);
                let switch = switch.clone();
                glib::spawn_future_local(async move {
                    let written = async {
                        let mut settings = ctx2.session.auto_download_preset().await?;
                        settings.enabled = enabled;
                        ctx2.session.set_auto_download(network, &settings).await
                    }
                    .await;
                    match written {
                        Ok(()) => {
                            ctx2.prefs.record(|settings| {
                                settings.auto_download.set(user_id, network, enabled)
                            });
                            ctx2.announcer
                                .announce(Class::Info, &t!("settings-data-auto-download-updated"));
                        }
                        Err(error) => {
                            tracing::warn!(%error, "auto-download write failed");
                            // The switch goes back to what the server still
                            // holds rather than showing an answer it refused.
                            ctx2.quietly(|| switch.set_active(!enabled));
                            ctx2.announcer.announce(
                                Class::Urgent,
                                &t!(
                                    "settings-data-auto-download-failed",
                                    error = error.to_string()
                                ),
                            );
                        }
                    }
                });
            }
        ));
        auto_switches.push((network, switch));
    }

    // -- Default auto-delete timer ----------------------------------------
    let delete_labels = tg_core::account::auto_delete_labels();
    let delete_labels: Vec<&str> = delete_labels.iter().map(String::as_str).collect();
    let (auto_delete_row, auto_delete) = super::choice_row(
        &t!("settings-data-auto-delete"),
        &t!("settings-data-auto-delete-subtitle"),
        &delete_labels,
        0,
    );
    row.add_row(auto_delete_row.widget());
    auto_delete.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(seconds) = AUTO_DELETE_OPTIONS.get(combo.selected() as usize).copied() else {
                return;
            };
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, t!("settings-data-auto-delete-updated"), async move {
                ctx2.session.set_default_auto_delete_time(seconds).await
            });
        }
    ));

    // -- Folders -----------------------------------------------------------
    let (folders_header, new_folder) = button_row(
        &t!("settings-data-folders"),
        &t!("common-reading"),
        &t!("settings-data-new-folder"),
    );
    row.add_row(&folders_header);
    let folder_rows = Rc::new(DynamicRows::default());

    // -- Sticker sets ------------------------------------------------------
    let stickers_header = action_row(&t!("settings-data-sticker-sets"), &t!("common-reading"));
    row.add_row(&stickers_header);
    let sticker_rows = Rc::new(DynamicRows::default());

    let reload = {
        let ctx = Rc::clone(ctx);
        let row = row.clone();
        let (storage_row, network_row) = (storage_row.clone(), network_row.clone());
        let auto_delete = auto_delete.clone();
        let folders_header = folders_header.clone();
        let folder_rows = Rc::clone(&folder_rows);
        let stickers_header = stickers_header.clone();
        let sticker_rows = Rc::clone(&sticker_rows);
        let auto_switches = auto_switches.clone();
        move || {
            let ctx = Rc::clone(&ctx);
            let row = row.clone();
            let (storage_row, network_row) = (storage_row.clone(), network_row.clone());
            let auto_delete = auto_delete.clone();
            let folders_header = folders_header.clone();
            let folder_rows = Rc::clone(&folder_rows);
            let stickers_header = stickers_header.clone();
            let sticker_rows = Rc::clone(&sticker_rows);
            let auto_switches = auto_switches.clone();
            glib::spawn_future_local(async move {
                let user_id = ctx.session.store.my_id();
                let written = ctx.prefs.get().auto_download;
                let preset = ctx.session.auto_download_preset().await.ok();
                for (network, switch) in &auto_switches {
                    let shown = written
                        .get(user_id, *network)
                        .or(preset.as_ref().map(|preset| preset.enabled));
                    // Neither known: left insensitive rather than guessed.
                    if let Some(enabled) = shown {
                        ctx.quietly(|| switch.set_active(enabled));
                        switch.set_sensitive(true);
                    }
                }

                if let Ok(stats) = ctx.session.storage_statistics().await {
                    storage_row.set_subtitle(&storage_summary(
                        stats.files_size,
                        stats.file_count,
                        stats.database_size,
                    ));
                }
                if let Ok(stats) = ctx.session.network_statistics().await {
                    network_row.set_subtitle(&t!(
                        "settings-data-network-summary",
                        received = tg_summary::format_size(stats.received),
                        sent = tg_summary::format_size(stats.sent)
                    ));
                }
                if let Ok(seconds) = ctx.session.default_auto_delete_time().await {
                    let index = AUTO_DELETE_OPTIONS
                        .iter()
                        .position(|value| *value == seconds)
                        .unwrap_or(0) as u32;
                    ctx.quietly(|| auto_delete.set_selected(index));
                }
                folder_rows.clear(&row);
                match ctx.session.chat_folders().await {
                    Ok(folders) if !folders.is_empty() => {
                        folders_header
                            .set_subtitle(&t!("settings-data-folder-count", count = folders.len()));
                        for folder in folders {
                            let (entry, delete) = super::destructive_button_row(
                                &folder.title,
                                &t!("settings-data-folder"),
                                &t!("common-delete"),
                            );
                            let id = folder.id;
                            let title = folder.title.clone();
                            delete.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong(rename_to = category)]
                                row,
                                #[strong]
                                folders_header,
                                move |_| {
                                    let ctx = Rc::clone(&ctx);
                                    let title = title.clone();
                                    let category = category.clone();
                                    let landing: gtk::Widget = folders_header.clone().upcast();
                                    glib::spawn_future_local(async move {
                                        if super::confirm(
                                            &ctx,
                                            &t!(
                                                "settings-data-delete-folder-heading",
                                                title = title.as_str()
                                            ),
                                            &t!("settings-data-delete-folder-body"),
                                            &t!("common-delete"),
                                        )
                                        .await
                                        {
                                            let ctx2 = Rc::clone(&ctx);
                                            super::run_and_reload(
                                                &ctx,
                                                &category,
                                                Some(landing),
                                                t!("settings-data-folder-deleted"),
                                                async move {
                                                    ctx2.session.delete_chat_folder(id).await
                                                },
                                            );
                                        }
                                    });
                                }
                            ));
                            folder_rows.add(&row, &entry);
                        }
                    }
                    _ => folders_header.set_subtitle(&t!("settings-data-no-folders")),
                }

                sticker_rows.clear(&row);
                match ctx.session.installed_sticker_sets().await {
                    Ok(sets) if !sets.is_empty() => {
                        stickers_header.set_subtitle(&t!(
                            "settings-data-sticker-set-count",
                            count = sets.len()
                        ));
                        for set in sets {
                            let (entry, remove) = super::destructive_button_row(
                                &set.title,
                                &t!("settings-data-sticker-count", count = set.count),
                                &t!("common-remove"),
                            );
                            let id = set.id;
                            remove.connect_clicked(clone!(
                                #[strong]
                                ctx,
                                #[strong(rename_to = category)]
                                row,
                                #[strong]
                                stickers_header,
                                move |_| {
                                    let ctx2 = Rc::clone(&ctx);
                                    super::run_and_reload(
                                        &ctx,
                                        &category,
                                        Some(stickers_header.clone().upcast()),
                                        t!("settings-data-sticker-set-removed"),
                                        async move { ctx2.session.remove_sticker_set(id).await },
                                    );
                                }
                            ));
                            sticker_rows.add(&row, &entry);
                        }
                    }
                    _ => stickers_header.set_subtitle(&t!("settings-data-no-sticker-sets")),
                }
            });
        }
    };

    new_folder.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong(rename_to = category)]
        row,
        move |_| {
            let category = category.clone();
            dialogs::create_folder(&ctx, move || super::reload_category(&category))
        }
    ));

    on_open(&row, reload);
    row
}

/// The storage row's line: the cached files, how many, and the database.
fn storage_summary(files_size: i64, file_count: i64, database_size: i64) -> String {
    t!(
        "settings-data-storage-summary",
        files_size = tg_summary::format_size(files_size),
        count = file_count,
        database_size = tg_summary::format_size(database_size)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_i18n::with_language;

    #[test]
    fn storage_summary_counts_files_in_both_languages() {
        assert_eq!(
            storage_summary(1_572_864, 12, 512),
            "1.5 MB in 12 files, database 512 bytes"
        );
        assert_eq!(
            storage_summary(1_572_864, 1, 512),
            "1.5 MB in 1 file, database 512 bytes"
        );
        with_language("tr", || {
            assert_eq!(
                storage_summary(1_572_864, 12, 512),
                "12 dosyada toplam 1,5 MB, veritabanı 512 bayt"
            );
            assert_eq!(t!("settings-data-sticker-count", count = 1), "1 çıkartma");
            assert_eq!(
                t!("settings-data-auto-download-wifi"),
                "Otomatik indirme: Wi-Fi"
            );
        });
    }
}
