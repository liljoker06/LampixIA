//! The user's say on the changes the model proposes (`edit_file`, `write_file`) and on the
//! commands it wants to run (`run_command`).
//!
//! An answer that proposes one waits for the decision inside its own run, which
//! Stop already ends: stopping drops the wait, and with it its place in [`Approvals`].
//! Nothing else waits meanwhile: other threads go on answering.
//!
//! Which changes wait depends on the mode the user chose: all of them, none, or only the
//! risky ones (see [`Consent`]). Commands wait in every mode, but for those the user allowed
//! in the project.

use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Mutex, MutexGuard},
    task::{Context, Poll},
};

use anyhow::anyhow;
use djinio_core::Mode;
use djinio_i18n::pick;
use serde::Deserialize;
use tauri::State;
use tokio::sync::oneshot;

use crate::{error::CmdResult, state::AppState};

/// What the user decided about a change or a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Accept,
    Reject,
    /// This change, and every later one in the same answer without asking.
    AcceptAll,
    /// This command, and the same one in this project from now on.
    Always,
}

impl Decision {
    pub fn accepts(self) -> bool {
        self != Self::Reject
    }
}

/// A thread id and a step id.
type Key = (String, String);

/// The changes and commands waiting for the user, by thread and step.
#[derive(Default)]
pub struct Approvals {
    waiting: Mutex<HashMap<Key, oneshot::Sender<Decision>>>,
}

impl Approvals {
    /// Starts waiting for the user's decision on a step. Dropping the wait (the answer
    /// was stopped) forgets it.
    pub fn wait(&self, thread_id: &str, step_id: &str) -> Waiting<'_> {
        let (sender, decision) = oneshot::channel();
        let key = (thread_id.to_owned(), step_id.to_owned());
        self.lock().insert(key.clone(), sender);
        Waiting { approvals: self, key, decision }
    }

    /// Passes the user's decision on; `false` when nothing waits for it any more (the
    /// answer was stopped, or the step already decided).
    pub fn decide(&self, thread_id: &str, step_id: &str, decision: Decision) -> bool {
        let sender = self.lock().remove(&(thread_id.to_owned(), step_id.to_owned()));
        sender.is_some_and(|sender| sender.send(decision).is_ok())
    }

    /// A poisoned lock is recovered: the map itself is still consistent.
    fn lock(&self) -> MutexGuard<'_, HashMap<Key, oneshot::Sender<Decision>>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().len()
    }
}

/// The user's decision to come.
pub struct Waiting<'a> {
    approvals: &'a Approvals,
    key: Key,
    decision: oneshot::Receiver<Decision>,
}

impl Future for Waiting<'_> {
    type Output = Decision;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Decision> {
        // The sender gone without a word counts as a no: nothing is written by default.
        Pin::new(&mut self.get_mut().decision).poll(cx).map(|decision| decision.unwrap_or(Decision::Reject))
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.approvals.lock().remove(&self.key);
    }
}

/// The user's decisions on the changes and commands of one answer.
pub struct Consent<'a> {
    approvals: &'a Approvals,
    thread_id: &'a str,
    mode: Mode,
    /// "Accept all in this answer": the later changes are made without asking.
    accept_all: bool,
}

impl<'a> Consent<'a> {
    pub fn new(approvals: &'a Approvals, thread_id: &'a str, mode: Mode) -> Self {
        Self { approvals, thread_id, mode, accept_all: false }
    }

    /// Whether a change waits for the user. Plan mode offers no tool that changes anything:
    /// if one ever got here, it would wait.
    fn asks(&self, risky: bool) -> bool {
        match self.mode {
            _ if self.accept_all => false,
            Mode::AcceptEdits => false,
            Mode::Auto => risky,
            Mode::Manual | Mode::Plan => true,
        }
    }

    /// The user's decision on a change: at once if the mode, or "Accept all in this answer",
    /// already gives it; otherwise once `show` has put it in front of them and they have decided.
    pub async fn decide(&mut self, step_id: &str, risky: bool, show: impl FnOnce()) -> Decision {
        if !self.asks(risky) {
            return Decision::Accept;
        }
        let decision = self.ask(step_id, show).await;
        if decision == Decision::AcceptAll {
            self.accept_all = true;
        }
        decision
    }

    /// The user's decision on a command, whatever the mode: a yes to changes is not a yes to
    /// commands, which can do anything.
    pub async fn decide_command(&self, step_id: &str, show: impl FnOnce()) -> Decision {
        self.ask(step_id, show).await
    }

    async fn ask(&self, step_id: &str, show: impl FnOnce()) -> Decision {
        // Waiting before showing: a quick click can't arrive before anyone listens.
        let waiting = self.approvals.wait(self.thread_id, step_id);
        show();
        waiting.await
    }
}

