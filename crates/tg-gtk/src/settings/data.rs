//! Data and storage: cache, network use, auto-download, folders, stickers
//! and the default auto-delete timer. The language is its own category
//! (`language.rs`): it is this client's, not the account's.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use glib::clone;
use tg_core::account::{NetworkKind, AUTO_DELETE_OPTIONS};
use tg_i18n::t;

use super::dialogs;
use super::{
    action_row, button_row, category, on_open, options_with, read_back_failed, read_failed,
    set_choices, ChoiceRow, Ctx, DynamicRows, Generation, Serial, WeakCategory,
};
use crate::announcer::Class;

/// Everything a reload of this page draws into, held once by the page's
/// reload rather than cloned field by field into it on every visit. Handlers
/// on these widgets hold it weakly: it holds the widgets.
struct Page {
    ctx: Rc<Ctx>,
    category: WeakCategory,
    storage_row: adw::ActionRow,
    network_row: adw::ActionRow,
    auto_switches: Vec<AutoSwitch>,
    auto_delete: AutoDelete,
    folders_header: adw::ActionRow,
    folder_rows: DynamicRows,
    stickers_header: adw::ActionRow,
    sticker_rows: DynamicRows,
    reloads: Generation,
}

/// One network's auto-download switch.
struct AutoSwitch {
    network: NetworkKind,
    switch: adw::SwitchRow,
    /// Its writes and reads, in order: a quick on-off-on otherwise sent
    /// three writes that could land in any order, leaving the server, the
    /// record and the switch disagreeing.
    writes: Serial,
    /// Advanced by every flip, so a read queued before one does not redraw
    /// the switch over it.
    flips: Generation,
}

/// The default auto-delete timer's chooser and the values it offers now:
/// the usual four, plus whatever other value the server holds.
struct AutoDelete {
    row: ChoiceRow,
    combo: gtk::DropDown,
    options: RefCell<Vec<i64>>,
    /// Its writes and reads, in order, like an auto-download switch's.
    writes: Serial,
    /// Advanced by every choice, so a read sent before one — the page's own,
    /// or a failed write's recovery — does not redraw the chooser over it.
    choices: Generation,
}

/// Why a setting is read back into its control.
enum ReadFor {
    /// A visit's reload, stamped: once a newer reload has begun, this one's
    /// read is dropped before it goes out rather than sent a second time.
    Visit { page: Weak<Page>, stamp: u64 },
    /// A refused write's read-back. The control still shows what the server
    /// refused, so a read that fails too is said, not only written on the row.
    Recovery,
}

impl ReadFor {
    fn wanted(&self) -> bool {
        match self {
            ReadFor::Visit { page, stamp } => page
                .upgrade()
                .is_some_and(|page| page.reloads.is_current(*stamp)),
            ReadFor::Recovery => true,
        }
    }

    fn recovering(&self) -> bool {
        matches!(self, ReadFor::Recovery)
    }
}

/// The chooser's names for `options`, in order. The usual four's names are
/// looked up once for the whole list, not once per entry.
fn auto_delete_names(options: &[i64]) -> Vec<String> {
    let usual = tg_core::account::auto_delete_labels();
    options
        .iter()
        .map(|seconds| auto_delete_label(*seconds, &usual))
        .collect()
}

