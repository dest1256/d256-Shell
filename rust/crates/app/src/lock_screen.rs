//! The start screens (6(a)): create a master password (first run) and unlock the vault, with restoring from the backup; and
//! the "Master password" window that changes it. Texts and order follow ui/src/main.ts. Passwords live in `Zeroizing`
//! strings and are wiped when the job that needs them has started (the text boxes of egui keep no copy of their own).

use crate::data::{Data, Job};
use crate::modal::Pressed;
use crate::state::AppState;
use crate::widgets::{button_full, field, text};
use d256_core::auth::{MasterError, StartState, check_new_master};
use d256_core::vault::VaultError;
use d256_core::{APP_NAME, i18n};
use d256_theme::{icons, sizes};
use egui::{Color32, CornerRadius, Frame, Margin, Rect, Stroke, Ui, pos2, vec2};
use std::time::Instant;
use zeroize::Zeroizing;

/// State of the start screen.
#[derive(Default)]
pub struct LockScreen {
    first: Zeroizing<String>,
    second: Zeroizing<String>,
    error: String,
    /// Offer "Restore from the backup".
    restore: bool,
    focus: bool,
    /// Height of the card in the last frame.
    card_h: f32,
}

/// Window "Master password" (change it).
pub struct ChangeMaster {
    old: Zeroizing<String>,
    new: Zeroizing<String>,
    again: Zeroizing<String>,
    error: String,
    focus: bool,
}

impl Default for ChangeMaster {
    fn default() -> Self {
        Self {
            old: Zeroizing::default(),
            new: Zeroizing::default(),
            again: Zeroizing::default(),
            error: String::new(),
            focus: true,
        }
    }
}

/// The message of a vault error in the interface language.
pub fn vault_error_text(e: &VaultError) -> String {
    i18n::tm(&e.to_string())
}

impl LockScreen {
    /// A fresh screen (after a lock the fields are empty again).
    pub fn new() -> Self {
        Self {
            focus: true,
            card_h: 420.0,
            ..Self::default()
        }
    }

    /// Draw the screen; `data` decides what it is (create or unlock) and receives the entered password.
    pub fn show(&mut self, ui: &mut Ui, st: &mut AppState, data: &mut Data, now: Instant) {
        if let Some((job, res)) = data.poll(now) {
            match res {
                Ok(()) => {
                    self.first.zeroize_now();
                    self.second.zeroize_now();
                    self.error.clear();
                    if job == Job::Restore {
                        st.toast = Some((i18n::t("The vault was restored from the backup.").into_owned(), now));
                    }
                    return;
                }
                Err(e) => {
                    self.error = vault_error_text(&e);
                    // like the old screen: a damaged or lost file with a backup next to it -> offer the backup
                    let backup = matches!(data.start_state(), StartState::Locked { backup_exists: true });
                    self.restore = backup && matches!(e, VaultError::Corrupt(_) | VaultError::Missing { .. });
                }
            }
        }
        let t = st.tokens;
        let state = data.start_state();
        let busy = data.busy().is_some();
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        let full = ui.max_rect();
        glow(ui, full, &t);
        let card_w = 400.0_f32.min(full.width() - 32.0);
        let create = state == StartState::NoVault;
        // the card is centred by its own height, measured in the previous frame
        let top = full.top() + ((full.height() - self.card_h) / 2.0).max(8.0);
        let area = Rect::from_min_size(
            pos2(full.center().x - card_w / 2.0, top),
            vec2(card_w, full.bottom() - top),
        );
        let used = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                Frame::NONE
                    .fill(t.chrome)
                    .stroke(Stroke::new(1.0, t.line))
                    .corner_radius(CornerRadius::same(sizes::R_M as u8))
                    .inner_margin(Margin::same(28))
                    .shadow(egui::Shadow {
                        offset: [0, 16],
                        blur: 40,
                        spread: 0,
                        color: Color32::from_black_alpha(58),
                    })
                    .show(ui, |ui| {
                        ui.set_width(card_w - 56.0 - 2.0);
                        ui.spacing_mut().item_spacing.y = 12.0;
                        self.card(ui, st, data, now, create, busy);
                    })
                    .response
                    .rect
                    .height()
            })
            .inner;
        if (used - self.card_h).abs() > 0.5 {
            self.card_h = used;
            ui.ctx().request_repaint();
        }
    }

    fn card(&mut self, ui: &mut Ui, st: &AppState, data: &mut Data, now: Instant, create: bool, busy: bool) {
        let t = st.tokens;
        // logo: 48 px rounded square
        let (logo, _) = ui.allocate_exact_size(vec2(48.0, 48.0), egui::Sense::hover());
        ui.painter().rect_filled(logo, CornerRadius::same(10), t.accent_soft);
        icons::paint(
            ui,
            Rect::from_center_size(logo.center(), vec2(28.0, 28.0)),
            "terminal",
            t.accent,
        );
        let note = |ui: &mut Ui, s: &str, c: Color32, size: f32| {
            ui.label(text(s, size, c, false));
        };
        let mut submit;
        if create {
            ui.label(text(&i18n::t("Create a master password"), sizes::text::H1, t.fg, true));
            note(
                ui,
                &i18n::t(
                    "It encrypts the passwords of your servers. The data folder can be moved to another computer.",
                ),
                t.muted,
                sizes::text::BASE,
            );
            note(
                ui,
                &i18n::t(
                    "The master password cannot be recovered: if you forget it, the saved passwords will be lost.",
                ),
                t.warn,
                sizes::text::NOTE,
            );
            let r1 = ui.add_enabled_ui(!busy, |ui| {
                field(
                    ui,
                    &t,
                    "",
                    &i18n::t("Master password (at least 8 characters)"),
                    &mut self.first,
                    true,
                )
            });
            let r2 = ui.add_enabled_ui(!busy, |ui| {
                field(
                    ui,
                    &t,
                    "",
                    &i18n::t("Repeat the master password"),
                    &mut self.second,
                    true,
                )
            });
            if std::mem::take(&mut self.focus) {
                r1.inner.request_focus();
            }
            submit = (r1.inner.lost_focus() || r2.inner.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        } else {
            ui.label(text(APP_NAME, sizes::text::H1, t.fg, true));
            note(
                ui,
                &i18n::t("Enter the master password to open the vault."),
                t.muted,
                sizes::text::BASE,
            );
            let r = ui.add_enabled_ui(!busy, |ui| {
                field(ui, &t, "", &i18n::t("Master password"), &mut self.first, true)
            });
            if std::mem::take(&mut self.focus) {
                r.inner.request_focus();
            }
            submit = r.inner.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        }
        // the error line keeps its height (`min-height: 1.2em`)
        let shown = if self.error.is_empty() {
            " "
        } else {
            self.error.as_str()
        };
        ui.add(egui::Label::new(text(shown, sizes::text::NOTE, t.danger, false)).selectable(true));
        let label = if create {
            i18n::t("Create vault")
        } else {
            i18n::t("Unlock")
        };
        ui.add_enabled_ui(!busy, |ui| {
            if button_full(ui, &t, &label, true).clicked() {
                submit = true;
            }
        });
        if !create && self.restore {
            ui.add_enabled_ui(!busy, |ui| {
                if button_full(ui, &t, &i18n::t("Restore from the backup (vault.bin.bak)"), false).clicked() {
                    self.error.clear();
                    data.begin(Job::Restore, Zeroizing::new(self.first.to_string()));
                }
            });
        }
        if submit && !busy {
            self.error.clear();
            if create {
                match check_new_master(&self.first, &self.second) {
                    Ok(()) => data.begin(Job::Create, Zeroizing::new(self.first.to_string())),
                    Err(e) => self.error = i18n::t(e.message()).into_owned(),
                }
            } else {
                data.begin(Job::Unlock, Zeroizing::new(self.first.to_string()));
            }
        }
        let _ = now;
    }
}