/// The user's decision on a change (`accept`, `reject` or `acceptAll`) or on a command
/// (`accept`, `reject` or `always`).
#[tauri::command]
pub fn tool_decide(
    state: State<'_, AppState>,
    thread_id: String,
    step_id: String,
    decision: Decision,
) -> CmdResult<()> {
    if state.approvals.decide(&thread_id, &step_id, decision) {
        return Ok(());
    }
    Err(anyhow!(pick(
        "This no longer waits for a decision: the answer has ended.",
        "Cette demande n'attend plus de décision : la réponse est terminée.",
        "Esta petición ya no espera una decisión: la respuesta ha terminado.",
    ))
    .into())
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, pin::pin, task::Waker};

    use tokio::sync::Notify;

    use super::*;

    fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn the_answer_goes_on_with_the_users_decision() {
        let approvals = Approvals::default();
        for decision in [Decision::Accept, Decision::Reject] {
            let mut consent = Consent::new(&approvals, "thread", Mode::Manual);
            let shown = Cell::new(0);
            let mut waiting = pin!(consent.decide("step", false, || shown.set(shown.get() + 1)));
            assert!(poll_once(waiting.as_mut()).is_pending());
            assert_eq!((shown.get(), approvals.len()), (1, 1), "shown, then waiting");
            assert!(!approvals.decide("other thread", "step", decision));
            assert!(approvals.decide("thread", "step", decision));
            assert_eq!(poll_once(waiting.as_mut()), Poll::Ready(decision));
            assert_eq!(approvals.len(), 0);
            assert!(!approvals.decide("thread", "step", decision), "decided once only");
        }
        assert!(Decision::Accept.accepts() && Decision::AcceptAll.accepts() && !Decision::Reject.accepts());
    }

    #[test]
    fn accept_all_covers_the_rest_of_the_answer_only() {
        let approvals = Approvals::default();
        let mut consent = Consent::new(&approvals, "thread", Mode::Manual);
        {
            let mut first = pin!(consent.decide("s1", false, || {}));
            assert!(poll_once(first.as_mut()).is_pending());
            assert!(approvals.decide("thread", "s1", Decision::AcceptAll));
            assert_eq!(poll_once(first.as_mut()), Poll::Ready(Decision::AcceptAll));
        }
        let shown = Cell::new(false);
        let mut second = pin!(consent.decide("s2", true, || shown.set(true)));
        assert_eq!(poll_once(second.as_mut()), Poll::Ready(Decision::Accept));
        assert!(!shown.get(), "not asked again");
        assert_eq!(approvals.len(), 0);

        // The next answer asks again.
        let mut next = Consent::new(&approvals, "thread", Mode::Manual);
        let mut third = pin!(next.decide("s1", false, || {}));
        assert!(poll_once(third.as_mut()).is_pending());
        assert_eq!(approvals.len(), 1);
    }

    #[test]
    fn the_mode_says_which_changes_wait() {
        let approvals = Approvals::default();
        for (mode, risky, waits) in [
            (Mode::Manual, false, true),
            (Mode::Manual, true, true),
            (Mode::AcceptEdits, false, false),
            (Mode::AcceptEdits, true, false),
            (Mode::Auto, false, false),
            (Mode::Auto, true, true),
            (Mode::Plan, false, true),
        ] {
            let mut consent = Consent::new(&approvals, "thread", mode);
            let shown = Cell::new(false);
            let mut decision = pin!(consent.decide("step", risky, || shown.set(true)));
            let now = poll_once(decision.as_mut());
            assert_eq!(now.is_pending(), waits, "{mode:?}, risky: {risky}");
            assert_eq!(shown.get(), waits, "{mode:?}, risky: {risky}");
        }
        // "Accept all in this answer" covers the risky changes of Auto too.
        let mut consent = Consent::new(&approvals, "thread", Mode::Auto);
        consent.accept_all = true;
        assert_eq!(poll_once(pin!(consent.decide("step", true, || {}))), Poll::Ready(Decision::Accept));
    }

    #[test]
    fn commands_wait_whatever_the_mode_and_the_changes_accepted() {
        let approvals = Approvals::default();
        for mode in [Mode::Manual, Mode::AcceptEdits, Mode::Auto] {
            let mut consent = Consent::new(&approvals, "thread", mode);
            consent.accept_all = true;
            let shown = Cell::new(false);
            let mut waiting = pin!(consent.decide_command("step", || shown.set(true)));
            assert!(poll_once(waiting.as_mut()).is_pending() && shown.get(), "{mode:?}");
            assert!(approvals.decide("thread", "step", Decision::Always));
            assert_eq!(poll_once(waiting.as_mut()), Poll::Ready(Decision::Always));
        }
        assert!(Decision::Always.accepts());
    }

    #[test]
    fn stopping_while_waiting_ends_the_wait_and_forgets_it() {
        let approvals = Approvals::default();
        let cancel = Notify::new();
        let mut consent = Consent::new(&approvals, "thread", Mode::Manual);
        let shown = Cell::new(false);
        // As the runner does: the answer races Stop.
        let stopped = tauri::async_runtime::block_on(async {
            let work = consent.decide("step", false, || {
                shown.set(true);
                cancel.notify_one();
            });
            tokio::select! {
                _ = work => false,
                () = cancel.notified() => true,
            }
        });
        assert!(stopped && shown.get());
        assert_eq!(approvals.len(), 0, "no dangling wait");
        assert!(!approvals.decide("thread", "step", Decision::Accept));
    }

    #[test]
    fn a_wait_whose_sender_vanished_counts_as_a_rejection() {
        let approvals = Approvals::default();
        let mut waiting = pin!(approvals.wait("thread", "step"));
        approvals.lock().clear();
        assert_eq!(poll_once(waiting.as_mut()), Poll::Ready(Decision::Reject));
    }

    #[test]
    fn decisions_arrive_as_the_ui_writes_them() {
        let parse = |text: &str| serde_json::from_str::<Decision>(text).unwrap();
        assert_eq!(parse(r#""accept""#), Decision::Accept);
        assert_eq!(parse(r#""reject""#), Decision::Reject);
        assert_eq!(parse(r#""acceptAll""#), Decision::AcceptAll);
        assert_eq!(parse(r#""always""#), Decision::Always);
        assert!(serde_json::from_str::<Decision>(r#""maybe""#).is_err());
    }
}