/// A timer as the chooser names it: one of the usual four by its own name
/// (`usual`, in [`AUTO_DELETE_OPTIONS`] order), any other the server holds as
/// exactly the length it is, in the largest unit that divides it — 90 days is
/// "90 days", not a rounded "12 weeks".
fn auto_delete_label(seconds: i64, usual: &[String; 4]) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    if let Some(index) = AUTO_DELETE_OPTIONS
        .iter()
        .position(|value| *value == seconds)
    {
        return usual[index].clone();
    }
    match seconds {
        s if s <= 0 => t!("common-off"),
        s if s % WEEK == 0 => t!("content-weeks", count = s / WEEK),
        s if s % DAY == 0 => t!("content-days", count = s / DAY),
        s if s % HOUR == 0 => t!("content-hours", count = s / HOUR),
        s if s % MINUTE == 0 => t!("content-minutes", count = s / MINUTE),
        s => t!("content-seconds", count = s),
    }
}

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

    // Read back after either: the figures are the rows' own words, and a
    // row still saying "1.5 GB" after "Cache cleared" is a row that lies.
    // Focus stays on the button, which the reload keeps.
    let category = row.downgrade();
    clear.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            super::run_and_reload(
                &ctx,
                &category,
                None,
                t!("settings-data-cache-cleared"),
                async move { ctx2.session.clear_cache().await },
            );
        }
    ));
    reset.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        category,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            super::run_and_reload(
                &ctx,
                &category,
                None,
                t!("settings-data-statistics-reset"),
                async move { ctx2.session.reset_network_statistics().await },
            );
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
        let auto = AutoSwitch {
            network,
            switch,
            writes: Serial::default(),
            flips: Generation::default(),
        };
        auto.switch.connect_active_notify(clone!(
            #[strong]
            ctx,
            #[strong(rename_to = writes)]
            auto.writes,
            #[strong(rename_to = flips)]
            auto.flips,
            move |switch| {
                if ctx.syncing.get() {
                    return;
                }
                flips.advance();
                let enabled = switch.is_active();
                let user_id = ctx.session.store.my_id();
                let ctx = Rc::clone(&ctx);
                let (switch, queue, flips) = (switch.downgrade(), writes.clone(), flips.clone());
                writes.push(async move {
                    let written = async {
                        let mut settings = ctx.session.auto_download_preset().await?;
                        settings.enabled = enabled;
                        ctx.session.set_auto_download(network, &settings).await
                    }
                    .await;
                    match written {
                        Ok(()) => {
                            ctx.prefs.record(|settings| {
                                settings.auto_download.set(user_id, network, enabled)
                            });
                            ctx.announcer
                                .announce(Class::Info, &t!("settings-data-auto-download-updated"));
                        }
                        Err(error) => {
                            tracing::warn!(%error, "auto-download write failed");
                            ctx.announcer.announce(
                                Class::Urgent,
                                &t!(
                                    "settings-data-auto-download-failed",
                                    error = error.to_string()
                                ),
                            );
                            // Back to what was last written and accepted —
                            // not to the opposite of this flip, which is a
                            // guess once several flips are queued — unless a
                            // newer flip is on its way to the server.
                            show_auto_download(
                                &ctx,
                                &queue,
                                &flips,
                                network,
                                switch,
                                ReadFor::Recovery,
                            );
                        }
                    }
                });
            }
        ));
        auto_switches.push(auto);
    }

    // -- Default auto-delete timer ----------------------------------------
    // Not answerable until the server's value is read: "Off" drawn over a
    // timer that is running would be written the first time it was touched.
    let delete_labels = auto_delete_names(&AUTO_DELETE_OPTIONS);
    let delete_labels: Vec<&str> = delete_labels.iter().map(String::as_str).collect();
    let (auto_delete_row, auto_delete_combo) = super::choice_row(
        &t!("settings-data-auto-delete"),
        &t!("settings-data-auto-delete-subtitle"),
        &delete_labels,
        0,
    );
    auto_delete_combo.set_sensitive(false);
    row.add_row(auto_delete_row.widget());

    // -- Folders -----------------------------------------------------------
    let (folders_header, new_folder) = button_row(
        &t!("settings-data-folders"),
        &t!("common-reading"),
        &t!("settings-data-new-folder"),
    );
    row.add_row(&folders_header);

    // -- Sticker sets ------------------------------------------------------
    let stickers_header = action_row(&t!("settings-data-sticker-sets"), &t!("common-reading"));
    row.add_row(&stickers_header);

    let page = Rc::new(Page {
        ctx: Rc::clone(ctx),
        category: row.downgrade(),
        storage_row,
        network_row,
        auto_switches,
        auto_delete: AutoDelete {
            row: auto_delete_row,
            combo: auto_delete_combo,
            options: RefCell::new(AUTO_DELETE_OPTIONS.to_vec()),
            writes: Serial::default(),
            choices: Generation::default(),
        },
        folders_header,
        folder_rows: DynamicRows::default(),
        stickers_header,
        sticker_rows: DynamicRows::default(),
        reloads: Generation::default(),
    });

    page.auto_delete.combo.connect_selected_notify({
        let page = Rc::downgrade(&page);
        move |combo| {
            let Some(page) = page.upgrade() else {
                return;
            };
            if page.ctx.syncing.get() {
                return;
            }
            let Some(seconds) = page
                .auto_delete
                .options
                .borrow()
                .get(combo.selected() as usize)
                .copied()
            else {
                return;
            };
            let at = page.auto_delete.choices.advance();
            let weak = Rc::downgrade(&page);
            let ctx = Rc::clone(&page.ctx);
            page.auto_delete.writes.push(async move {
                match ctx.session.set_default_auto_delete_time(seconds).await {
                    Ok(()) => ctx
                        .announcer
                        .announce(Class::Info, &t!("settings-data-auto-delete-updated")),
                    Err(error) => {
                        tracing::warn!(%error, "default auto-delete write failed");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("common-error-detail", error = error.to_string()),
                        );
                        // Back to the timer the server still holds — unless
                        // a newer choice is queued, whose own write decides.
                        if let Some(page) = weak.upgrade() {
                            read_auto_delete(&page, at, true).await;
                        }
                    }
                }
            });
        }
    });

    new_folder.connect_clicked({
        let page = Rc::downgrade(&page);
        move |_| {
            let Some(page) = page.upgrade() else {
                return;
            };
            let category = page.category.clone();
            dialogs::create_folder(&page.ctx, move || super::reload_category(&category))
        }
    });

    on_open(&row, move || reload(&page));
    row
}

