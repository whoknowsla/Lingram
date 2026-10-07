//! Data and storage: cache, network use, auto-download, folders, stickers,
//! language and the default auto-delete timer.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::{Language, NetworkKind, AUTO_DELETE_OPTIONS};

use super::dialogs;
use super::{action_row, button_row, category, on_open, run, Ctx, DynamicRows};
use crate::announcer::Class;

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "Data and storage",
        "Cache, network use, auto-download, folders, stickers, language",
    )
    .with_icon(&["drive-harddisk-symbolic", "folder-symbolic"], 4);

    // -- Storage and network ----------------------------------------------
    let (storage_row, clear) = button_row("Storage used", "Reading…", "Clear cache");
    let (network_row, reset) = button_row("Network used", "Reading…", "Reset statistics");
    row.add_row(&storage_row);
    row.add_row(&network_row);

    clear.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Cache cleared", async move {
                ctx2.session.clear_cache().await
            });
        }
    ));
    reset.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Statistics reset", async move {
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
            .title(format!(
                "Auto-download on {}",
                network.label().to_lowercase()
            ))
            .subtitle("Download photos and small files without asking")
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
                                .announce(Class::Info, "Auto-download updated");
                        }
                        Err(error) => {
                            tracing::warn!(%error, "auto-download write failed");
                            // The switch goes back to what the server still
                            // holds rather than showing an answer it refused.
                            ctx2.quietly(|| switch.set_active(!enabled));
                            ctx2.announcer.announce(
                                Class::Urgent,
                                &format!("Auto-download was not changed: {error}"),
                            );
                        }
                    }
                });
            }
        ));
        auto_switches.push((network, switch));
    }

    // -- Default auto-delete timer ----------------------------------------
    let delete_labels: Vec<&str> = AUTO_DELETE_OPTIONS
        .iter()
        .map(|(label, _)| *label)
        .collect();
    let (auto_delete_row, auto_delete) = super::choice_row(
        "Delete new messages after",
        "Applies to chats you start from now on",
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
            let Some((_, seconds)) = AUTO_DELETE_OPTIONS.get(combo.selected() as usize).copied()
            else {
                return;
            };
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Auto-delete updated", async move {
                ctx2.session.set_default_auto_delete_time(seconds).await
            });
        }
    ));

    // -- Language ----------------------------------------------------------
    let (language_row, language) = super::choice_row(
        "Language",
        "Applies to what Telegram sends; this app's own wording is English",
        &[],
        0,
    );
    row.add_row(language_row.widget());
    let languages: Rc<std::cell::RefCell<Vec<Language>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));
    language.connect_selected_notify(clone!(
        #[strong]
        ctx,
        #[strong]
        languages,
        move |combo| {
            if ctx.syncing.get() {
                return;
            }
            let Some(chosen) = languages.borrow().get(combo.selected() as usize).cloned() else {
                return;
            };
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Language updated", async move {
                ctx2.session.set_language(&chosen.id).await
            });
        }
    ));

    // -- Folders -----------------------------------------------------------
    let (folders_header, new_folder) = button_row("Chat folders", "Reading…", "New folder…");
    row.add_row(&folders_header);
    let folder_rows = Rc::new(DynamicRows::default());

    // -- Sticker sets ------------------------------------------------------
    let stickers_header = action_row("Sticker sets", "Reading…");
    row.add_row(&stickers_header);
    let sticker_rows = Rc::new(DynamicRows::default());

    let reload = {
        let ctx = Rc::clone(ctx);
        let row = row.clone();
        let (storage_row, network_row) = (storage_row.clone(), network_row.clone());
        let auto_delete = auto_delete.clone();
        let language = language.clone();
        let languages = Rc::clone(&languages);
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
            let language = language.clone();
            let languages = Rc::clone(&languages);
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
                    storage_row.set_subtitle(&format!(
                        "{} in {} files, database {}",
                        tg_summary::format_size(stats.files_size),
                        stats.file_count,
                        tg_summary::format_size(stats.database_size)
                    ));
                }
                if let Ok(stats) = ctx.session.network_statistics().await {
                    network_row.set_subtitle(&format!(
                        "{} received, {} sent",
                        tg_summary::format_size(stats.received),
                        tg_summary::format_size(stats.sent)
                    ));
                }
                if let Ok(seconds) = ctx.session.default_auto_delete_time().await {
                    let index = AUTO_DELETE_OPTIONS
                        .iter()
                        .position(|(_, value)| *value == seconds)
                        .unwrap_or(0) as u32;
                    ctx.quietly(|| auto_delete.set_selected(index));
                }
                if let Ok(list) = ctx.session.languages().await {
                    let names: Vec<String> = list.iter().map(Language::describe).collect();
                    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                    let selected = list.iter().position(|l| l.is_installed).unwrap_or(0) as u32;
                    *languages.borrow_mut() = list;
                    ctx.quietly(|| super::set_choices(&language, &refs, selected));
                }

                folder_rows.clear(&row);
                match ctx.session.chat_folders().await {
                    Ok(folders) if !folders.is_empty() => {
                        folders_header.set_subtitle(&match folders.len() {
                            1 => "1 folder".to_owned(),
                            n => format!("{n} folders"),
                        });
                        for folder in folders {
                            let (entry, delete) =
                                super::destructive_button_row(&folder.title, "Folder", "Delete");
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
                                            &format!("Delete the folder “{title}”?"),
                                            "The chats in it are not deleted.",
                                            "Delete",
                                        )
                                        .await
                                        {
                                            let ctx2 = Rc::clone(&ctx);
                                            super::run_and_reload(
                                                &ctx,
                                                &category,
                                                Some(landing),
                                                "Folder deleted",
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
                    _ => folders_header.set_subtitle("No folders"),
                }

                sticker_rows.clear(&row);
                match ctx.session.installed_sticker_sets().await {
                    Ok(sets) if !sets.is_empty() => {
                        stickers_header.set_subtitle(&match sets.len() {
                            1 => "1 set installed".to_owned(),
                            n => format!("{n} sets installed"),
                        });
                        for set in sets {
                            let (entry, remove) = super::destructive_button_row(
                                &set.title,
                                &format!("{} stickers", set.count),
                                "Remove",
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
                                        "Sticker set removed",
                                        async move { ctx2.session.remove_sticker_set(id).await },
                                    );
                                }
                            ));
                            sticker_rows.add(&row, &entry);
                        }
                    }
                    _ => stickers_header.set_subtitle("No sticker sets installed"),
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
