//! Password by "expect" for an OpenSSH without `SSH_ASKPASS_REQUIRE` (older than 8.4, e.g. the 8.1 of Windows 10)
//! (Stage 5 d, moved from the old version with the same rules). Only the SAVED account password is typed, and only when
//! it is safe:
//!  1. at most 60 s since ssh started;
//!  2. no automatic input yet in this connection attempt;
//!  3. the user has not typed anything into this session;
//!  4. the line of the cursor ends with an account password prompt and the screen has been quiet for ~150 ms.
//!
//! Anything else (a code, a key passphrase, a second password request) is left to the user, who types it in the terminal.
//! The old version watched the raw bytes of the PTY; the PTY of this version is read by `alacritty_terminal`, so the
//! watcher looks at the line of the cursor and at a counter of screen updates instead (same prompts, same quiet time).
use std::time::{Duration, Instant};

const TAIL_CHARS: usize = 256;

const NOT_ACCOUNT_PASSWORD: [&str; 8] = [
    "passphrase",
    "new password",
    "retype",
    "verification",
    "code",
    "otp",
    "token",
    "новый пароль",
];

/// Does the (ANSI-stripped) text end with an account password prompt?
pub fn prompt_at_end(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(TAIL_CHARS)..].iter().collect();
    let last_line = tail.rsplit('\n').next().unwrap_or("");
    let last_line = last_line.rsplit('\r').next().unwrap_or("");
    let line = last_line.trim_end();
    if line.is_empty() || line.chars().count() > 160 || !line.ends_with(':') {
        return false;
    }
    let lower = line.to_lowercase();
    if !(lower.contains("password") || lower.contains("пароль")) {
        return false;
    }
    !NOT_ACCOUNT_PASSWORD.iter().any(|w| lower.contains(w)) || lower.ends_with("'s password:")
    // "user@code-host's password:" is still the account password
}

/// Who a password prompt is for: `user@host` of `user@host's password:` (`None` for a bare `Password:`).
pub fn prompt_subject(line: &str) -> Option<String> {
    let t = line.trim_end().trim_end_matches(':').trim_end();
    let who = t.strip_suffix("'s password")?;
    who.split_whitespace().last().map(str::to_owned)
}

/// The guard state machine; the caller feeds it what is on the screen.
pub struct Expect {
    start: Instant,
    injected: bool,
    typed: bool,
    last_activity: Option<Instant>,
    seen_activity: u64,
    line: String,
    window: Duration,
    settle: Duration,
}

impl Expect {
    /// A watcher started at `now`.
    pub fn new(now: Instant) -> Self {
        Self {
            start: now,
            injected: false,
            typed: false,
            last_activity: None,
            seen_activity: 0,
            line: String::new(),
            window: Duration::from_secs(60),
            settle: Duration::from_millis(150),
        }
    }

    /// Look at the screen: the text of the line of the cursor and a counter that grows with every screen update.
    pub fn observe(&mut self, cursor_line: &str, activity: u64, now: Instant) {
        if activity != self.seen_activity || self.last_activity.is_none() && !cursor_line.is_empty() {
            self.seen_activity = activity;
            self.last_activity = Some(now);
        }
        if self.line != cursor_line {
            self.line = cursor_line.to_owned();
        }
    }

    /// The user typed into the session: automatic input is off for good.
    pub fn on_user_input(&mut self) {
        self.typed = true;
    }

    /// The password was typed.
    pub fn mark_injected(&mut self) {
        self.injected = true;
    }

    /// Another answer may follow (jump hosts ask one after another): the guards start again from `now`, but the same
    /// screen line does not count as a new prompt until the screen has changed.
    pub fn rearm(&mut self, now: Instant) {
        self.injected = false;
        self.start = now;
        self.last_activity = None;
        self.line.clear();
    }

    /// Can the watcher stop (nothing will ever be typed automatically)?
    pub fn is_finished(&self, now: Instant) -> bool {
        self.injected || self.typed || now.duration_since(self.start) > self.window
    }

