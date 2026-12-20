//! What the application does for the asks of the panels (6(b)): open a terminal for a host, close and restart tabs, the
//! questions before that, Duplicate, replacing a host key, saving a password that was typed after a refusal, locking.
//! Owns the tokio runtime of all connections.

use crate::clone_dialog::{CloneAnswer, CloneDialog};
use crate::data::Data;
use crate::state::{Action, AppState, Confirm, HomeEntry};
use crate::tabs::{Env, LinkState, Page, TabId, TerminalTab};
use d256_core::clone::{self, CloneAction, CloneMode, ClonePlan, TermContext};
use d256_core::i18n::{t, tf};
use d256_core::model::ctx_for_server;
use d256_core::registry::Layer;
use serde_json::json;
use std::time::Instant;
use tokio::sync::oneshot;

/// State of a running "Duplicate".
enum Dup {
    /// Looking at the server (the context of the shell).
    Detecting {
        tab: TabId,
        rx: oneshot::Receiver<TermContext>,
        task: tokio::task::AbortHandle,
    },
    /// Waiting for the answer of the user.
    Asking {
        tab: TabId,
        plan: ClonePlan,
        dialog: Box<CloneDialog>,
    },
}

/// The runtime of the connections and the actions that need it.
pub struct Runner {
    /// Kept so that the runtime lives as long as the tabs do (dropping it stops every task).
    _rt: tokio::runtime::Runtime,
    env: Env,
    dup: Option<Dup>,
    saved: Saver,
}

/// How long a change of the tabs waits before it is written to `settings.json` (like the 400 ms debounce of the old UI).
const SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(400);

/// Writes the tabs down while the program works (`restore_tabs`, `saved_tabs`).
#[derive(Default)]
struct Saver {
    /// The tabs of the last run have been brought back (or there was nothing to bring): writing may begin.
    ready: bool,
    /// The text written last.
    last: String,
    /// A newer text and when it was first seen.
    pending: Option<(Instant, String)>,
}

impl Runner {
    /// Build the runtime (two worker threads: connections wait most of the time) and the environment of the tabs.
    pub fn new(data: &Data, repaint: std::sync::Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("d256-net")
            .enable_all()
            .build()?;
        let env = Env {
            rt: rt.handle().clone(),
            dirs: data.dirs.clone(),
            exe: std::env::current_exe()?,
            repaint,
        };
        Ok(Self {
            _rt: rt,
            env,
            dup: None,
            saved: Saver::default(),
        })
    }

    /// The hosts for the Home page: refreshed when the vault changed.
    pub fn refresh_hosts(st: &mut AppState, data: &Data) {
        let Some(v) = data.vault() else {
            st.servers.clear();
            st.sessions = 0;
            return;
        };
        let fp = |s: &d256_core::vault::Server| (s.id.clone(), s.name.clone(), s.updated);
        let same = st.servers.len() == v.data.servers.len()
            && st.servers.iter().zip(&v.data.servers).all(|(e, s)| {
                let (id, name, _) = fp(s);
                e.id == id && e.name == name && e.detail == detail(s)
            });
        if same {
            return;
        }
        let tree = data.tree();
        let mut entries: Vec<HomeEntry> = Vec::new();
        fn walk(f: &d256_core::model::FolderNode, out: &mut Vec<String>) {
            for i in &f.items {
                if i.kind == d256_core::model::ItemKind::Server {
                    out.push(i.id.clone());
                }
            }
            for c in &f.folders {
                walk(c, out);
            }
        }
        let mut order: Vec<String> = Vec::new();
        for i in &tree.items {
            if i.kind == d256_core::model::ItemKind::Server {
                order.push(i.id.clone());
            }
        }
        for f in &tree.folders {
            walk(f, &mut order);
        }
        for id in order {
            if let Some(s) = v.data.servers.iter().find(|s| s.id == id) {
                entries.push(HomeEntry {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    detail: detail(s),
                    sftp_only: s.kind == "sftp",
                });
            }
        }
        st.sessions = entries.len();
        st.servers = entries;
    }

