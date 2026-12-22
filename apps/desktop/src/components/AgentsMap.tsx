import { ArrowRight, Check, CircleAlert, CornerDownRight, FolderGit2, Network, Square, SquareDashed, X } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { useT } from "../i18n";
import { type Agent, type Branch, agentsOf, branchesOf, finishedOf, threadsOf, useAgents } from "../lib/agents";
import { api } from "../lib/api";
import { ago } from "../lib/format";
import { parentOf } from "../lib/lineage";
import { threadTitle, useApp } from "../lib/store";
import type { ThreadSummary, ToolStep } from "../lib/types";
import { AgentDecision } from "./AgentDecision";
import { AgentLine, activity, stepLabel } from "./AgentLine";
import { hadProblem } from "./CommandSteps";
import { Button } from "./controls";
import { ModelIcon, Section } from "./panel";
import { IconButton, ProjectBadge, StatusIcon, cx, useNow } from "./ui";

/** Steps the details show: the latest ones. */
const SHOWN_STEPS = 5;

/** The two sides of the right panel, with how many agents are at work. */
export function PanelTabs() {
  const { t } = useT();
  const tab = useAgents((s) => s.tab);
  const setTab = useAgents((s) => s.setTab);
  const working = useApp((s) => s.threads.filter((thread) => thread.status === "working").length);
  const waiting = useApp((s) => s.threads.some((thread) => thread.waiting));

  const button = (value: "thread" | "agents", children: ReactNode) => (
    <button
      type="button"
      role="tab"
      aria-selected={tab === value}
      onClick={() => setTab(value)}
      className={cx(
        "flex h-6 min-w-0 flex-1 items-center justify-center gap-1.5 rounded-md px-2 text-[12px] transition-colors",
        tab === value ? "bg-elev text-text shadow-sm shadow-shade" : "text-muted hover:text-text",
      )}
    >
      {children}
    </button>
  );
  return (
    <div className="p-1.5">
      <div role="tablist" className="flex rounded-lg border border-line bg-bg/60 p-0.5">
        {button("thread", <span className="truncate">{t("agents.thread")}</span>)}
        {button(
          "agents",
          <>
            <span className="truncate">{t("agents.title")}</span>
            {working > 0 && (
              <span
                className={cx(
                  "flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-medium tabular-nums",
                  waiting ? "animate-pulse bg-accent text-on-accent" : "bg-accent/20 text-accent",
                )}
              >
                {working}
              </span>
            )}
          </>,
        )}
      </div>
    </div>
  );
}

/** Every conversation where a model works, under its project and with its sub-agents: what each does right now. */
export function AgentsMap() {
  const { t, tn } = useT();
  const threads = useApp((s) => s.threads);
  const projects = useApp((s) => s.projects);
  const now = useNow(1000);

  const hidden = useAgents((s) => s.hidden);
  const dismiss = useAgents((s) => s.dismiss);
  const agents = agentsOf(threads, now, hidden);
  const finished = finishedOf(agents);
  const everyone = threadsOf(agents);
  const waiting = everyone.filter((thread) => thread.waiting).length;
  const working = everyone.filter((thread) => thread.status === "working").length - waiting;
  const resting = everyone.filter((thread) => thread.status !== "working" && thread.status !== "idle").length;
  const summary = [
    waiting > 0 && tn("agents.waiting", waiting),
    working > 0 && tn("agents.working", working),
    resting > 0 && tn("agents.resting", resting),
  ].filter(Boolean);

  if (agents.length === 0) {
    return (
      <Section>
        <div className="px-2 py-3 text-center">
          <Network size={18} className="mx-auto text-faint" />
          <p className="mt-2 text-[12px] text-text">{t("agents.none")}</p>
          <p className="mt-1 text-[11.5px] leading-relaxed text-muted">{t("agents.noneHint")}</p>
        </div>
      </Section>
    );
  }
  return (
    <Section
      title={summary.join(" · ")}
      action={
        finished.length > 0 && (
          <button
            type="button"
            title={t("agents.dismissAllHint")}
            onClick={() => dismiss(finished)}
            className="shrink-0 rounded px-1 underline-offset-2 hover:text-text hover:underline"
          >
            {t("agents.dismissAll")}
          </button>
        )
      }
    >
      <div className="space-y-2 pb-1">
        {branchesOf(agents, projects).map((branch) => (
          <ProjectBranch key={branch.project?.id ?? ""} branch={branch} now={now} />
        ))}
      </div>
    </Section>
  );
}

