//! The user's say on the changes the model proposes (`edit_file`, `write_file`) and on the
//! commands it wants to run (`run_command`).
//!
//! An answer that proposes one waits for the decision inside its own run, which
//! Stop already ends: stopping drops the wait, and with it its place in [`Approvals`].
//! Nothing else waits meanwhile: other threads go on answering.
//!
//! What waits depends on the mode the user chose and on how much there is to lose (see
//! [`Leave::covers`]). They may change the mode during the answer: it holds for its sub-agents
//! too, and lets go at once what it no longer asks about. Commands the user allowed in the
//! project never come here.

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
    /// This change and every later one in the same answer, its sub-agents included; or, for a
    /// command, the same with commands.
    AcceptAll,
    /// This command, and the same one in this project from now on.
    Always,
}

impl Decision {
    pub fn accepts(self) -> bool {
        self != Self::Reject
    }
}

/// How much there is to lose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stakes {
    Ordinary,
    /// Worth a look first.
    Risky,
    /// It could wipe out the project, or files elsewhere: asked in every mode.
    Grave,
}

/// What the model wants to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Change(Stakes),
    Command(Stakes),
}

/// What the user lets one of their answers do without asking, sub-agents included.
#[derive(Debug, Clone, Copy, Default)]
struct Leave {
    mode: Mode,
    /// "Accept all in this answer".
    changes: bool,
    /// "Run everything in this answer".
    commands: bool,
}

impl Leave {
    /// Whether the model may go ahead without asking.
    fn covers(self, act: Act) -> bool {
        match (self.mode, act) {
            (_, Act::Change(Stakes::Grave) | Act::Command(Stakes::Grave)) => false,
            (Mode::FullAccess, _) => true,
            (_, Act::Change(_)) if self.changes => true,
            (_, Act::Command(_)) if self.commands => true,
            (Mode::Auto, Act::Change(stakes) | Act::Command(stakes)) => stakes == Stakes::Ordinary,
            (Mode::AcceptEdits, Act::Change(_)) => true,
            // Plan mode offers no tool that changes anything: if one ever got here, it would wait.
            (Mode::AcceptEdits | Mode::Manual | Mode::Plan, _) => false,
        }
    }
}

/// A thread id and a step id.
type Key = (String, String);

struct Pending {
    /// The user's thread at the top: its own, or the one the sub-agent works for.
    root: String,
    act: Act,
    sender: oneshot::Sender<Decision>,
}

#[derive(Default)]
struct Inner {
    /// The changes and commands waiting for the user, by thread and step.
    waiting: HashMap<Key, Pending>,
    /// The answers under way, by the user's thread.
    leaves: HashMap<String, Leave>,
}

impl Inner {
    /// Lets go what waited in this answer and no longer has to.
    fn release(&mut self, root: &str) {
        let Some(leave) = self.leaves.get(root).copied() else { return };
        for (_, pending) in self.waiting.extract_if(|_, pending| pending.root == root && leave.covers(pending.act)) {
            let _ = pending.sender.send(Decision::Accept);
        }
    }
}

/// What the user lets the answers under way do, and what waits for them.
#[derive(Default)]
pub struct Approvals {
    inner: Mutex<Inner>,
}

impl Approvals {
    /// An answer starts in one of the user's threads.
    pub fn start(&self, root: &str, mode: Mode) {
        self.lock().leaves.insert(root.to_owned(), Leave { mode, ..Leave::default() });
    }

    /// It is over, with its sub-agents.
    pub fn end(&self, root: &str) {
        self.lock().leaves.remove(root);
    }

    /// The mode of the answer under way in this thread, as it stands.
    pub fn mode(&self, root: &str) -> Option<Mode> {
        self.lock().leaves.get(root).map(|leave| leave.mode)
    }

    /// The user changed the mode while the model answers: from now on, and for what waits.
    pub fn change_mode(&self, root: &str, mode: Mode) {
        let mut inner = self.lock();
        if let Some(leave) = inner.leaves.get_mut(root) {
            // It takes back "all in this answer" too: the user may want to see again.
            *leave = Leave { mode, ..Leave::default() };
            inner.release(root);
        }
    }