    /// Keep what the tabs have to hand over (a typed password that worked) and show the end of a session.
    pub fn tick(&mut self, st: &mut AppState, data: &mut Data) {
        st.tabs.poll();
        // a grey tab that is shown connects (`onShow` of the old lazy tab)
        let shown = st.tabs.active();
        if st.tabs.get(shown).is_some_and(|t| matches!(t.page, Page::Lazy(_))) {
            self.wake(st, data, shown);
        }
        self.save_step(st, data, Instant::now());
        let mut save: Vec<(String, zeroize::Zeroizing<String>)> = Vec::new();
        for tab in st.tabs.list_mut() {
            if let Page::Terminal(tt) = &mut tab.page {
                if let Some(p) = tt.password_to_save.take() {
                    save.push((tt.server.id.clone(), p));
                }
                end_note(tt);
            }
        }
        for (id, pw) in save {
            if let Some(v) = data.vault_mut()
                && let Some(s) = v.data.servers.iter_mut().find(|s| s.id == id)
            {
                s.password = pw.to_string();
                s.updated = now_secs();
                if v.save().is_err() {
                    st.toast = Some((t("Could not save the password.").into_owned(), Instant::now()));
                }
            }
        }
        self.dup_step(st, data);
    }

    /// Do what the panels asked during the frame.
    pub fn process(&mut self, st: &mut AppState, data: &mut Data) {
        let acts = std::mem::take(&mut st.actions);
        for a in acts {
            match a {
                Action::Open(id) => self.open(st, data, &id),
                Action::Close(ids) => match crate::tabs_ui::close_question(st, &ids) {
                    Some(q) => st.confirm = Some(q),
                    None => close(st, &ids),
                },
                Action::CloseNow(ids) => close(st, &ids),
                Action::Restart(id) => self.restart(st, data, id),
                Action::RestartNow(id) => {
                    st.tabs.activate(id);
                    if let Some(tt) = terminal(st, id) {
                        tt.connect();
                    }
                }
                Action::NeverAskRestart => {
                    let _ = data.settings.set(&Layer::Global, "confirm_restart", json!(false));
                    let _ = data.settings.save();
                }
                Action::Duplicate(id) => self.dup_start(st, id),
                Action::Rename(id) => {
                    if let Some(tab) = st.tabs.get(id) {
                        st.rename = Some(crate::state::Rename {
                            id,
                            text: tab.title.clone(),
                            fresh: true,
                        });
                    }
                }
                Action::Wake(id) => self.wake(st, data, id),
                Action::ReplaceHostKey(id) => replace_key(st, data, id),
                Action::Lock => {
                    if st.tabs.any_connected() {
                        st.confirm = Some(Confirm {
                            action: Action::LockNow,
                            title: t("Lock the vault?").into_owned(),
                            body: t("The open sessions will be closed and the programs running in them will be interrupted.")
                                .into_owned(),
                            ok: t("Lock").into_owned(),
                            never: None,
                        });
                    } else {
                        st.actions.push(Action::LockNow);
                    }
                }
                Action::LockNow => {
                    st.lock_requested = true;
                }
            }
        }
    }

    /// A grey tab becomes a terminal tab and connects; its place and title stay.
    fn wake(&mut self, st: &mut AppState, data: &Data, id: TabId) {
        let Some(tab) = st.tabs.get_mut(id) else { return };
        let Page::Lazy(rec) = &tab.page else { return };
        let rec = (**rec).clone();
        let Some(mut server) = data
            .vault()
            .and_then(|v| v.data.servers.iter().find(|s| s.id == rec.id))
            .cloned()
        else {
            // the host was deleted meanwhile: the grey tab goes
            st.tabs.close(id);
            return;
        };
        if let Some(dir) = rec.dir.as_deref().filter(|d| !d.is_empty()) {
            server.initial_dir = Some(dir.to_owned());
        }
        let settings = data.settings_for_server(&rec.id);
        let pref = pref_for(data, &rec.id);
        let mut tt = TerminalTab::new(self.env.clone(), server, settings, pref);
        tt.saved_dir = rec.dir.clone();
        tab.page = Page::Terminal(Box::new(tt));
    }