/** A project and the agents that hang from it. */
function ProjectBranch({ branch, now }: { branch: Branch; now: number }) {
  const { t } = useT();
  const { project, agents } = branch;
  return (
    <div>
      <div title={project?.path} className="flex h-6 items-center gap-2 px-2 text-[12px]">
        {project ? (
          <ProjectBadge name={project.name} />
        ) : (
          <span className="flex size-4 shrink-0 items-center justify-center text-muted">
            <SquareDashed size={13} />
          </span>
        )}
        <span className="truncate font-medium text-text">{project?.name ?? t("chat.noProject")}</span>
      </div>
      <ul>
        {agents.map((agent, i) => (
          <AgentBranch key={agent.thread.id} agent={agent} now={now} last={i === agents.length - 1} />
        ))}
      </ul>
    </div>
  );
}

/**
 * One agent: its thread and what it is doing, its details that open under it, then its own
 * sub-agents, one step further to the right.
 */
function AgentBranch({ agent, now, last, sub = false }: { agent: Agent; now: number; last: boolean; sub?: boolean }) {
  const { t } = useT();
  const { thread, needsUser, subAgents } = agent;
  const open = useAgents((s) => s.open === thread.id);
  const toggle = useAgents((s) => s.toggle);
  const dismiss = useAgents((s) => s.dismiss);
  const current = useApp((s) => s.selectedId === thread.id);
  const working = thread.status === "working";
  // Under the project's badge, or under the dot of the agent that started this one.
  const stem = sub ? "left-[12px]" : "left-[15px]";

  return (
    <li className={cx("relative", sub ? "pl-[22px]" : "pl-[30px]")}>
      {/* The branch: down from the project or the parent, then across to the agent. */}
      <span aria-hidden className={cx("absolute top-0 w-px bg-line-strong", stem, last ? "h-[15px]" : "h-full")} />
      <span
        aria-hidden
        className={cx(
          "absolute top-[15px] h-px w-2.5",
          stem,
          working ? "bg-accent" : "bg-line-strong",
          working && !needsUser && "animate-pulse",
        )}
      />
      <div className="group/agent relative">
        {/* From its dot down to its sub-agents, past its details. */}
        {subAgents.length > 0 && <span aria-hidden className="absolute top-[24px] bottom-0 left-[12px] w-px bg-line-strong" />}
        <button
          type="button"
          aria-expanded={open}
          title={`${threadTitle(thread.title, t)}\n${t("agents.details")}`}
          onClick={() => toggle(thread.id)}
          className={cx(
            "block w-full rounded-md px-1.5 py-1 text-left",
            needsUser ? "bg-accent/10 hover:bg-accent/15" : cx("hover:bg-hover", (open || current) && "bg-hover"),
          )}
        >
          <AgentLine agent={thread} needsUser={needsUser} ended={ago(thread.updatedAt, now)} />
        </button>
        {/* Sub-agents go with the agent that started them. */}
        {!sub && !working && !needsUser && (
          <IconButton
            title={t("agents.dismiss")}
            onClick={() => dismiss([thread])}
            className="absolute top-0.5 right-0.5 size-5 bg-elev opacity-0 group-hover/agent:opacity-100 focus-visible:opacity-100"
          >
            <X size={12} />
          </IconButton>
        )}
        {open && (
          <div className={subAgents.length > 0 ? "pl-[22px]" : undefined}>
            <Details agent={thread} current={current} />
          </div>
        )}
      </div>
      {subAgents.length > 0 && (
        <ul>
          {subAgents.map((child, i) => (
            <AgentBranch key={child.thread.id} agent={child} now={now} last={i === subAgents.length - 1} sub />
          ))}
        </ul>
      )}
    </li>
  );
}