    /// Is it time to type the password?
    pub fn should_inject(&self, now: Instant) -> bool {
        if self.is_finished(now) {
            return false;
        }
        let Some(last) = self.last_activity else {
            return false;
        };
        now.duration_since(last) >= self.settle && prompt_at_end(&self.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn recognises_prompts() {
        for p in [
            "root@host's password: ",
            "Password: ",
            "password:",
            "Enter password for user: ",
            "banner line\r\nuser@sshd-password's password: ",
            "Пароль: ",
            "tester@code-host's password: ",
            "x\r\rPassword:",
        ] {
            assert!(prompt_at_end(p), "{p:?}");
        }
    }

    #[test]
    fn rejects_non_prompts() {
        for p in [
            "",
            "Last login: Mon\r\nuser@host:~$ ",
            "Enter passphrase for key '/k': ",
            "Verification code: ",
            "New password: ",
            "Retype new password: ",
            "the word password: appears mid line and more text after it",
            "password: ok\r\nuser@host:~$ ",
            "Password",
            "total 4\r\n-rw-r--r-- 1 u u 0 password.txt\r\n",
        ] {
            assert!(!prompt_at_end(p), "{p:?}");
        }
    }

    fn armed(prompt: &str) -> (Expect, Instant) {
        let t0 = Instant::now();
        let mut e = Expect::new(t0);
        e.observe(prompt, 1, t0 + ms(100));
        (e, t0)
    }

    #[test]
    fn injects_only_after_the_prompt_settled() {
        let (e, t0) = armed("user@h's password: ");
        assert!(!e.should_inject(t0 + ms(150)), "only 50 ms of silence");
        assert!(e.should_inject(t0 + ms(260)));
    }

    #[test]
    fn more_output_after_the_prompt_cancels() {
        let t0 = Instant::now();
        let mut e = Expect::new(t0);
        e.observe("Password: ", 1, t0 + ms(100));
        e.observe("user@host:~$ ", 2, t0 + ms(120));
        assert!(!e.should_inject(t0 + ms(1000)));
    }

    #[test]
    fn a_screen_that_keeps_changing_is_not_quiet() {
        let t0 = Instant::now();
        let mut e = Expect::new(t0);
        e.observe("Password: ", 1, t0 + ms(100));
        e.observe("Password: ", 2, t0 + ms(400)); // something was redrawn
        assert!(!e.should_inject(t0 + ms(450)));
        assert!(e.should_inject(t0 + ms(600)));
    }

    #[test]
    fn never_after_user_typed() {
        let (mut e, t0) = armed("Password: ");
        e.on_user_input();
        assert!(!e.should_inject(t0 + ms(1000)));
        assert!(e.is_finished(t0 + ms(1000)));
    }

    #[test]
    fn never_after_60_seconds() {
        let (e, t0) = armed("Password: ");
        assert!(e.should_inject(t0 + ms(1000)));
        assert!(!e.should_inject(t0 + Duration::from_secs(61)));
    }

    #[test]
    fn only_once() {
        let (mut e, t0) = armed("Password: ");
        assert!(e.should_inject(t0 + ms(1000)));
        e.mark_injected();
        e.observe("user@h's password: ", 5, t0 + ms(2000)); // the server asks again: the user must decide
        assert!(!e.should_inject(t0 + ms(3000)));
    }

    #[test]
    fn a_code_prompt_is_never_answered() {
        let (e, t0) = armed("Verification code: ");
        assert!(!e.should_inject(t0 + ms(1000)));
        let (e, t0) = armed("Enter passphrase for key '/k': ");
        assert!(!e.should_inject(t0 + ms(1000)));
    }

    #[test]
    fn the_subject_of_a_prompt() {
        assert_eq!(
            prompt_subject("tester@sshd-password's password: ").as_deref(),
            Some("tester@sshd-password")
        );
        assert_eq!(
            prompt_subject("Last login\r\nroot@h's password:").as_deref(),
            Some("root@h")
        );
        assert_eq!(prompt_subject("Password: "), None);
        assert_eq!(prompt_subject("Verification code: "), None);
    }

    #[test]
    fn rearm_allows_the_next_prompt_only_after_new_output() {
        let (mut e, t0) = armed("a@h1's password: ");
        assert!(e.should_inject(t0 + ms(1000)));
        e.mark_injected();
        e.rearm(t0 + ms(1000));
        assert!(!e.should_inject(t0 + ms(1500)), "nothing new on the screen yet");
        e.observe("a@h2's password: ", 7, t0 + ms(1600));
        assert!(e.should_inject(t0 + ms(1900)));
    }

    #[test]
    fn silence_without_any_output_does_nothing() {
        let e = Expect::new(Instant::now());
        assert!(!e.should_inject(Instant::now() + Duration::from_secs(5)));
    }
}