    // ------------------------------------------------------------------------------------ remembered tabs

    /// After the vault is unlocked: the tabs of the last run come back as grey tabs (when `restore_tabs` is on); the shown
    /// one connects at once. Without `restore_tabs` the remembered tabs are erased, as in the old UI.
    pub fn restore(&mut self, st: &mut AppState, data: &mut Data) {
        let s = data.global();
        if !s.restore_tabs {
            if !s.saved_tabs.is_empty() {
                let _ = data.settings.set(&Layer::Global, "saved_tabs", json!([]));
                let _ = data.settings.save();
            }
        } else if let Some(v) = data.vault() {
            let plan = d256_core::saved_tabs::plan(&s.saved_tabs, |id| v.data.servers.iter().any(|x| x.id == id));
            let mut shown = None;
            for rec in plan {
                let active = rec.active;
                let id = st.tabs.open_lazy(rec);
                if active {
                    shown = Some(id);
                }
            }
            st.tabs.activate(shown.unwrap_or(0));
        }
        self.saved.ready = true;
        self.saved.last = self.saved_text(st, data);
    }

    /// The text that would be written now.
    fn saved_text(&self, st: &AppState, data: &Data) -> String {
        let s = data.global();
        let list = if s.restore_tabs {
            d256_core::saved_tabs::merge(&st.tabs.snapshot(), &s.saved_tabs)
        } else {
            Vec::new()
        };
        serde_json::to_string(&list).unwrap_or_default()
    }

    /// Write changed tabs down once they stayed the same for [`SAVE_DELAY`].
    fn save_step(&mut self, st: &AppState, data: &mut Data, now: Instant) {
        if !self.saved.ready {
            return;
        }
        let s = data.global();
        if !s.restore_tabs && s.saved_tabs.is_empty() {
            return;
        }
        let text = self.saved_text(st, data);
        if text == self.saved.last {
            self.saved.pending = None;
            return;
        }
        match &self.saved.pending {
            Some((_, p)) if *p == text => {}
            _ => self.saved.pending = Some((now, text)),
        }
        if let Some((since, _)) = &self.saved.pending
            && now.duration_since(*since) >= SAVE_DELAY
        {
            self.write_saved(data);
        }
    }

    /// Time until the pending change is written (the window wakes up for it).
    pub fn save_pending(&self, now: Instant) -> Option<std::time::Duration> {
        self.saved.pending.as_ref().map(|(since, _)| {
            SAVE_DELAY.saturating_sub(now.duration_since(*since)) + std::time::Duration::from_millis(20)
        })
    }

    fn write_saved(&mut self, data: &mut Data) {
        if let Some((_, text)) = self.saved.pending.take()
            && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
            && data.settings.set(&Layer::Global, "saved_tabs", v).is_ok()
            && data.settings.save().is_ok()
        {
            self.saved.last = text;
        }
    }

    /// Before the tabs are closed by a lock: the last state is written at once and writing stops until the next unlock.
    pub fn flush_saved(&mut self, st: &AppState, data: &mut Data) {
        if self.saved.ready {
            let text = self.saved_text(st, data);
            let s = data.global();
            if text != self.saved.last && (s.restore_tabs || !s.saved_tabs.is_empty()) {
                self.saved.pending = Some((Instant::now(), text));
                self.write_saved(data);
            }
        }
        self.saved.ready = false;
        self.saved.pending = None;
    }