/** Which thread it is, what was asked, the latest steps and words, and the way in. */
function Details({ agent, current }: { agent: ThreadSummary; current: boolean }) {
  const { t, tn } = useT();
  const messages = useApp((s) => s.details[agent.id]?.messages);
  const parent = useApp((s) => parentOf(s.threads, agent.id));
  const peek = useApp((s) => s.peek);
  const select = useApp((s) => s.select);
  const notify = useApp((s) => s.notify);
  const answer = messages?.at(-1);
  const question = messages?.filter((m) => m.role === "user" && !m.ended).at(-1);
  const asked = question?.content || question?.documents?.[0]?.name || (question?.attachments && t("attach.joined"));
  const steps = answer?.steps ?? [];
  const shown = steps.slice(-SHOWN_STEPS);
  const earlier = steps.length - shown.length;
  const words = answer?.role === "assistant" ? lastWords(answer.content) : "";
  const working = agent.status === "working";

  useEffect(() => {
    void peek(agent.id);
  }, [agent.id, peek]);

  return (
    // Padding, not margins: the branch at the left has no gap.
    <div className="pt-1 pb-1.5">
      <div className="space-y-2 rounded-lg border border-line bg-bg/60 p-2 text-[11.5px]">
        <div className="space-y-1 text-muted">
          {parent && (
            <p className="flex min-w-0 items-center gap-1.5">
              <CornerDownRight size={13} className="shrink-0" />
              <span className="truncate" title={threadTitle(parent.title, t)}>
                {t("agents.subOf", { title: threadTitle(parent.title, t) })}
              </span>
            </p>
          )}
          {agent.model && (
            <p className="flex min-w-0 items-center gap-1.5">
              <ModelIcon model={agent.model.model} />
              <span className="truncate" title={agent.model.model}>
                {agent.model.model}
              </span>
            </p>
          )}
          {agent.worktree && (
            <p className="flex min-w-0 items-center gap-1.5">
              <FolderGit2 size={13} className="shrink-0" />
              <span className="truncate" title={agent.worktree.branch}>
                {agent.worktree.branch}
              </span>
            </p>
          )}
        </div>

        {asked && (
          <Part label={t(agent.parent ? "agents.task" : "agents.asked")}>
            <p className="selectable line-clamp-3 break-words whitespace-pre-wrap text-text">{asked}</p>
          </Part>
        )}

        {(shown.length > 0 || working) && (
          <Part label={t(working ? "agents.doing" : "agents.did")}>
            <ol className="space-y-0.5">
              {earlier > 0 && <li className="pl-[17px] text-faint">{tn("agents.earlier", earlier)}</li>}
              {shown.map((step, i) => (
                <li key={`${i}:${step.id}`} title={stepLabel(step, t)} className="flex items-center gap-1.5">
                  <StepIcon step={step} />
                  <span
                    className={cx(
                      "truncate",
                      step.status === "running" || step.status === "waiting" ? "text-text" : "text-muted",
                    )}
                  >
                    {stepLabel(step, t)}
                  </span>
                </li>
              ))}
              {working && !shown.some((step) => step.status === "running" || step.status === "waiting") && (
                <li className="flex items-center gap-1.5 text-text">
                  <StatusIcon status="working" size={11} />
                  <span className="truncate">{activity(agent, answer, t)}</span>
                </li>
              )}
            </ol>
          </Part>
        )}

        {words && (
          <Part label={t("agents.says")}>
            <p className="selectable line-clamp-4 break-words text-muted">{words}</p>
          </Part>
        )}
        {answer?.error && <p className="selectable line-clamp-4 break-words text-red-300">{answer.error}</p>}

        {agent.waiting && !current && <AgentDecision threadId={agent.id} />}

        <div className="flex flex-wrap gap-1.5 pt-0.5">
          <Button
            icon={<ArrowRight size={12} />}
            disabled={current}
            onClick={() => void select(agent.id)}
          >
            {t(current ? "agents.opened" : "agents.open")}
          </Button>
          {working && (
            <Button
              variant="ghost"
              icon={<Square size={10} fill="currentColor" />}
              onClick={() => void api.stopThread(agent.id).catch(notify)}
            >
              {t("agents.stop")}
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

function Part({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div>
      <p className="mb-0.5 text-[10.5px] text-faint">{label}</p>
      {children}
    </div>
  );
}

function StepIcon({ step }: { step: ToolStep }) {
  switch (step.status) {
    case "running":
      return <StatusIcon status="working" size={11} />;
    case "waiting":
      return <span className="mx-[2.5px] size-1.5 shrink-0 rounded-full bg-accent" />;
    case "failed":
      return <CircleAlert size={11} className="shrink-0 text-red-300/75" />;
    case "rejected":
      return <X size={11} className="shrink-0 text-faint" />;
    default:
      if (hadProblem(step)) return <CircleAlert size={11} className="shrink-0 text-amber-300/90" />;
      return <Check size={11} className="shrink-0 text-faint" />;
  }
}

/** The end of an answer, on one line and without its Markdown signs. */
function lastWords(content: string): string {
  const MAX = 110; // about four lines of the panel
  const text = content
    .slice(-MAX * 4)
    .replace(/```\w*/g, " ")
    .replace(/[*_`#>|]+/g, "")
    .replace(/\s+/g, " ")
    .trim();
  if (text.length <= MAX) return text;
  const cut = text.slice(-MAX);
  return `…${cut.slice(cut.indexOf(" ") + 1)}`;
}
