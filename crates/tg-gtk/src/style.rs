//! Lingram's look: the stylesheet, the palette that follows light, dark and
//! high contrast, and the few decorative widgets the stylesheet paints.
//!
//! Every widget made here is decoration. Avatars, icons and the sign-in mark
//! are built with the Presentation role, and are only ever placed inside
//! something that already carries the accessible name — a row whose name is
//! its narration, or a button whose name is set explicitly — so the tree a
//! screen reader walks is the same as before they existed. None of them can
//! take focus. A button that trades its words for an icon keeps its name, and
//! keeps its words when the icon theme lacks the icon.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use tg_i18n::t;

const STYLESHEET: &str = include_str!("style.css");

/// One CSS class per Telegram peer colour (`tg_core::appearance`).
pub const PEER_CLASSES: [&str; tg_core::appearance::PEER_COLORS] = [
    "peer-0", "peer-1", "peer-2", "peer-3", "peer-4", "peer-5", "peer-6",
];

pub fn peer_class(color: usize) -> &'static str {
    PEER_CLASSES[color % PEER_CLASSES.len()]
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Loads the stylesheet and keeps the palette in step with the desktop's
/// light/dark and contrast settings. Idempotent.
pub fn install() {
    if INSTALLED.with(Cell::get) {
        return;
    }
    // Marked installed only once there is a display to install on: a call
    // made before GTK opened one does nothing, and must not stop the next
    // call from doing the work.
    let Some(display) = gtk::gdk::Display::default() else {
        tracing::warn!("no display yet; the stylesheet is not installed");
        return;
    };
    INSTALLED.with(|installed| installed.set(true));
    // One step above the stylesheet, so the high-contrast rules in it win
    // over the stylesheet's dimming.
    let palette = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(
        &display,
        &palette,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    let base = gtk::CssProvider::new();
    base.load_from_string(STYLESHEET);
    gtk::style_context_add_provider_for_display(
        &display,
        &base,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let manager = adw::StyleManager::default();
    let reload = move |manager: &adw::StyleManager| {
        palette.load_from_string(&palette_css(manager.is_dark(), manager.is_high_contrast()));
    };
    reload(&manager);
    let reload = Rc::new(reload);
    manager.connect_dark_notify({
        let reload = Rc::clone(&reload);
        move |manager| reload(manager)
    });
    manager.connect_high_contrast_notify(move |manager| reload(manager));
}

/// The colours that differ between light and dark, plus the high-contrast
/// overrides. Everything else in the stylesheet derives from libadwaita's
/// own named colours and so follows the mode by itself.
fn palette_css(dark: bool, high_contrast: bool) -> String {
    let mut css = String::from(if dark { DARK } else { LIGHT });
    let names = if dark { DARK_NAMES } else { LIGHT_NAMES };
    for (index, color) in names.iter().enumerate() {
        css.push_str(&format!(
            "@define-color lg_peer_{index} {color};\n.sender.peer-{index} {{ color: @lg_peer_{index}; }}\n"
        ));
    }
    if high_contrast {
        css.push_str(HIGH_CONTRAST);
    }
    css
}

const LIGHT: &str = "
@define-color lg_hairline alpha(@window_fg_color, 0.10);
@define-color lg_wall_top mix(@window_bg_color, @accent_bg_color, 0.13);
@define-color lg_wall_bottom mix(@window_bg_color, @accent_bg_color, 0.05);
@define-color lg_bubble_in_bg @view_bg_color;
@define-color lg_bubble_in_fg @view_fg_color;
@define-color lg_bubble_out_bg mix(@view_bg_color, @accent_bg_color, 0.20);
@define-color lg_bubble_out_fg @view_fg_color;
@define-color lg_bubble_border transparent;
@define-color lg_bubble_shadow alpha(black, 0.12);
@define-color lg_card_glow alpha(black, 0.06);
@define-color lg_context_bg alpha(@accent_bg_color, 0.09);
@define-color lg_pill_bg alpha(@view_bg_color, 0.92);
@define-color lg_pill_fg @view_fg_color;
@define-color lg_field_border alpha(@window_fg_color, 0.18);
@define-color lg_tick_seen @accent_color;
@define-color lg_muted_badge mix(@view_bg_color, @view_fg_color, 0.70);
@define-color lg_reaction_badge #d8383e;
@define-color lg_reaction_fg white;
@define-color lg_online #22a85a;
@define-color lg_online_ring @window_bg_color;
";

const DARK: &str = "
@define-color lg_hairline alpha(@window_fg_color, 0.10);
@define-color lg_wall_top mix(@window_bg_color, @accent_bg_color, 0.14);
@define-color lg_wall_bottom @window_bg_color;
@define-color lg_bubble_in_bg mix(@view_bg_color, @view_fg_color, 0.11);
@define-color lg_bubble_in_fg @view_fg_color;
@define-color lg_bubble_out_bg mix(@view_bg_color, @accent_bg_color, 0.50);
@define-color lg_bubble_out_fg white;
@define-color lg_bubble_border transparent;
@define-color lg_bubble_shadow alpha(black, 0.30);
@define-color lg_card_glow alpha(black, 0.25);
@define-color lg_context_bg alpha(@accent_bg_color, 0.18);
@define-color lg_pill_bg alpha(mix(@view_bg_color, @view_fg_color, 0.14), 0.94);
@define-color lg_pill_fg @view_fg_color;
@define-color lg_field_border alpha(@window_fg_color, 0.20);
@define-color lg_tick_seen #9fd8ff;
@define-color lg_muted_badge mix(@view_bg_color, @view_fg_color, 0.55);
@define-color lg_reaction_badge #e1292f;
@define-color lg_reaction_fg white;
@define-color lg_online #3ccf7a;
@define-color lg_online_ring @window_bg_color;
";

/// Sender names on an incoming bubble, each at least 4.5:1 against it.
const LIGHT_NAMES: [&str; 7] = [
    "#cc4b45", "#b05e0e", "#8e57d9", "#2f8423", "#16798f", "#2a6fb8", "#c24786",
];
const DARK_NAMES: [&str; 7] = [
    "#ff8a80", "#ffb366", "#c9a7ff", "#7fd16b", "#5fd0e6", "#7cb8ff", "#ff8cc6",
];

/// High contrast: every surface gets a real edge, and nothing is dimmed.
///
/// The avatars keep Telegram's peer colours, so a person is the colour they
/// are on every other client; those gradients are light, and Telegram's white
/// initials on them fall well short of legible. High contrast trades the
/// match for black, which every gradient carries at 4.5:1 or better. The
/// settings tiles' white icons reach a graphic's 3:1 and no more, so they
/// turn black here too, which every tile carries at 4.5:1 or better.
const HIGH_CONTRAST: &str = "
@define-color lg_hairline alpha(@window_fg_color, 0.55);
@define-color lg_bubble_border alpha(@window_fg_color, 0.60);
@define-color lg_field_border alpha(@window_fg_color, 0.70);
@define-color lg_bubble_shadow transparent;
@define-color lg_card_glow transparent;
.chat-time, .chat-preview, .chat-state-icon, .chat-subtitle, .meta, .delivery,
.category-subtitle, .brand-subtitle, .content-icon { opacity: 1; }
.lg-avatar > avatar { color: black; }
.icon-tile { color: black; }
";

/// The first icon of `candidates` the current icon theme has.
pub fn icon_name(candidates: &[&'static str]) -> Option<&'static str> {
    let display = gtk::gdk::Display::default()?;
    let theme = gtk::IconTheme::for_display(&display);
    candidates.iter().copied().find(|name| theme.has_icon(name))
}

/// A decorative icon, or `None` when the theme has none of the candidates —
/// in which case the caller shows nothing, or words.
pub fn decorative_icon(candidates: &[&'static str], pixel_size: i32) -> Option<gtk::Image> {
    icon_name(candidates).map(|name| {
        gtk::Image::builder()
            .icon_name(name)
            .pixel_size(pixel_size)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build()
    })
}

/// A tooltip that is only paint.
///
/// `gtk_widget_set_tooltip_text` feeds the accessible description: on GTK
/// 4.22 the tooltip *becomes* the description of a widget that has none
/// (an explicit description still wins), so a tooltip there is extra speech
/// after the name. This one answers `query-tooltip` itself, so no accessible
/// property is touched on any GTK version, and it does not answer
/// keyboard-mode queries: a keyboard user hears the name already.
#[derive(Clone)]
pub struct Tooltip(Rc<RefCell<String>>);

impl Tooltip {
    pub fn attach(widget: &impl IsA<gtk::Widget>, text: &str) -> Tooltip {
        let shared = Rc::new(RefCell::new(text.to_owned()));
        widget.set_has_tooltip(true);
        widget.connect_query_tooltip({
            let shared = Rc::clone(&shared);
            move |_, _, _, keyboard, tooltip| {
                if keyboard {
                    return false;
                }
                tooltip.set_text(Some(&shared.borrow()));
                true
            }
        });
        Tooltip(shared)
    }

    pub fn set(&self, text: &str) {
        text.clone_into(&mut self.0.borrow_mut());
    }
}

/// Shows an icon on a button in place of its words, when the theme has one,
/// and says whether it did.
///
/// The button's accessible name must already be set as an explicit Label
/// property: the name GTK would otherwise compute from the child is gone
/// once the child is a picture. Without an icon the words stay, as a
/// decorative label, so the button never ends up blank.
pub fn set_button_icon(button: &gtk::Button, candidates: &[&'static str], words: &str) -> bool {
    match decorative_icon(candidates, 18) {
        Some(image) => {
            button.set_child(Some(&image));
            true
        }
        None => {
            button.set_child(Some(
                &gtk::Label::builder()
                    .label(words)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build(),
            ));
            false
        }
    }
}

/// [`set_button_icon`] plus a round shape and a paint-only tooltip with the
/// same words. Only a button that really shows the icon is made round: the
/// shape follows the child that was set, not a second look at the theme.
pub fn icon_button(button: &gtk::Button, candidates: &[&'static str], words: &str) -> Tooltip {
    if set_button_icon(button, candidates, words) {
        button.add_css_class("circular");
    }
    Tooltip::attach(button, words)
}

/// An avatar showing initials on the peer's Telegram colour.
pub fn avatar(text: &str, size: i32, color: usize) -> adw::Avatar {
    let avatar = adw::Avatar::builder()
        .text(text)
        .show_initials(true)
        .size(size)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .css_classes(["lg-avatar"])
        .build();
    avatar.add_css_class(peer_class(color));
    avatar
}

/// Points an existing avatar at another peer.
pub fn set_avatar(avatar: &adw::Avatar, text: &str, color: usize) {
    avatar.set_text(Some(text));
    avatar.set_show_initials(true);
    avatar.set_icon_name(None);
    avatar.remove_css_class("saved");
    for class in PEER_CLASSES {
        avatar.remove_css_class(class);
    }
    avatar.add_css_class(peer_class(color));
}

/// Saved Messages' avatar: a bookmark rather than the user's own initials.
///
/// Without either icon in the theme it shows the initials of "Saved
/// Messages" itself. Whatever text the avatar was built or last pointed with
/// — the user's own name, on the profile page — must not show through, so
/// the text is replaced on both paths: hidden behind the icon, a stale name
/// would still be the avatar's text, ready for anything that turned its
/// initials back on.
pub fn set_saved_avatar(avatar: &adw::Avatar) {
    for class in PEER_CLASSES {
        avatar.remove_css_class(class);
    }
    avatar.add_css_class("saved");
    avatar.set_text(Some(&t!("content-saved-messages")));
    match icon_name(&["user-bookmarks-symbolic", "starred-symbolic"]) {
        Some(icon) => {
            avatar.set_show_initials(false);
            avatar.set_icon_name(Some(icon));
        }
        None => {
            avatar.set_icon_name(None);
            avatar.set_show_initials(true);
        }
    }
}

/// A decorative label: shown, never spoken. The row or control around it
/// already says it.
pub fn visual_label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .css_classes(classes.iter().map(|c| c.to_string()).collect::<Vec<_>>())
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// A small coloured tile with a white symbolic icon, as a settings category
/// shows. `None` when the theme lacks the icon. The tile is the image itself
/// — GTK centres an icon in whatever size the stylesheet gives it — so it is
/// one Presentation leaf.
pub fn icon_tile(candidates: &[&'static str], color: usize) -> Option<gtk::Image> {
    let image = decorative_icon(candidates, 18)?;
    image.add_css_class("icon-tile");
    image.add_css_class(peer_class(color));
    image.set_valign(gtk::Align::Center);
    image.set_halign(gtk::Align::Center);
    Some(image)
}

/// Lingram's mark for the sign-in screen: a white speech bubble on a
/// blue-to-violet disc. Drawn rather than shipped, so there is no image file
/// to decode and nothing for a theme to lack.
pub fn brand_mark(size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    area.set_draw_func(|_, cr, width, height| {
        let s = f64::from(width.min(height));
        let ox = (f64::from(width) - s) / 2.0;
        let oy = (f64::from(height) - s) / 2.0;
        let x_at = |x: f64| ox + x * s;
        let at = |x: f64, y: f64| (x_at(x), oy + y * s);

        let gradient = gtk::cairo::LinearGradient::new(ox, oy, ox + s, oy + s);
        gradient.add_color_stop_rgb(0.0, 0.239, 0.616, 0.961);
        gradient.add_color_stop_rgb(1.0, 0.443, 0.380, 0.890);
        let (cx, cy) = at(0.5, 0.5);
        cr.arc(cx, cy, s / 2.0, 0.0, std::f64::consts::TAU);
        let _ = cr.set_source(&gradient);
        let _ = cr.fill();

        // The bubble: a rounded rectangle with a tail at the lower left.
        let (x0, y0) = at(0.22, 0.26);
        let (x1, y1) = at(0.78, 0.66);
        let r = 0.12 * s;
        cr.new_sub_path();
        cr.arc(x1 - r, y0 + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.arc(x1 - r, y1 - r, r, 0.0, std::f64::consts::FRAC_PI_2);
        // The tail leaves the bubble's bottom edge, dips to its point and
        // comes back up to the same edge.
        cr.line_to(x_at(0.44), y1);
        let (tx, ty) = at(0.27, 0.80);
        cr.line_to(tx, ty);
        cr.line_to(x_at(0.32), y1);
        cr.arc(
            x0 + r,
            y1 - r,
            r,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
        );
        cr.arc(
            x0 + r,
            y0 + r,
            r,
            std::f64::consts::PI,
            1.5 * std::f64::consts::PI,
        );
        cr.close_path();
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.fill();

        // Three dots, in the disc's colours.
        for (i, (red, green, blue)) in [
            (0.239, 0.616, 0.961),
            (0.341, 0.498, 0.925),
            (0.443, 0.380, 0.890),
        ]
        .into_iter()
        .enumerate()
        {
            let (dx, dy) = at(0.36 + 0.14 * i as f64, 0.46);
            cr.arc(dx, dy, 0.045 * s, 0.0, std::f64::consts::TAU);
            cr.set_source_rgb(red, green, blue);
            let _ = cr.fill();
        }
    });
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_peer_colour_has_a_class_and_both_name_colours() {
        assert_eq!(PEER_CLASSES.len(), tg_core::appearance::PEER_COLORS);
        assert_eq!(LIGHT_NAMES.len(), PEER_CLASSES.len());
        assert_eq!(DARK_NAMES.len(), PEER_CLASSES.len());
        assert_eq!(peer_class(9), "peer-2");
    }

    #[test]
    fn the_palette_defines_every_colour_the_stylesheet_uses() {
        for dark in [false, true] {
            for high_contrast in [false, true] {
                let palette = palette_css(dark, high_contrast);
                let mut rest = STYLESHEET;
                while let Some(start) = rest.find("@lg_") {
                    let name: String = rest[start + 1..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    assert!(
                        palette.contains(&format!("@define-color {name} ")),
                        "{name} undefined (dark {dark}, high contrast {high_contrast})"
                    );
                    rest = &rest[start + 1..];
                }
            }
        }
    }

    /// WCAG relative luminance of one sRGB channel in 0..=1.
    fn linear(c: f64) -> f64 {
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance_rgb([r, g, b]: [f64; 3]) -> f64 {
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    /// Only the `#rrggbb` form is read. Anything else — `#abc`, a stop with a
    /// position, `rgb()`, a named colour — is refused by name: read as hex
    /// regardless, `#abc` would become `#000abc` and pass or fail an
    /// assertion about a colour nobody wrote.
    fn luminance(hex: &str) -> f64 {
        let digits = hex
            .strip_prefix('#')
            .filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .unwrap_or_else(|| panic!("{hex:?} is not a #rrggbb colour"));
        let v = u32::from_str_radix(digits, 16).expect("six hex digits were checked");
        let channel = |shift: u32| f64::from((v >> shift) as u8) / 255.0;
        luminance_rgb([channel(16), channel(8), channel(0)])
    }

    /// The value a palette gives `name`, as written.
    fn defined<'a>(palette: &'a str, name: &str) -> &'a str {
        let key = format!("@define-color {name} ");
        let start = palette
            .find(&key)
            .unwrap_or_else(|| panic!("{name} is not defined"))
            + key.len();
        let end = start + palette[start..].find(';').expect("declaration end");
        palette[start..end].trim()
    }

    fn contrast(a: f64, b: f64) -> f64 {
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Sender names must stay legible on the bubble behind them. The
    /// incoming bubble is libadwaita's view colour in light mode (white)
    /// and roughly #333336 in dark mode.
    #[test]
    fn sender_name_colours_meet_text_contrast() {
        for name in LIGHT_NAMES {
            let ratio = contrast(luminance(name), luminance("#ffffff"));
            assert!(ratio >= 4.5, "{name} on white is {ratio:.2}");
        }
        for name in DARK_NAMES {
            let ratio = contrast(luminance(name), luminance("#333336"));
            assert!(ratio >= 4.5, "{name} on dark is {ratio:.2}");
        }
    }

    /// The muted unread badge is small bold text in the view colour on a mix
    /// of the view's colours, so the mix decides whether its count can be
    /// read. libadwaita's view foreground is translucent in light mode
    /// (`rgb(0 0 6 / 80%)`); the mix is taken premultiplied, the less
    /// favourable of the two ways GTK has computed it, and painted over the
    /// view background. Dark mode is #1e1e1e under white.
    #[test]
    fn the_muted_badge_count_meets_text_contrast() {
        fn factor(palette: &str) -> f64 {
            let start = palette
                .find("lg_muted_badge mix(@view_bg_color, @view_fg_color, ")
                .expect("muted badge colour")
                + "lg_muted_badge mix(@view_bg_color, @view_fg_color, ".len();
            let end = start + palette[start..].find(')').expect("closing parenthesis");
            palette[start..end].trim().parse().expect("mix factor")
        }
        // (background rgb, foreground rgb, foreground alpha)
        let modes = [
            (
                "light",
                LIGHT,
                [1.0, 1.0, 1.0],
                [0.0, 0.0, 6.0 / 255.0],
                0.8,
            ),
            ("dark", DARK, [30.0 / 255.0; 3], [1.0, 1.0, 1.0], 1.0),
        ];
        for (mode, palette, bg, fg, fg_alpha) in modes {
            let f = factor(palette);
            let alpha = (1.0 - f) + f * fg_alpha;
            let badge: [f64; 3] = std::array::from_fn(|i| {
                let premultiplied = (1.0 - f) * bg[i] + f * fg[i] * fg_alpha;
                premultiplied + (1.0 - alpha) * bg[i]
            });
            let ratio = contrast(luminance_rgb(badge), luminance_rgb(bg));
            assert!(ratio >= 4.5, "{mode} muted badge is {ratio:.2}:1");
        }
    }

    /// High contrast puts black initials on every avatar gradient, and black
    /// must then be legible on both ends of each one.
    #[test]
    fn high_contrast_avatar_initials_meet_text_contrast() {
        assert!(HIGH_CONTRAST.contains(".lg-avatar > avatar { color: black; }"));
        let mut checked = 0;
        for line in STYLESHEET
            .lines()
            .filter(|line| line.starts_with(".lg-avatar"))
        {
            let Some(start) = line.find("linear-gradient(") else {
                continue;
            };
            let stops = &line[start + "linear-gradient(".len()..];
            let stops = &stops[..stops.find(')').expect("gradient end")];
            for stop in stops.split(',').map(str::trim) {
                let ratio = contrast(luminance(stop), luminance("#000000"));
                assert!(ratio >= 4.5, "black on {stop} is {ratio:.2}:1");
                checked += 1;
            }
        }
        // Seven peer colours, two stops each; Saved Messages is on its own
        // lines and not counted here.
        assert_eq!(checked, 2 * PEER_CLASSES.len());
    }

    /// The reaction badge is small bold text on a red, so its glyph needs
    /// text contrast in both modes.
    #[test]
    fn the_reaction_badge_glyph_meets_text_contrast() {
        for (mode, palette) in [("light", LIGHT), ("dark", DARK)] {
            assert_eq!(defined(palette, "lg_reaction_fg"), "white", "{mode}");
            let badge = defined(palette, "lg_reaction_badge");
            let ratio = contrast(luminance(badge), luminance("#ffffff"));
            assert!(
                ratio >= 4.5,
                "{mode} reaction badge {badge} is {ratio:.2}:1"
            );
        }
    }

    /// A settings tile carries a white symbolic icon — a graphic, so 3:1 —
    /// and high contrast turns it black, which must then reach 4.5:1.
    #[test]
    fn settings_tile_icons_stay_visible_on_every_tile() {
        assert!(HIGH_CONTRAST.contains(".icon-tile { color: black; }"));
        let mut checked = 0;
        for line in STYLESHEET
            .lines()
            .filter(|line| line.starts_with(".icon-tile.peer-"))
        {
            let start =
                line.find("background-color:").expect("tile colour") + "background-color:".len();
            let end = start + line[start..].find(';').expect("declaration end");
            let tile = line[start..end].trim();
            let white = contrast(luminance(tile), luminance("#ffffff"));
            assert!(white >= 3.0, "white on {tile} is {white:.2}:1");
            let black = contrast(luminance(tile), luminance("#000000"));
            assert!(black >= 4.5, "black on {tile} is {black:.2}:1");
            checked += 1;
        }
        assert_eq!(checked, PEER_CLASSES.len());
    }
}