/// Reads the page back from the server, section by section.
///
/// Each section is drawn whole straight after its own read, and only by the
/// newest reload: clearing a list before an `await` and filling it after let
/// two overlapping reloads — the page reopened, or read back after a delete —
/// both clear it and then both fill it.
fn reload(page: &Rc<Page>) {
    let stamp = page.reloads.advance();
    let weak = Rc::downgrade(page);
    for auto in &page.auto_switches {
        show_auto_download(
            &page.ctx,
            &auto.writes,
            &auto.flips,
            auto.network,
            auto.switch.downgrade(),
            ReadFor::Visit {
                page: weak.clone(),
                stamp,
            },
        );
    }
    let page = weak;
    glib::spawn_future_local(async move {
        let current = |page: &Weak<Page>| page.upgrade().filter(|p| p.reloads.is_current(stamp));

        let Some(ctx) = current(&page).map(|p| Rc::clone(&p.ctx)) else {
            return;
        };
        let storage = ctx.session.storage_statistics().await;
        let Some(p) = current(&page) else {
            return;
        };
        p.storage_row.set_subtitle(&match storage {
            Ok(stats) => storage_summary(stats.files_size, stats.file_count, stats.database_size),
            Err(error) => read_failed("storage statistics", &error),
        });

        let network = ctx.session.network_statistics().await;
        let Some(p) = current(&page) else {
            return;
        };
        p.network_row.set_subtitle(&match network {
            Ok(stats) => t!(
                "settings-data-network-summary",
                received = tg_summary::format_size(stats.received),
                sent = tg_summary::format_size(stats.sent)
            ),
            Err(error) => read_failed("network statistics", &error),
        });

        let Some(p) = current(&page) else {
            return;
        };
        show_auto_delete(
            &p,
            ReadFor::Visit {
                page: page.clone(),
                stamp,
            },
        );

        let folders = ctx.session.chat_folders().await;
        let Some(p) = current(&page) else {
            return;
        };
        draw_folders(&p, folders);

        let sets = ctx.session.installed_sticker_sets().await;
        let Some(p) = current(&page) else {
            return;
        };
        draw_sticker_sets(&p, sets);
    });
}

/// Draws one network's switch from what was last written and accepted, or
/// the medium preset until there is such a thing — queued behind the flips
/// already on their way, and dropped if another flip comes after it.
fn show_auto_download(
    ctx: &Rc<Ctx>,
    writes: &Serial,
    flips: &Generation,
    network: NetworkKind,
    switch: glib::WeakRef<adw::SwitchRow>,
    read: ReadFor,
) {
    let at = flips.current();
    let (ctx, flips) = (Rc::clone(ctx), flips.clone());
    writes.push(async move {
        if !read.wanted() {
            return;
        }
        let user_id = ctx.session.store.my_id();
        let written = ctx
            .prefs
            .read(|settings| settings.auto_download.get(user_id, network));
        let shown = match written {
            Some(written) => Ok(written),
            None => ctx
                .session
                .auto_download_preset()
                .await
                .map(|preset| preset.enabled),
        };
        let Some(switch) = switch.upgrade() else {
            return;
        };
        match shown {
            Ok(enabled) if flips.is_current(at) => {
                ctx.quietly(|| switch.set_active(enabled));
                // Also takes back the line a failed read left.
                switch.set_subtitle(&t!("settings-data-auto-download-subtitle"));
                switch.set_sensitive(true);
            }
            Ok(_) => {}
            // Neither known. Never answered, the switch stays insensitive
            // rather than guessed; answered before, it may no longer hold.
            // Either way the row says so — unless a newer flip is on its
            // way, whose own write decides.
            Err(error) => {
                let failed = read_failed("auto-download preset", &error);
                if flips.is_current(at) {
                    switch.set_subtitle(&failed);
                    if read.recovering() {
                        read_back_failed(&ctx, &error);
                    }
                }
            }
        }
    });
}

/// Queues a read of the default auto-delete timer behind the choices already
/// on their way, dropped if another choice comes after it.
fn show_auto_delete(page: &Rc<Page>, read: ReadFor) {
    let at = page.auto_delete.choices.current();
    let weak = Rc::downgrade(page);
    page.auto_delete.writes.push(async move {
        if !read.wanted() {
            return;
        }
        if let Some(page) = weak.upgrade() {
            read_auto_delete(&page, at, read.recovering()).await;
        }
    });
}