    fn open(&mut self, st: &mut AppState, data: &Data, id: &str) {
        let Some(server) = data
            .vault()
            .and_then(|v| v.data.servers.iter().find(|s| s.id == id))
            .cloned()
        else {
            return;
        };
        let settings = data.settings_for_server(id);
        let pref = pref_for(data, id);
        let name = server.name.clone();
        let tab = TerminalTab::new(self.env.clone(), server, settings, pref);
        st.tabs.open(name, tab);
    }

    fn restart(&mut self, st: &mut AppState, _data: &Data, id: TabId) {
        let Some(tt) = terminal(st, id) else { return };
        let running = matches!(tt.link, LinkState::Live | LinkState::Connecting);
        if running && tt.settings.confirm_restart {
            let name = tt.server.name.clone();
            st.confirm = Some(Confirm {
                action: Action::RestartNow(id),
                title: tf("Restart \u{201c}{0}\u{201d}?", &[&name]),
                body: t("The terminal will be opened again: the programs running in it are interrupted. The files and the explorer stay.")
                    .into_owned(),
                ok: t("Restart").into_owned(),
                never: Some(false),
            });
        } else {
            tt.connect();
            st.tabs.activate(id);
        }
    }

    // ------------------------------------------------------------------------------------------ Duplicate

    fn dup_start(&mut self, st: &mut AppState, id: TabId) {
        if self.dup.is_some() {
            return;
        }
        let Some(tt) = terminal(st, id) else { return };
        let (Some(_), LinkState::Live) = (&tt.session, &tt.link) else {
            return;
        };
        match tt.conn.clone() {
            Some(conn) => {
                let (tx, rx) = oneshot::channel();
                let repaint = self.env.repaint.clone();
                let task = self
                    .env
                    .rt
                    .spawn(async move {
                        let c = d256_ssh::context::term_context(&conn, None).await;
                        let _ = tx.send(c);
                        repaint();
                    })
                    .abort_handle();
                self.dup = Some(Dup::Detecting { tab: id, rx, task });
            }
            None => {
                // OpenSSH terminal: what is running on the server can only be read over a connection of our own; that
                // second login is not made yet (6(b) difference), so only the earlier output is copied
                let c = TermContext::not_found(
                    "The state of an OpenSSH terminal cannot be read yet: only the earlier output is copied.",
                );
                self.dup_decide(st, id, c);
            }
        }
    }

    fn dup_step(&mut self, st: &mut AppState, _data: &mut Data) {
        if let Some(Dup::Detecting { tab, rx, .. }) = &mut self.dup
            && let Ok(c) = rx.try_recv()
        {
            let tab = *tab;
            self.dup = None;
            self.dup_decide(st, tab, c);
        }
    }

    fn dup_decide(&mut self, st: &mut AppState, id: TabId, c: TermContext) {
        let Some(tt) = terminal(st, id) else { return };
        let typed = tt.session.as_ref().map(|s| s.env_commands()).unwrap_or_default();
        let plan = clone::build_plan(&c, &typed);
        match clone::decide(CloneMode::parse(&tt.settings.clone_mode), &c, &plan) {
            CloneAction::Open { prefill, lines } => self.open_copy(st, id, prefill, lines, &plan),
            CloneAction::Confirm => {
                self.dup = Some(Dup::Asking {
                    tab: id,
                    dialog: Box::new(CloneDialog::new(&c, &plan)),
                    plan,
                });
            }
        }
    }

    fn open_copy(&mut self, st: &mut AppState, id: TabId, prefill: bool, lines: Vec<String>, plan: &ClonePlan) {
        let Some(tt) = terminal(st, id) else { return };
        let snapshot = match (&tt.session, prefill) {
            (Some(s), true) => s.snapshot(),
            _ => Vec::new(),
        };
        let env_cmds = if lines.is_empty() { Vec::new() } else { plan.env.clone() };
        let copy = TerminalTab::with_copy(
            self.env.clone(),
            tt.server.clone(),
            tt.settings.clone(),
            tt.pref,
            snapshot,
            env_cmds,
            lines,
        );
        let title = tt.server.name.clone();
        st.tabs.open(title, copy);
    }

