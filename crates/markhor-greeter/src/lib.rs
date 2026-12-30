// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-greeter state machine: the pure login logic
//! behind Markhor's own LightDM greeter (native X11/Rust,
//! speaking the LightDM greeter protocol through
//! liblightdm-gobject, dlopen()ed in main.rs — no WebKit,
//! no GTK). Kept pure so the auth conversation is unit
//! tested without a LightDM daemon, which this build VM
//! does not have; the daemon conversation itself is
//! therefore honestly unproven until a real LightDM box
//! runs it (packaging/greeter/README.md).
//!
//! Conversation shape (liblightdm-gobject):
//! authenticate(user) -> show-prompt(text, secret) ->
//! respond(answer) -> ... -> authentication-complete ->
//! if is_authenticated, start_session_sync(session).
//! The UI collects the password up front (one field, like
//! the lock screen); when PAM's secret prompt arrives the
//! collected password is the response. A non-secret prompt
//! (manual username, 2FA question) switches the field to
//! answering that prompt instead.

use zeroize::Zeroize as _;

#[derive(Debug, Clone, PartialEq)]
pub struct GreeterUser {
    pub name: String,
    pub display: String,
    /// The user's last/default session key, if LightDM
    /// reports one.
    pub session: Option<String>,
    pub logged_in: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GreeterSession {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Hints {
    pub hide_users: bool,
    pub show_manual_login: bool,
    pub has_guest_account: bool,
    pub select_guest: bool,
    pub select_user: Option<String>,
    pub default_session: Option<String>,
    pub autologin_user: Option<String>,
    pub autologin_timeout: i32,
    pub lock: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Picking a user / typing the password.
    Entry,
    /// PAM asked something the collected password does
    /// not answer; the field answers this prompt.
    Prompt { text: String, secret: bool },
    /// authenticate() sent, waiting for prompt/complete.
    Authenticating,
    /// authentication-complete with is_authenticated;
    /// start_session_sync is next (emitted as an action).
    Authenticated,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Authenticate(Option<String>),
    AuthenticateGuest,
    AuthenticateAutologin,
    Respond(String),
    CancelAuthentication,
    StartSession(Option<String>),
}

pub struct GreeterState {
    pub users: Vec<GreeterUser>,
    pub sessions: Vec<GreeterSession>,
    pub hints: Hints,
    pub selected_user: usize,
    pub manual_user: String,
    pub use_manual: bool,
    pub session_idx: usize,
    /// Field contents: password in Entry, prompt answer
    /// in Prompt. Zeroized whenever it is consumed.
    pub entry: String,
    pub message: String,
    pub message_is_error: bool,
    pub phase: Phase,
    /// Password collected before authenticate(), sent as
    /// the response to PAM's first secret prompt.
    pending_response: Option<String>,
    pub guest_selected: bool,
}

impl GreeterState {
    pub fn new(
        users: Vec<GreeterUser>,
        sessions: Vec<GreeterSession>,
        hints: Hints,
    ) -> GreeterState {
        let selected_user = hints
            .select_user
            .as_ref()
            .and_then(|name| users.iter().position(|u| &u.name == name))
            .unwrap_or(0);
        let default_key = users
            .get(selected_user)
            .and_then(|u| u.session.clone())
            .or_else(|| hints.default_session.clone());
        let session_idx = default_key
            .as_ref()
            .and_then(|k| sessions.iter().position(|s| &s.key == k))
            .unwrap_or(0);
        let use_manual = hints.hide_users || users.is_empty();
        GreeterState {
            users,
            sessions,
            guest_selected: hints.select_guest && hints.has_guest_account,
            hints,
            selected_user,
            manual_user: String::new(),
            use_manual,
            session_idx,
            entry: String::new(),
            message: String::new(),
            message_is_error: false,
            phase: Phase::Entry,
            pending_response: None,
        }
    }

    pub fn username(&self) -> Option<String> {
        if self.guest_selected {
            return None;
        }
        if self.use_manual {
            let u = self.manual_user.trim().to_string();
            if u.is_empty() {
                None
            } else {
                Some(u)
            }
        } else {
            self.users.get(self.selected_user).map(|u| u.name.clone())
        }
    }

    pub fn session_key(&self) -> Option<String> {
        self.sessions.get(self.session_idx).map(|s| s.key.clone())
    }

    pub fn select_user(&mut self, idx: usize) {
        if idx < self.users.len() && self.phase == Phase::Entry {
            self.message.clear();
            self.message_is_error = false;
            self.selected_user = idx;
            self.use_manual = false;
            self.guest_selected = false;
            self.entry.zeroize();
            self.entry.clear();
            if let Some(key) = self.users[idx].session.clone() {
                if let Some(pos) = self.sessions.iter().position(|s| s.key == key) {
                    self.session_idx = pos;
                }
            }
        }
    }

    /// R8: switch to manual username entry ("Other…").
    /// show_manual_login was honoured only when the user
    /// list was hidden/empty — a user missing from the
    /// list had no way to log in at all.
    pub fn use_manual_login(&mut self) {
        if self.phase == Phase::Entry {
            self.use_manual = true;
            self.guest_selected = false;
            self.clear_entry();
        }
    }

    /// R26: guest toggle clears any typed password (it
    /// used to survive a guest attempt and sit in the field
    /// for the next user) and manual mode.
    pub fn set_guest(&mut self, on: bool) {
        if self.phase == Phase::Entry {
            self.guest_selected = on && self.hints.has_guest_account;
            if self.guest_selected {
                self.use_manual = false;
                self.clear_entry();
                self.message.clear();
            }
        }
    }

    pub fn cycle_session(&mut self, forward: bool) {
        // R26: not mid-authentication — StartSession would
        // silently use a session picked after PAM started.
        if self.sessions.is_empty() || self.phase != Phase::Entry {
            return;
        }
        let n = self.sessions.len();
        self.session_idx = if forward {
            (self.session_idx + 1) % n
        } else {
            (self.session_idx + n - 1) % n
        };
    }

    fn clear_entry(&mut self) {
        self.entry.zeroize();
        self.entry.clear();
    }

    /// Enter / Login button.
    pub fn submit(&mut self) -> Option<Action> {
        match &self.phase {
            Phase::Entry => {
                if self.guest_selected {
                    self.phase = Phase::Authenticating;
                    self.message.clear();
                    return Some(Action::AuthenticateGuest);
                }
                let user = self.username()?;
                // R26: empty submit burned a PAM failure
                // (faillock count + delay) on an accidental
                // Enter; the lock screen already refuses it.
                if self.entry.is_empty() {
                    self.message = "Enter your password".into();
                    self.message_is_error = false;
                    return None;
                }
                self.pending_response = Some(std::mem::take(&mut self.entry));
                self.phase = Phase::Authenticating;
                self.message.clear();
                Some(Action::Authenticate(Some(user)))
            }
            Phase::Prompt { .. } => {
                let answer = std::mem::take(&mut self.entry);
                self.phase = Phase::Authenticating;
                Some(Action::Respond(answer))
            }
            Phase::Authenticating | Phase::Authenticated => None,
        }
    }

    /// Escape / back: cancel an in-flight authentication,
    /// or clear the field at entry.
    pub fn cancel(&mut self) -> Option<Action> {
        match self.phase {
            Phase::Authenticating | Phase::Prompt { .. } => {
                self.phase = Phase::Entry;
                self.clear_entry();
                if let Some(mut p) = self.pending_response.take() {
                    p.zeroize();
                }
                Some(Action::CancelAuthentication)
            }
            _ => {
                self.clear_entry();
                None
            }
        }
    }

    /// LightDM show-prompt signal.
    pub fn on_show_prompt(&mut self, text: &str, secret: bool) -> Option<Action> {
        if secret {
            if let Some(answer) = self.pending_response.take() {
                self.phase = Phase::Authenticating;
                return Some(Action::Respond(answer));
            }
        }
        self.clear_entry();
        self.phase = Phase::Prompt {
            text: text.trim_end_matches(':').trim()
                .chars().take(256).collect(),
            secret,
        };
        None
    }

    /// LightDM show-message signal.
    pub fn on_show_message(&mut self, text: &str, is_error: bool) {
        // R26: bound daemon-supplied text (layout + paint).
        self.message = text.chars().take(512).collect();
        self.message_is_error = is_error;
    }

    /// LightDM authentication-complete signal.
    pub fn on_authentication_complete(&mut self, authenticated: bool) -> Option<Action> {
        if let Some(mut p) = self.pending_response.take() {
            p.zeroize();
        }
        self.clear_entry();
        if authenticated {
            self.phase = Phase::Authenticated;
            self.message.clear();
            Some(Action::StartSession(self.session_key()))
        } else {
            self.phase = Phase::Entry;
            if self.message.is_empty() {
                self.message = "Incorrect password — try again".into();
                self.message_is_error = true;
            }
            None
        }
    }

    /// LightDM autologin-timer-expired signal.
    pub fn on_autologin_expired(&mut self) -> Option<Action> {
        if self.phase == Phase::Entry {
            self.phase = Phase::Authenticating;
            Some(Action::AuthenticateAutologin)
        } else {
            None
        }
    }

    /// LightDM reset signal (greeter reused after logout).
    pub fn on_reset(&mut self) {
        self.phase = Phase::Entry;
        self.clear_entry();
        self.message.clear();
        self.message_is_error = false;
        // R26: greeter reuse after logout kept the previous
        // user's selection, typed manual username and guest
        // choice on screen for whoever walked up next.
        self.manual_user.clear();
        self.guest_selected =
            self.hints.select_guest && self.hints.has_guest_account;
        self.use_manual = self.hints.hide_users || self.users.is_empty();
        self.selected_user = self.hints.select_user.as_ref()
            .and_then(|name| self.users.iter().position(|u| &u.name == name))
            .unwrap_or(0);
        if let Some(mut p) = self.pending_response.take() {
            p.zeroize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> GreeterState {
        GreeterState::new(
            vec![
                GreeterUser {
                    name: "alex".into(),
                    display: "Alex".into(),
                    session: Some("markhor".into()),
                    logged_in: false,
                },
                GreeterUser {
                    name: "sam".into(),
                    display: "Sam".into(),
                    session: Some("xfce".into()),
                    logged_in: true,
                },
            ],
            vec![
                GreeterSession { key: "markhor".into(), name: "Markhor".into() },
                GreeterSession { key: "xfce".into(), name: "Xfce".into() },
            ],
            Hints {
                default_session: Some("markhor".into()),
                ..Default::default()
            },
        )
    }

    #[test]
    fn password_flow_authenticate_prompt_respond_start() {
        let mut s = fixture();
        assert_eq!(s.username().as_deref(), Some("alex"));
        assert_eq!(s.session_key().as_deref(), Some("markhor"));
        s.entry = "hunter2".into();
        assert_eq!(
            s.submit(),
            Some(Action::Authenticate(Some("alex".into())))
        );
        assert!(s.entry.is_empty(), "password moved out of the field");
        // PAM secret prompt is answered with the collected
        // password, no second typing.
        assert_eq!(
            s.on_show_prompt("Password:", true),
            Some(Action::Respond("hunter2".into()))
        );
        assert_eq!(
            s.on_authentication_complete(true),
            Some(Action::StartSession(Some("markhor".into())))
        );
        assert_eq!(s.phase, Phase::Authenticated);
    }

    #[test]
    fn wrong_password_returns_to_entry_with_message() {
        let mut s = fixture();
        s.entry = "nope".into();
        s.submit();
        s.on_show_prompt("Password:", true);
        assert_eq!(s.on_authentication_complete(false), None);
        assert_eq!(s.phase, Phase::Entry);
        assert!(s.message_is_error && s.message.contains("Incorrect"));
        assert!(s.entry.is_empty());
    }

    #[test]
    fn non_secret_prompt_switches_field_to_answer() {
        let mut s = fixture();
        s.entry = "hunter2".into();
        s.submit();
        // 2FA question: not answered by the password.
        assert_eq!(s.on_show_prompt("One-time code:", false), None);
        assert!(matches!(s.phase, Phase::Prompt { secret: false, .. }));
        s.entry = "123456".into();
        assert_eq!(s.submit(), Some(Action::Respond("123456".into())));
    }

    #[test]
    fn user_and_session_selection() {
        let mut s = fixture();
        s.select_user(1);
        assert_eq!(s.username().as_deref(), Some("sam"));
        assert_eq!(s.session_key().as_deref(), Some("xfce"),
            "user's own session wins");
        s.cycle_session(true);
        assert_eq!(s.session_key().as_deref(), Some("markhor"));
        s.cycle_session(false);
        assert_eq!(s.session_key().as_deref(), Some("xfce"));
    }

    #[test]
    fn manual_login_and_guest_and_cancel() {
        let mut s = GreeterState::new(
            vec![],
            vec![GreeterSession { key: "markhor".into(), name: "Markhor".into() }],
            Hints { hide_users: true, has_guest_account: true, ..Default::default() },
        );
        assert!(s.use_manual);
        assert_eq!(s.submit(), None, "no username yet");
        s.manual_user = "alex".into();
        s.entry = "pw".into();
        assert_eq!(s.submit(), Some(Action::Authenticate(Some("alex".into()))));
        assert_eq!(s.cancel(), Some(Action::CancelAuthentication));
        assert_eq!(s.phase, Phase::Entry);
        s.guest_selected = true;
        assert_eq!(s.submit(), Some(Action::AuthenticateGuest));
    }

    #[test]
    fn manual_login_switch_from_user_list() {
        let mut s = fixture();
        s.entry = "pw".into();
        s.use_manual_login();
        assert!(s.use_manual && s.entry.is_empty());
        assert_eq!(s.submit(), None, "username still needed");
        s.manual_user = "other".into();
        s.entry = "pw".into();
        assert_eq!(s.submit(),
            Some(Action::Authenticate(Some("other".into()))));
    }

    #[test]
    fn autologin_and_reset() {
        let mut s = fixture();
        assert_eq!(s.on_autologin_expired(), Some(Action::AuthenticateAutologin));
        s.on_reset();
        assert_eq!(s.phase, Phase::Entry);
    }

    #[test]
    fn r26_empty_guest_reset_and_session_guards() {
        let mut st = fixture();
        // Empty password: no PAM round.
        assert_eq!(st.submit(), None);
        assert_eq!(st.message, "Enter your password");
        assert_eq!(st.phase, Phase::Entry);
        // Guest toggle clears typed password.
        st.entry = "secret".into();
        st.hints.has_guest_account = true;
        st.set_guest(true);
        assert!(st.guest_selected && st.entry.is_empty());
        // Session cannot change mid-auth.
        st.set_guest(false);
        st.entry = "pw".into();
        assert!(st.submit().is_some());
        let idx = st.session_idx;
        st.cycle_session(true);
        assert_eq!(st.session_idx, idx);
        // Reset forgets the previous user.
        st.manual_user = "someone".into();
        st.use_manual = true;
        st.on_reset();
        assert!(st.manual_user.is_empty());
        assert!(!st.use_manual || st.hints.hide_users);
        assert_eq!(st.phase, Phase::Entry);
        // Daemon text bounded.
        st.on_show_message(&"x".repeat(5000), true);
        assert_eq!(st.message.chars().count(), 512);
    }
}