/// Reads the default auto-delete timer into its chooser, adding the value to
/// the list when it is not one of the usual four — unless a choice made since
/// stamp `at` has made the answer old. `recovering` is a refused choice's
/// read-back: the chooser still shows that choice.
async fn read_auto_delete(page: &Page, at: u64, recovering: bool) {
    let read = page.ctx.session.default_auto_delete_time().await;
    let auto_delete = &page.auto_delete;
    if !auto_delete.choices.is_current(at) {
        return;
    }
    match read {
        Ok(seconds) => {
            let options = options_with(&AUTO_DELETE_OPTIONS, seconds);
            let labels = auto_delete_names(&options);
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let selected = options.iter().position(|s| *s == seconds).unwrap_or(0) as u32;
            *auto_delete.options.borrow_mut() = options;
            set_choices(&page.ctx, &auto_delete.combo, &labels, selected);
            auto_delete
                .row
                .set_subtitle(&t!("settings-data-auto-delete-subtitle"));
            auto_delete.combo.set_sensitive(true);
        }
        // Never answered, the chooser stays insensitive and says why. Answered
        // before, the timer it shows may no longer be the server's — after a
        // refused choice it is certainly not — so the line says so too; the
        // chooser keeps its focus rather than turning insensitive under it.
        Err(error) => {
            auto_delete
                .row
                .set_subtitle(&read_failed("default auto-delete timer", &error));
            if recovering {
                read_back_failed(&page.ctx, &error);
            }
        }
    }
}

fn draw_folders(page: &Page, folders: tg_core::TdResult<Vec<tg_core::account::ChatFolder>>) {
    let Some(row) = page.category.upgrade() else {
        return;
    };
    page.folder_rows.clear(&row);
    let folders = match folders {
        Ok(folders) if folders.is_empty() => {
            page.folders_header
                .set_subtitle(&t!("settings-data-no-folders"));
            return;
        }
        Ok(folders) => folders,
        // Not "No folders": the list was never read.
        Err(error) => {
            page.folders_header
                .set_subtitle(&read_failed("chat folders", &error));
            return;
        }
    };
    page.folders_header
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
            #[strong(rename_to = ctx)]
            page.ctx,
            #[strong(rename_to = category)]
            page.category,
            #[weak(rename_to = folders_header)]
            page.folders_header,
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
                            async move { ctx2.session.delete_chat_folder(id).await },
                        );
                    }
                });
            }
        ));
        page.folder_rows.add(&row, &entry);
    }
}

fn draw_sticker_sets(page: &Page, sets: tg_core::TdResult<Vec<tg_core::account::StickerSet>>) {
    let Some(row) = page.category.upgrade() else {
        return;
    };
    page.sticker_rows.clear(&row);
    let sets = match sets {
        Ok(sets) if sets.is_empty() => {
            page.stickers_header
                .set_subtitle(&t!("settings-data-no-sticker-sets"));
            return;
        }
        Ok(sets) => sets,
        Err(error) => {
            page.stickers_header
                .set_subtitle(&read_failed("installed sticker sets", &error));
            return;
        }
    };
    page.stickers_header
        .set_subtitle(&t!("settings-data-sticker-set-count", count = sets.len()));
    for set in sets {
        let (entry, remove) = super::destructive_button_row(
            &set.title,
            &t!("settings-data-sticker-count", count = set.count),
            &t!("common-remove"),
        );
        let id = set.id;
        remove.connect_clicked(clone!(
            #[strong(rename_to = ctx)]
            page.ctx,
            #[strong(rename_to = category)]
            page.category,
            #[weak(rename_to = stickers_header)]
            page.stickers_header,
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
        page.sticker_rows.add(&row, &entry);
    }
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

    #[test]
    fn a_timer_set_elsewhere_is_named_for_what_it_is() {
        let usual = tg_core::account::auto_delete_labels();
        let label = |seconds| auto_delete_label(seconds, &usual);
        assert_eq!(label(0), "Off");
        assert_eq!(label(AUTO_DELETE_OPTIONS[1]), usual[1]);
        // Three months from another client is not "Off", nor a rounded
        // number of weeks.
        assert_eq!(label(7_776_000), "90 days");
        assert_eq!(label(2 * 604_800), "2 weeks");
        assert_eq!(label(3_600), "1 hour");
    }

    #[test]
    fn a_list_with_a_value_set_elsewhere_names_every_entry_in_order() {
        let options = options_with(&AUTO_DELETE_OPTIONS, 7_776_000);
        let usual = tg_core::account::auto_delete_labels();
        assert_eq!(
            auto_delete_names(&options),
            [
                usual[0].clone(),
                usual[1].clone(),
                usual[2].clone(),
                usual[3].clone(),
                "90 days".to_owned()
            ]
        );
    }
}