    /// "All in this answer": the acts of the same kind don't wait any more.
    fn allow_all(&self, root: &str, act: Act) {
        let mut inner = self.lock();
        if let Some(leave) = inner.leaves.get_mut(root) {
            match act {
                Act::Change(_) => leave.changes = true,
                Act::Command(_) => leave.commands = true,
            }
            inner.release(root);
        }
    }

    /// Starts waiting for the user's decision on a step, unless their leave already covers it
    /// (`None`): both under one lock, so that a mode changed meanwhile isn't missed. Dropping the
    /// wait (the answer was stopped) forgets it.
    fn wait(&self, consent: &Consent<'_>, step_id: &str, act: Act) -> Option<Waiting<'_>> {
        let mut inner = self.lock();
        let leave = inner.leaves.get(consent.root).copied();
        if leave.unwrap_or(Leave { mode: consent.mode, ..Leave::default() }).covers(act) {
            return None;
        }
        let (sender, decision) = oneshot::channel();
        let key = (consent.thread_id.to_owned(), step_id.to_owned());
        inner.waiting.insert(key.clone(), Pending { root: consent.root.to_owned(), act, sender });
        Some(Waiting { approvals: self, key, decision })
    }

    /// Passes the user's decision on; `false` when nothing waits for it any more (the
    /// answer was stopped, or the step already decided).
    pub fn decide(&self, thread_id: &str, step_id: &str, decision: Decision) -> bool {
        let pending = self.lock().waiting.remove(&(thread_id.to_owned(), step_id.to_owned()));
        pending.is_some_and(|pending| pending.sender.send(decision).is_ok())
    }

    /// A poisoned lock is recovered: the maps themselves are still consistent.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().waiting.len()
    }
}

/// The user's decision to come.
struct Waiting<'a> {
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
        self.approvals.lock().waiting.remove(&self.key);
    }
}

/// The user's decisions on the changes and commands of one answer.
pub struct Consent<'a> {
    approvals: &'a Approvals,
    thread_id: &'a str,
    /// The user's thread at the top, whose mode counts.
    root: &'a str,
    /// The mode the answer started with.
    mode: Mode,
}

impl<'a> Consent<'a> {
    pub fn new(approvals: &'a Approvals, thread_id: &'a str, root: &'a str, mode: Mode) -> Self {
        Self { approvals, thread_id, root, mode }
    }

    /// The mode right now: the user may have changed it since the answer started.
    pub fn mode(&self) -> Mode {
        self.approvals.mode(self.root).unwrap_or(self.mode)
    }

    /// The user's decision: at once if their mode, or "all in this answer", already gives it;
    /// otherwise once `show` has put it in front of them and they have decided.
    pub async fn decide(&self, step_id: &str, act: Act, show: impl FnOnce()) -> Decision {
        // Waiting before showing: a quick click can't arrive before anyone listens.
        let Some(waiting) = self.approvals.wait(self, step_id, act) else { return Decision::Accept };
        show();
        let decision = waiting.await;
        if decision == Decision::AcceptAll {
            self.approvals.allow_all(self.root, act);
        }
        decision
    }
}

/// The mode of the answer under way in this thread, changed while it works; its sub-agents
/// follow. Without one, nothing to do: the next message says its mode.
#[tauri::command]
pub fn set_mode(state: State<'_, AppState>, thread_id: String, mode: Mode) -> CmdResult<()> {
    let root = state.store().root(&thread_id)?.id.clone();
    state.approvals.change_mode(&root, mode);
    Ok(())
}