trait ZeroizeNow {
    fn zeroize_now(&mut self);
}

impl ZeroizeNow for Zeroizing<String> {
    fn zeroize_now(&mut self) {
        use zeroize::Zeroize;
        self.as_mut_str().zeroize();
        self.clear();
    }
}

impl ChangeMaster {
    /// Draw the dialog. Returns `true` when it should close.
    pub fn show(&mut self, ctx: &egui::Context, st: &mut AppState, data: &mut Data, now: Instant) -> bool {
        let t = st.tokens;
        let mut enter = false;
        let pressed = crate::modal::show(
            ctx,
            &t,
            "change-master",
            &i18n::t("Change master password"),
            sizes::MODAL_W,
            (&i18n::t("Cancel"), &i18n::t("Edit")),
            |ui| {
                let mut first = None;
                for (hint, buf) in [
                    ("Current master password", &mut self.old),
                    ("New master password", &mut self.new),
                    ("Repeat the new password", &mut self.again),
                ] {
                    let r = field(ui, &t, "", &i18n::t(hint), buf, true);
                    first.get_or_insert(r.id);
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                if std::mem::take(&mut self.focus) {
                    ui.memory_mut(|m| m.request_focus(first.unwrap_or_else(|| egui::Id::unique("none"))));
                }
                let shown = if self.error.is_empty() {
                    " "
                } else {
                    self.error.as_str()
                };
                ui.add(egui::Label::new(text(shown, sizes::text::NOTE, t.danger, false)).selectable(true));
            },
        );
        let mut close = matches!(pressed, Pressed::Cancel | Pressed::Dismiss);
        if pressed == Pressed::Ok || enter {
            self.error.clear();
            match check_new_master(&self.new, &self.again) {
                Err(e) => self.error = i18n::t(e.message()).into_owned(),
                Ok(()) => match data.change_master(&self.old, &self.new) {
                    Ok(()) => {
                        st.toast = Some((i18n::t("Master password changed.").into_owned(), now));
                        close = true;
                    }
                    Err(e) => self.error = vault_error_text(&e),
                },
            }
        }
        if close {
            self.old.zeroize_now();
            self.new.zeroize_now();
            self.again.zeroize_now();
        }
        close
    }
}

/// Keep the compiler honest about the one place that names [`MasterError`] in docs.
#[allow(dead_code)]
fn _uses(_: MasterError) {}

/// `radial-gradient(900px 500px at 50% 0%, accent-soft, transparent)` of `.auth`: a half ellipse from the top edge.
fn glow(ui: &Ui, full: Rect, t: &d256_theme::Tokens) {
    const STEPS: usize = 48;
    let centre = pos2(full.center().x, full.top());
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(centre, t.accent_soft);
    for i in 0..=STEPS {
        let a = std::f32::consts::PI * i as f32 / STEPS as f32;
        let p = pos2(centre.x + 900.0 * a.cos(), centre.y + 500.0 * a.sin());
        mesh.colored_vertex(p, Color32::TRANSPARENT);
    }
    for i in 0..STEPS as u32 {
        mesh.add_triangle(0, i + 1, i + 2);
    }
    ui.painter().with_clip_rect(full).add(egui::Shape::mesh(mesh));
}
