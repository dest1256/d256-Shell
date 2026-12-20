//! Part 5(e): the "Duplicate terminal" question (ask mode): texts, edited lines, the three buttons, the two checkboxes.
#![allow(clippy::expect_used, clippy::unwrap_used)] // tests: a failure should stop the test

use d256_app::clone_dialog::{CloneAnswer, CloneDialog};
use d256_app::{AppState, setup};
use d256_core::clone::{TermContext, build_plan};
use d256_core::i18n;
use egui_kittest::{Harness, kittest::Queryable};

static LANG: std::sync::Mutex<()> = std::sync::Mutex::new(());

const KEYS: [&str; 11] = [
    "Duplicate terminal",
    "These commands will be typed into the copy, one per line. You can change or remove them. The state of the running program (its internal data) is not copied: it will start again.",
    "Show the earlier terminal output on top",
    "Do not ask again (can be restored in Settings)",
    "Cancel",
    "Output only, no commands",
    "Duplicate",
    "Found on the server: {0}.",
    "folder {0}",
    "running: {0}",
    "Could not determine the state of the terminal: {0}",
];

fn ctx() -> TermContext {
    TermContext {
        found: true,
        shell: "bash".into(),
        cwd: Some("/srv/app".into()),
        fg: Some(vec!["tail".into(), "-f".into(), "x.log".into()]),
        fg_comm: Some("tail".into()),
        ..TermContext::default()
    }
}

fn harness() -> Harness<'static, (CloneDialog, Option<CloneAnswer>)> {
    let c = ctx();
    let dialog = CloneDialog::new(&c, &build_plan(&c, &[]));
    let tokens = AppState::default().tokens;
    Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_context_setup(move |ctx| setup(ctx, &tokens))
        .build_ui_state(
            move |ui, (d, ans): &mut (CloneDialog, Option<CloneAnswer>)| {
                if ans.is_none() {
                    *ans = d.show(ui.ctx(), &AppState::default().tokens);
                }
            },
            (dialog, None),
        )
}

#[test]
fn the_texts_are_in_every_language() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    for (code, _) in i18n::LANGUAGES.iter().filter(|(c, _)| *c != "en") {
        for k in KEYS {
            assert!(i18n::has_entry(code, k), "{code}: no catalog entry for {k:?}");
        }
    }
}

#[test]
fn the_summary_the_lines_and_duplicate() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness();
    h.run();
    h.get_by_label("Found on the server: folder /srv/app · running: tail -f x.log.");
    h.get_by_label("Duplicate terminal");
    h.get_by_label("Duplicate").click();
    h.run();
    assert_eq!(
        h.state().1,
        Some(CloneAnswer::Open {
            lines: vec!["cd /srv/app".into(), "tail -f x.log".into()],
            prefill: true,
            remember: false
        })
    );
}

#[test]
fn output_only_cancel_and_remember() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness();
    h.run();
    h.get_by_label("Do not ask again (can be restored in Settings)").click();
    h.get_by_label("Show the earlier terminal output on top").click();
    h.run();
    h.get_by_label("Output only, no commands").click();
    h.run();
    assert_eq!(
        h.state().1,
        Some(CloneAnswer::Open {
            lines: vec![],
            prefill: false,
            remember: true
        })
    );
    let mut h = harness();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().1, Some(CloneAnswer::Cancel));
}

#[test]
fn the_lines_can_be_edited_before_duplicating() {
    let _g = LANG.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_language("en");
    let mut h = harness();
    h.run();
    // the text box starts with the plan; select all and type the user's own lines
    let edit = h.get_by_role(egui::accesskit::Role::MultilineTextInput);
    edit.click();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.get_by_role(egui::accesskit::Role::MultilineTextInput)
        .type_text("  cd /opt\nls -la  ");
    h.run();
    h.get_by_label("Duplicate").click();
    h.run();
    assert_eq!(
        h.state().1,
        Some(CloneAnswer::Open {
            lines: vec!["cd /opt".into(), "ls -la".into()],
            prefill: true,
            remember: false
        })
    );
}