/// The user's decision on a change (`accept`, `reject` or `acceptAll`) or on a command (the same,
/// or `always`).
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

    const EDIT: Act = Act::Change(Stakes::Ordinary);
    const RISKY_EDIT: Act = Act::Change(Stakes::Risky);
    const COMMAND: Act = Act::Command(Stakes::Ordinary);
    const RISKY_COMMAND: Act = Act::Command(Stakes::Risky);
    const GRAVE_COMMAND: Act = Act::Command(Stakes::Grave);

    /// Nothing to show.
    fn nothing() {}

    fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
        future.poll(&mut Context::from_waker(Waker::noop()))
    }

    /// The answer of a thread of the user's.
    fn answer(approvals: &Approvals, mode: Mode) -> Consent<'_> {
        approvals.start("thread", mode);
        Consent::new(approvals, "thread", "thread", mode)
    }

    #[test]
    fn the_answer_goes_on_with_the_users_decision() {
        let approvals = Approvals::default();
        for decision in [Decision::Accept, Decision::Reject] {
            let consent = answer(&approvals, Mode::Manual);
            let shown = Cell::new(0);
            let mut waiting = pin!(consent.decide("step", EDIT, || shown.set(shown.get() + 1)));
            assert!(poll_once(waiting.as_mut()).is_pending());
            assert_eq!((shown.get(), approvals.len()), (1, 1), "shown, then waiting");
            assert!(!approvals.decide("other thread", "step", decision));
            assert!(approvals.decide("thread", "step", decision));
            assert_eq!(poll_once(waiting.as_mut()), Poll::Ready(decision));
            assert_eq!(approvals.len(), 0);
            assert!(!approvals.decide("thread", "step", decision), "decided once only");
        }
        assert!(Decision::Accept.accepts() && Decision::AcceptAll.accepts() && !Decision::Reject.accepts());
        assert!(Decision::Always.accepts());
    }

    #[test]
    fn accept_all_covers_the_changes_of_the_same_answer_only() {
        let approvals = Approvals::default();
        let consent = answer(&approvals, Mode::Manual);
        {
            let mut first = pin!(consent.decide("s1", EDIT, nothing));
            assert!(poll_once(first.as_mut()).is_pending());
            assert!(approvals.decide("thread", "s1", Decision::AcceptAll));
            assert_eq!(poll_once(first.as_mut()), Poll::Ready(Decision::AcceptAll));
        }
        {
            let shown = Cell::new(false);
            let mut second = pin!(consent.decide("s2", RISKY_EDIT, || shown.set(true)));
            assert_eq!(poll_once(second.as_mut()), Poll::Ready(Decision::Accept));
            assert!(!shown.get(), "not asked again");
        }
        {
            let mut command = pin!(consent.decide("s3", COMMAND, nothing));
            assert!(poll_once(command.as_mut()).is_pending(), "a yes to changes is not a yes to commands");
        }

        // The next answer asks again.
        let next = answer(&approvals, Mode::Manual);
        let mut third = pin!(next.decide("s1", EDIT, nothing));
        assert!(poll_once(third.as_mut()).is_pending());
    }

    #[test]
    fn the_mode_says_what_waits() {
        let approvals = Approvals::default();
        for (mode, [edit, risky_edit, command, risky_command]) in [
            (Mode::Manual, [true, true, true, true]),
            (Mode::AcceptEdits, [false, false, true, true]),
            (Mode::Auto, [false, true, false, true]),
            (Mode::FullAccess, [false, false, false, false]),
            (Mode::Plan, [true, true, true, true]),
        ] {
            for (act, waits) in [
                (EDIT, edit),
                (RISKY_EDIT, risky_edit),
                (COMMAND, command),
                (RISKY_COMMAND, risky_command),
                // What can't be undone is asked about in every mode.
                (GRAVE_COMMAND, true),
            ] {
                let consent = answer(&approvals, mode);
                let shown = Cell::new(false);
                let now = poll_once(pin!(consent.decide("step", act, || shown.set(true))));
                assert_eq!((now.is_pending(), shown.get()), (waits, waits), "{mode:?}, {act:?}");
            }
        }
    }

    #[test]
    fn running_everything_holds_for_the_answer_and_its_sub_agents() {
        let approvals = Approvals::default();
        let consent = answer(&approvals, Mode::Manual);
        let sub_agent = Consent::new(&approvals, "sub-agent", "thread", Mode::Manual);
        {
            let mut first = pin!(consent.decide("s1", COMMAND, nothing));
            let mut other = pin!(sub_agent.decide("s1", RISKY_COMMAND, nothing));
            assert!(poll_once(first.as_mut()).is_pending() && poll_once(other.as_mut()).is_pending());
            assert!(approvals.decide("thread", "s1", Decision::AcceptAll));
            assert_eq!(poll_once(first.as_mut()), Poll::Ready(Decision::AcceptAll));
            assert_eq!(poll_once(other.as_mut()), Poll::Ready(Decision::Accept), "the one that waited goes too");
        }
        assert_eq!(poll_once(pin!(sub_agent.decide("s2", COMMAND, nothing))), Poll::Ready(Decision::Accept));
        assert!(poll_once(pin!(sub_agent.decide("s3", GRAVE_COMMAND, nothing))).is_pending());
        {
            let mut edit = pin!(sub_agent.decide("s4", EDIT, nothing));
            assert!(poll_once(edit.as_mut()).is_pending(), "changes are another matter");
            assert!(approvals.decide("sub-agent", "s4", Decision::AcceptAll));
            assert_eq!(poll_once(edit.as_mut()), Poll::Ready(Decision::AcceptAll));
        }
        assert_eq!(poll_once(pin!(consent.decide("s5", RISKY_EDIT, nothing))), Poll::Ready(Decision::Accept));
        // The user's next answer asks again.
        let next = answer(&approvals, Mode::Manual);
        assert!(poll_once(pin!(next.decide("s1", COMMAND, nothing))).is_pending());
    }

    #[test]
    fn a_mode_changed_during_the_answer_counts_at_once() {
        let approvals = Approvals::default();
        let consent = answer(&approvals, Mode::Manual);
        let sub_agent = Consent::new(&approvals, "sub-agent", "thread", Mode::Manual);
        let elsewhere = Consent::new(&approvals, "other", "other", Mode::Manual);
        {
            let mut ordinary = pin!(consent.decide("s1", COMMAND, nothing));
            let mut risky = pin!(sub_agent.decide("s1", RISKY_COMMAND, nothing));
            let mut other = pin!(elsewhere.decide("s1", COMMAND, nothing));
            for waiting in [ordinary.as_mut(), risky.as_mut(), other.as_mut()] {
                assert!(poll_once(waiting).is_pending());
            }
            approvals.change_mode("thread", Mode::Auto);
            assert_eq!(poll_once(ordinary.as_mut()), Poll::Ready(Decision::Accept));
            assert!(poll_once(risky.as_mut()).is_pending(), "Auto still asks about this one");
            approvals.change_mode("thread", Mode::FullAccess);
            assert_eq!(poll_once(risky.as_mut()), Poll::Ready(Decision::Accept));
            assert!(poll_once(other.as_mut()).is_pending(), "another thread's answer");
        }
        assert_eq!(sub_agent.mode(), Mode::FullAccess);
        approvals.change_mode("thread", Mode::Manual);
        assert!(poll_once(pin!(sub_agent.decide("s2", COMMAND, nothing))).is_pending(), "and back");
        // Over: the mode it started with is all that is left.
        approvals.end("thread");
        approvals.change_mode("thread", Mode::FullAccess);
        assert_eq!((approvals.mode("thread"), sub_agent.mode()), (None, Mode::Manual));
    }

    #[test]
    fn stopping_while_waiting_ends_the_wait_and_forgets_it() {
        let approvals = Approvals::default();
        let cancel = Notify::new();
        let consent = answer(&approvals, Mode::Manual);
        let shown = Cell::new(false);
        // As the runner does: the answer races Stop.
        let stopped = tauri::async_runtime::block_on(async {
            let work = consent.decide("step", EDIT, || {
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
        let consent = answer(&approvals, Mode::Manual);
        let mut waiting = pin!(consent.decide("step", EDIT, nothing));
        assert!(poll_once(waiting.as_mut()).is_pending());
        approvals.lock().waiting.clear();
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
