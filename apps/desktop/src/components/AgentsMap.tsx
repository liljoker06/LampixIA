import { ArrowRight, Check, CircleAlert, FolderGit2, Network, Square, SquareDashed, X } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { type Translator, useT } from "../i18n";
import { type Branch, agentsOf, branchesOf, useAgents } from "../lib/agents";
import { api } from "../lib/api";
import { ago, duration } from "../lib/format";
import { threadTitle, useApp } from "../lib/store";
import type { Message, ThreadSummary, ToolStep } from "../lib/types";
import { Button } from "./controls";
import { ModelIcon, Section } from "./panel";
import { ProjectBadge, StatusIcon, cx, useNow } from "./ui";

type T = Translator["t"];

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

/** Every conversation where a model works, under its project, with what it is doing right now. */
export function AgentsMap() {
  const { t, tn } = useT();
  const threads = useApp((s) => s.threads);
  const projects = useApp((s) => s.projects);
  const now = useNow(1000);

  const agents = agentsOf(threads, now);
  const waiting = agents.filter((agent) => agent.waiting).length;
  const working = agents.filter((agent) => agent.status === "working").length - waiting;
  const resting = agents.length - waiting - working;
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
    <Section title={summary.join(" · ")}>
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
          <Agent key={agent.id} agent={agent} now={now} last={i === agents.length - 1} />
        ))}
      </ul>
    </div>
  );
}

/** One agent: its thread and what it is doing; its details open under it. */
function Agent({ agent, now, last }: { agent: ThreadSummary; now: number; last: boolean }) {
  const { t } = useT();
  const open = useAgents((s) => s.open === agent.id);
  const toggle = useAgents((s) => s.toggle);
  const current = useApp((s) => s.selectedId === agent.id);
  const answer = useApp((s) => s.details[agent.id]?.messages.at(-1));
  const peek = useApp((s) => s.peek);
  const working = agent.status === "working";

  // The progress of a thread is only followed once it was read.
  useEffect(() => {
    if (working || open) void peek(agent.id);
  }, [agent.id, working, open, peek]);

  const title = threadTitle(agent.title, t);
  const started = answer?.role === "assistant" && answer.durationMs === undefined ? answer.createdAt : agent.updatedAt;
  return (
    <li className="relative pl-[30px]">
      {/* The branch: down from the project, then across to the agent. */}
      <span aria-hidden className={cx("absolute top-0 left-[15px] w-px bg-line-strong", last ? "h-[15px]" : "h-full")} />
      <span
        aria-hidden
        className={cx("absolute top-[15px] left-[15px] h-px w-2.5", working ? "animate-pulse bg-accent" : "bg-line-strong")}
      />
      <button
        type="button"
        aria-expanded={open}
        title={`${title}\n${t("agents.details")}`}
        onClick={() => toggle(agent.id)}
        className={cx("block w-full rounded-md px-1.5 py-1 text-left hover:bg-hover", (open || current) && "bg-hover")}
      >
        <span className="flex items-center gap-1.5">
          <Dot agent={agent} />
          <span className={cx("min-w-0 flex-1 truncate text-[12px]", working ? "font-medium text-text" : "text-muted")}>{title}</span>
          <span className="shrink-0 text-[10.5px] text-muted tabular-nums">
            {working ? duration(Math.floor(Math.max(0, now - started) / 1000) * 1000) : ago(agent.updatedAt, now)}
          </span>
        </span>
        <span className={cx("block truncate pl-[18px] text-[11px]", agent.waiting ? "text-accent" : "text-muted")}>
          {activity(agent, answer, t)}
        </span>
      </button>
      {open && <Details agent={agent} current={current} />}
    </li>
  );
}

/** At work: a beating dot; waiting for the user: a steady one with a halo; else how it ended. */
function Dot({ agent }: { agent: ThreadSummary }) {
  const { t } = useT();
  if (agent.status !== "working") return <StatusIcon status={agent.status} size={12} />;
  return (
    <span
      role="img"
      aria-label={t(agent.waiting ? "files.needsYou" : "chat.statusWorking")}
      className="relative flex size-3 shrink-0 items-center justify-center"
    >
      <span className={cx("absolute size-3 rounded-full bg-accent/30", !agent.waiting && "animate-ping")} />
      <span className="size-1.5 rounded-full bg-accent" />
    </span>
  );
}