    /// Draw the dialogs of a running Duplicate and take its answer.
    pub fn dup_ui(&mut self, ctx: &egui::Context, st: &mut AppState, data: &mut Data) {
        let tokens = st.tokens;
        let mut finish: Option<(TabId, CloneAnswer, ClonePlan)> = None;
        match &mut self.dup {
            Some(Dup::Detecting { tab, task, .. }) => {
                let tab = *tab;
                let r = crate::modal::show(
                    ctx,
                    &tokens,
                    "dup-wait",
                    &t("Duplicate terminal"),
                    d256_theme::sizes::MODAL_W,
                    (&t("Cancel"), &t("Duplicate")),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Connecting\u{2026}"));
                        });
                    },
                );
                let _ = tab;
                if matches!(r, crate::modal::Pressed::Cancel | crate::modal::Pressed::Dismiss) {
                    task.abort();
                    self.dup = None;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(Dup::Asking { tab, plan, dialog }) => {
                if let Some(ans) = dialog.show(ctx, &tokens) {
                    finish = Some((*tab, ans, plan.clone()));
                }
            }
            None => {}
        }
        if let Some((tab, ans, plan)) = finish {
            self.dup = None;
            if let CloneAnswer::Open {
                lines,
                prefill,
                remember,
            } = ans
            {
                if remember {
                    let mode = clone::remembered_mode(&lines);
                    let _ = data.settings.set(&Layer::Global, "clone_mode", json!(mode.as_str()));
                    let _ = data.settings.save();
                }
                self.open_copy(st, tab, prefill, lines, &plan);
            }
        }
    }
}

fn detail(s: &d256_core::vault::Server) -> String {
    format!("{}@{}:{}", s.username, s.host, s.port)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn terminal(st: &mut AppState, id: TabId) -> Option<&mut TerminalTab> {
    match &mut st.tabs.get_mut(id)?.page {
        Page::Terminal(t) => Some(t),
        Page::Home | Page::Lazy(_) => None,
    }
}

fn close(st: &mut AppState, ids: &[TabId]) {
    for id in ids {
        st.tabs.close(*id);
    }
}

/// `terminal_engine` of the host.
pub fn pref_for(data: &Data, id: &str) -> d256_ssh::openssh::EnginePref {
    let ctx = match data.vault() {
        Some(v) => ctx_for_server(&v.data, id),
        None => d256_core::registry::Ctx::default(),
    };
    let v = data
        .settings
        .get("terminal_engine", &ctx)
        .and_then(|r| r.value.as_str().map(str::to_owned));
    crate::connect::pref_of(v.as_deref().unwrap_or("auto"))
}

/// After a Wrong-key question was confirmed twice: write the new key and connect again.
fn replace_key(st: &mut AppState, data: &Data, id: TabId) {
    let Some(tt) = terminal(st, id) else { return };
    if let Some(crate::connect::Failure::HostKeyChanged(i)) = tt.failure.clone() {
        match d256_core::known_hosts::replace(&data.dirs.known_hosts(), &i.host, i.port, &i.key_type, &i.key_b64) {
            Ok(()) => tt.connect(),
            Err(e) => tt.failure = Some(crate::connect::Failure::Message(e.to_string())),
        }
    }
}

/// Print "Session ended ..." into the terminal once, like the old terminal did.
fn end_note(tt: &mut TerminalTab) {
    let line = match &tt.link {
        LinkState::Ended(code) => tf(
            "Session ended, code {0}. Enter reconnects, Esc closes the tab",
            &[&code.map_or_else(|| "?".to_owned(), |c| c.to_string())],
        ),
        LinkState::Lost(m) => d256_core::i18n::tm(m),
        _ => return,
    };
    if tt.ended_noted {
        return;
    }
    tt.ended_noted = true;
    if let Some(s) = &tt.session {
        s.screen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .feed(format!("\r\n\x1b[90m[{line}]\x1b[0m\r\n").as_bytes());
    }
}
