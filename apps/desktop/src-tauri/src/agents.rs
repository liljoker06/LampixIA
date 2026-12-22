//! Runs the sub-agents an answer asks for (`run_agents`).
//!
//! A sub-agent is a thread of its own, with the task as its only message: it answers through
//! the same runner as the others, with the same model, tools and mode, and asks the user in
//! the same way: they decide in its conversation, or in the one it works for. The answer that started it waits for its report. Stopping that answer stops
//! its sub-agents.

use std::{collections::VecDeque, fmt::Write as _, future::poll_fn, pin::Pin, task::Poll};

use djinio_core::{AgentRef, Mode, ModelRef, StepStatus, Thread, ThreadParent, ThreadStatus, ToolStep};
use djinio_inference::ToolCall;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;

use crate::{
    commands::{self, Launch},
    events::{self, ThreadEvent},
    modes::Asked,
    runner::Run,
    state::AppState,
    tools::{
        self,
        agents::{MAX_AGENTS, Task, tasks},
    },
};

/// Tokens of context one sub-agent needs to work at ease. Servers share theirs between the
/// conversations they answer at the same time.
const ROOM: u32 = 16_384;

/// How a sub-agent ended, for the answer that started it.
#[derive(Debug)]
pub struct Report {
    pub status: ThreadStatus,
    /// Its last message.
    pub text: String,
    pub error: Option<String>,
}

/// Runs the sub-agents of a call, completes its step and returns their reports for the
/// model, in `budget` bytes. `show` gets the step once the sub-agents exist.
pub async fn run(
    app: &AppHandle,
    parent: &Run,
    call: &ToolCall,
    step: &mut ToolStep,
    window: Option<u32>,
    budget: usize,
    show: impl FnOnce(&ToolStep),
) -> String {
    let tasks = match tasks(call) {
        Ok(tasks) => tasks,
        Err(error) => return tools::failed(step, error),
    };
    let threads = match create(app, parent, &step.id, &tasks) {
        Ok(threads) => threads,
        Err(error) => return tools::failed(step, error.to_string()),
    };
    step.agents = threads.iter().map(|t| AgentRef { thread_id: t.id.clone(), title: t.title.clone() }).collect();
    step.input = step.agents.iter().map(|agent| agent.title.as_str()).collect::<Vec<_>>().join(" · ");
    show(step);

    let reports = run_all(app, parent, &step.agents, tasks, at_once(window)).await;
    let mut errors = reports.iter().filter_map(|report| report.error.clone());
    if reports.iter().all(|report| report.status == ThreadStatus::Error) {
        step.status = StepStatus::Failed;
        step.error = errors.next();
    } else {
        step.status = StepStatus::Done;
    }
    write_up(&step.agents, &reports, budget)
}

/// The threads of the sub-agents, all created before the first one starts: the user sees
/// what is coming.
fn create(app: &AppHandle, parent: &Run, step_id: &str, tasks: &[Task]) -> anyhow::Result<Vec<Thread>> {
    let state = app.state::<AppState>();
    let link = ThreadParent {
        thread_id: parent.thread_id.clone(),
        message_id: parent.message_id.clone(),
        step_id: step_id.to_owned(),
    };
    let threads = {
        let mut store = state.store();
        let model = Some(model(parent));
        let threads: Vec<_> = tasks
            .iter()
            .map(|task| store.create_sub_agent(link.clone(), model.clone(), task.title.as_deref(), &task.task))
            .collect::<Result<_, _>>()?;
        store.save()?;
        threads
    };
    for thread in &threads {
        events::emit(app, ThreadEvent::Updated { thread: thread.summary() });
    }
    Ok(threads)
}

fn model(parent: &Run) -> ModelRef {
    ModelRef { endpoint_id: parent.endpoint.id.clone(), model: parent.model.clone() }
}

/// How many sub-agents may work at the same time.
fn at_once(window: Option<u32>) -> usize {
    window.map_or(2, |window| (window / ROOM).clamp(1, MAX_AGENTS as u32) as usize)
}

/// Stops the sub-agents still at work when the answer that waits for them ends.
struct StopOnDrop<'a> {
    app: &'a AppHandle,
    agents: &'a [AgentRef],
}

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        let state = self.app.state::<AppState>();
        let runs = state.runs();
        for cancel in self.agents.iter().filter_map(|agent| runs.get(&agent.thread_id)) {
            cancel.notify_one();
        }
    }
}

async fn run_all(app: &AppHandle, parent: &Run, agents: &[AgentRef], tasks: Vec<Task>, at_once: usize) -> Vec<Report> {
    let _stop = StopOnDrop { app, agents };
    let mut reports: Vec<Option<Report>> = agents.iter().map(|_| None).collect();
    let mut queue: VecDeque<_> = agents.iter().zip(tasks).enumerate().collect();
    let mut working: Vec<(usize, oneshot::Receiver<Report>)> = Vec::new();
    loop {
        while working.len() < at_once
            && let Some((at, (agent, task))) = queue.pop_front()
        {
            let (sender, report) = oneshot::channel();
            // As the user has it now. A plan stays one: they agreed to nothing else yet.
            let now = app.state::<AppState>().approvals.mode(&parent.root).filter(|_| parent.mode != Mode::Plan);
            let mode = now.unwrap_or(parent.mode);
            let launch = Launch {
                thread_id: agent.thread_id.clone(),
                content: task.task,
                attachments: Vec::new(),
                documents: Vec::new(),
                model: model(parent),
                asked: Asked { web: parent.tools.web, files: parent.tools.files, agents: false, mode },
                effort: parent.effort,
                auto_compact: parent.auto_compact,
                ended: Vec::new(),
                report: Some(sender),
            };
            // Not on another thread: were this answer stopped meanwhile, the sub-agent would
            // start with nobody left to stop it.
            match commands::launch(app, launch) {
                Ok(_) => working.push((at, report)),
                Err(error) => reports[at] = Some(broken(error.to_string())),
            }
        }
        if working.is_empty() {
            break;
        }
        let (index, report) = first(&mut working).await;
        let (at, _) = working.swap_remove(index);
        reports[at] = Some(report);
    }
    reports.into_iter().map(|report| report.unwrap_or_else(|| broken("not started".into()))).collect()
}