/** What an agent is doing, in a few words. */
function activity(agent: ThreadSummary, answer: Message | undefined, t: T): string {
  if (agent.status === "done") return t("agents.finished");
  if (agent.status === "error") return t("agents.failed");
  if (agent.status === "stopped") return t("agents.stopped");
  if (agent.compacting) return t("compact.running");
  if (agent.waiting) {
    const step = answer?.steps?.find((s) => s.status === "waiting");
    return step ? t("agents.decides", { path: step.input }) : t("files.waitingDecision");
  }
  if (answer?.role !== "assistant" || answer.durationMs !== undefined) return t("agents.waitingModel");
  const running = answer.steps?.find((s) => s.status === "running");
  if (running) return stepLabel(running, t);
  // Each round ends with a blank line: the model is then thinking about the next step.
  if (answer.content && !answer.content.endsWith("\n\n")) return t("agents.writing");
  return t(answer.reasoning || answer.steps?.length ? "agents.thinking" : "agents.waitingModel");
}

/** A step in a few words, as it runs or once it is over. */
function stepLabel(step: ToolStep, t: T): string {
  const running = step.status === "running";
  const failed = step.status === "failed";
  const pick = (going: () => string, done: () => string, wrong: () => string) => (running ? going : failed ? wrong : done)();
  const path = step.input || t("files.rootFolder");
  switch (step.tool) {
    case "list_files":
      return pick(() => t("files.listing", { path }), () => t("files.listed", { path }), () => t("files.listFailed", { path }));
    case "search_files": {
      const pattern = step.input;
      return pick(
        () => t("files.searching", { pattern }),
        () => t("files.searched", { pattern }),
        () => t("files.searchFailed", { pattern }),
      );
    }
    case "read_file":
      return pick(() => t("files.reading", { path }), () => t("files.read", { path }), () => t("files.readFailed", { path }));
    case "edit_file":
    case "write_file": {
      if (step.status === "waiting") return t("agents.decides", { path });
      if (step.status === "rejected") return t("files.rejected", { path });
      const created = step.diff?.startsWith("--- /dev/null");
      const made = created ? "files.created" : step.tool === "write_file" ? "files.wrote" : "files.edited";
      return pick(() => t("files.preparing", { path }), () => t(made, { path }), () => t("files.changeFailed", { path }));
    }
    case "web_search": {
      const query = step.input;
      return pick(() => t("web.searching", { query }), () => t("web.searched", { query }), () => t("web.searchFailed", { query }));
    }
    case "fetch_url": {
      const site = siteOf(step.input);
      const title = step.sources?.[0]?.title || site;
      return pick(() => t("web.reading", { site }), () => t("web.read", { title }), () => t("web.readFailed", { site }));
    }
    case "software_versions": {
      const product = step.input;
      return pick(
        () => t("versions.checking", { product }),
        () => t("versions.checked", { product }),
        () => t("versions.failed", { product }),
      );
    }
    default:
      return t("agents.usesTool", { tool: step.tool });
  }
}

function siteOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./i, "") || url;
  } catch {
    return url;
  }
}

/** Which thread it is, what was asked, the latest steps and words, and the way in. */
function Details({ agent, current }: { agent: ThreadSummary; current: boolean }) {
  const { t, tn } = useT();
  const messages = useApp((s) => s.details[agent.id]?.messages);
  const select = useApp((s) => s.select);
  const notify = useApp((s) => s.notify);
  const answer = messages?.at(-1);
  const asked = messages?.filter((m) => m.role === "user").at(-1)?.content;
  const steps = answer?.steps ?? [];
  const shown = steps.slice(-SHOWN_STEPS);
  const earlier = steps.length - shown.length;
  const words = answer?.role === "assistant" ? lastWords(answer.content) : "";
  const working = agent.status === "working";

  return (
    // Padding, not margins: the branch at the left has no gap.
    <div className="pt-1 pb-1.5">
      <div className="space-y-2 rounded-lg border border-line bg-bg/60 p-2 text-[11.5px]">
        <div className="space-y-1 text-muted">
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
          <Part label={t("agents.asked")}>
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

        <div className="flex flex-wrap gap-1.5 pt-0.5">
          <Button
            variant={agent.waiting && !current ? "primary" : "secondary"}
            icon={<ArrowRight size={12} />}
            disabled={current}
            onClick={() => void select(agent.id)}
          >
            {t(current ? "agents.opened" : agent.waiting ? "agents.decide" : "agents.open")}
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
