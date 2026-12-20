//! The question "Duplicate terminal" (`clone_mode` = `ask`): what was found on the server, the lines to type into the
//! copy (editable), "Show the earlier terminal output on top" and "Do not ask again". Ported from `confirmPlan` of the
//! old `clone.ts`; the tab that opens the copy is wired at Stage 6.

use d256_core::clone::{self, ClonePlan, TermContext};
use d256_core::i18n::t;
use d256_theme::Tokens;
use egui::{Align2, Context, Id, Ui};

use crate::widgets;

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloneAnswer {
    /// Cancel: no copy is opened.
    Cancel,
    /// Open the copy and type `lines` into it (none: "Output only, no commands").
    Open {
        /// Lines to type.
        lines: Vec<String>,
        /// Put the earlier output above the copy.
        prefill: bool,
        /// "Do not ask again": store this choice as `clone_mode` ([`clone::remembered_mode`]).
        remember: bool,
    },
}

/// State of the open dialog.
pub struct CloneDialog {
    found: String,
    lines: String,
    prefill: bool,
    remember: bool,
}

impl CloneDialog {
    /// The dialog for what was found (`ctx`) and the plan made from it.
    pub fn new(ctx: &TermContext, plan: &ClonePlan) -> Self {
        Self {
            found: plan.found_text(ctx),
            lines: plan.lines.join("\n"),
            prefill: plan.prefill,
            remember: false,
        }
    }

    /// Draw it (call every frame while it is open); `Some` once the user has answered.
    pub fn show(&mut self, ctx: &Context, tokens: &Tokens) -> Option<CloneAnswer> {
        let mut answer = None;
        egui::Window::new(t("Duplicate terminal").into_owned())
            .id(Id::unique("d256-clone-dialog"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .default_width(520.0)
            .show(ctx, |ui| answer = self.body(ui, tokens));
        answer
    }

    fn body(&mut self, ui: &mut Ui, tokens: &Tokens) -> Option<CloneAnswer> {
        ui.label(self.found.as_str());
        ui.add_space(4.0);
        let hint = ui.label(egui::RichText::new(t("These commands will be typed into the copy, one per line. You can change or remove them. The state of the running program (its internal data) is not copied: it will start again.")).color(tokens.muted));
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::multiline(&mut self.lines)
                .id(Id::unique("d256-clone-lines"))
                .desired_rows(5)
                .desired_width(f32::INFINITY)
                .code_editor(),
        )
        .labelled_by(hint.id);
        ui.checkbox(&mut self.prefill, t("Show the earlier terminal output on top"));
        ui.checkbox(&mut self.remember, t("Do not ask again (can be restored in Settings)"));
        ui.add_space(6.0);
        let mut answer = None;
        ui.horizontal_wrapped(|ui| {
            if widgets::button(ui, tokens, None, &t("Cancel"), false).clicked() {
                answer = Some(CloneAnswer::Cancel);
            }
            if widgets::button(ui, tokens, None, &t("Output only, no commands"), false).clicked() {
                answer = Some(self.open(Vec::new()));
            }
            if widgets::button(ui, tokens, None, &t("Duplicate"), true).clicked() {
                answer = Some(self.open(clone::parse_lines(&self.lines)));
            }
        });
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            answer = Some(CloneAnswer::Cancel);
        }
        answer
    }

    fn open(&self, lines: Vec<String>) -> CloneAnswer {
        CloneAnswer::Open {
            lines,
            prefill: self.prefill,
            remember: self.remember,
        }
    }
}