/// The first of these sub-agents to end, with its report.
async fn first(working: &mut [(usize, oneshot::Receiver<Report>)]) -> (usize, Report) {
    poll_fn(|cx| {
        for (index, (_, report)) in working.iter_mut().enumerate() {
            if let Poll::Ready(report) = Pin::new(report).poll(cx) {
                // Gone without a word: its thread was deleted.
                let report = report.unwrap_or_else(|_| broken("this sub-agent was deleted".into()));
                return Poll::Ready((index, report));
            }
        }
        Poll::Pending
    })
    .await
}

fn broken(error: String) -> Report {
    Report { status: ThreadStatus::Error, text: String::new(), error: Some(error) }
}

/// The reports as the model reads them, each one with its share of the room.
fn write_up(agents: &[AgentRef], reports: &[Report], budget: usize) -> String {
    let share = budget / agents.len().max(1);
    let mut text = String::new();
    for (number, (agent, report)) in agents.iter().zip(reports).enumerate() {
        let state = match (&report.error, report.status) {
            (Some(error), _) => format!("failed: {error}"),
            (None, ThreadStatus::Stopped) => "stopped by the user before the end".into(),
            _ => "done".into(),
        };
        let _ = writeln!(text, "## Sub-agent {}: {} ({state})", number + 1, agent.title);
        let said = report.text.trim();
        let _ = match said.char_indices().map(|(at, _)| at).take_while(|at| *at <= share).last() {
            None => writeln!(text, "(no report)\n"),
            Some(_) if said.len() <= share => writeln!(text, "{said}\n"),
            Some(end) => writeln!(text, "{}…\n(cut: the whole report is in its conversation)\n", &said[..end]),
        };
    }
    text.push_str("The user does not see these reports: tell them what matters in your answer.");
    text
}

#[cfg(test)]
mod tests {
    use std::{pin::pin, task::{Context, Waker}};

    use super::*;

    fn report(status: ThreadStatus, text: &str, error: Option<&str>) -> Report {
        Report { status, text: text.into(), error: error.map(str::to_owned) }
    }

    #[test]
    fn a_small_context_makes_them_take_turns() {
        assert_eq!(at_once(Some(4_096)), 1);
        assert_eq!(at_once(Some(32_768)), 2);
        assert_eq!(at_once(Some(262_144)), MAX_AGENTS);
        assert_eq!(at_once(None), 2);
    }

    #[test]
    fn the_model_reads_every_report_with_how_it_ended() {
        let agent = |title: &str| AgentRef { thread_id: title.into(), title: title.into() };
        let agents = [agent("Auth"), agent("Database"), agent("Pages"), agent("Tests")];
        let reports = [
            report(ThreadStatus::Done, " auth.rs checks the token. ", None),
            report(ThreadStatus::Error, "", Some("no model")),
            report(ThreadStatus::Stopped, "é".repeat(5_000).as_str(), None),
            report(ThreadStatus::Done, "", None),
        ];
        let text = write_up(&agents, &reports, 4_000);
        assert!(text.starts_with("## Sub-agent 1: Auth (done)\nauth.rs checks the token.\n"), "{text}");
        assert!(text.contains("## Sub-agent 2: Database (failed: no model)\n(no report)"), "{text}");
        assert!(text.contains("Pages (stopped by the user before the end)\néé") && text.contains("(cut:"), "{text}");
        assert!(text.contains("## Sub-agent 4: Tests (done)\n(no report)"), "{text}");
        assert!(text.len() < 2_000, "{}", text.len());
    }

    #[test]
    fn the_first_to_end_is_taken_whatever_its_place() {
        let (first_sender, one) = oneshot::channel();
        let (second_sender, two) = oneshot::channel();
        let mut working = vec![(0, one), (1, two)];
        let mut cx = Context::from_waker(Waker::noop());
        assert!(pin!(first(&mut working)).poll(&mut cx).is_pending());
        second_sender.send(report(ThreadStatus::Done, "b", None)).unwrap();
        let Poll::Ready((index, ended)) = pin!(first(&mut working)).poll(&mut cx) else { panic!("it ended") };
        assert_eq!((index, ended.text.as_str()), (1, "b"));
        working.swap_remove(index);
        drop(first_sender);
        let Poll::Ready((index, ended)) = pin!(first(&mut working)).poll(&mut cx) else { panic!("it is gone") };
        assert_eq!((index, ended.status), (0, ThreadStatus::Error));
    }
}
