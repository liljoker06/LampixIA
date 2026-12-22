import { CircleDashed } from "lucide-react";
import { useEffect } from "react";
import { type Translator, useT } from "../i18n";
import { siteOf } from "../lib/format";
import { idleKey } from "../lib/lineage";
import { threadTitle, useApp } from "../lib/store";
import type { Message, ThreadSummary, ToolStep } from "../lib/types";
import { documentLabel } from "./DocumentSteps";
import { Elapsed, StatusIcon, cx } from "./ui";

type T = Translator["t"];

/**
 * An agent on two lines: its state, its title and for how long, then what it is doing right now.
 * On the agents map, and in the answer that started it. `ended`: what to say instead of the time
 * spent, once it is over.
 */
export function AgentLine({ agent, needsUser, ended }: { agent: ThreadSummary; needsUser: boolean; ended: string }) {
  const { t } = useT();
  const answer = useApp((s) => s.details[agent.id]?.messages.at(-1));
  const idle = useApp((s) => idleKey(s.threads, agent));
  const peek = useApp((s) => s.peek);
  const working = agent.status === "working";

  // The progress of a thread is only followed once it was read.
  useEffect(() => {
    if (working) void peek(agent.id);
  }, [agent.id, working, peek]);

  const started = answer?.role === "assistant" && answer.durationMs === undefined ? answer.createdAt : agent.updatedAt;
  return (
    <>
      <span className="flex items-center gap-1.5">
        {idle ? (
          <CircleDashed size={12} className="shrink-0 text-faint" aria-hidden />
        ) : (
          <Dot agent={agent} needsUser={needsUser} />
        )}
        <span className={cx("min-w-0 flex-1 truncate text-[12px]", working ? "font-medium text-text" : "text-muted")}>
          {threadTitle(agent.title, t)}
        </span>
        {!idle && (
          <span className="shrink-0 text-[10.5px] text-muted tabular-nums">
            {working ? <Elapsed since={started} /> : ended}
          </span>
        )}
      </span>
      <span className={cx("block truncate pl-[18px] text-[11px]", needsUser ? "text-accent" : "text-muted")}>
        {idle ? t(idle) : needsUser && !agent.waiting ? t("agents.subNeedsYou") : activity(agent, answer, t)}
      </span>
    </>
  );
}

/** At work: a beating dot; waiting for the user: a steady one with a halo; else how it ended. */
function Dot({ agent, needsUser }: { agent: ThreadSummary; needsUser: boolean }) {
  const { t } = useT();
  if (agent.status !== "working") return <StatusIcon status={agent.status} size={12} />;
  return (
    <span
      role="img"
      aria-label={t(needsUser ? "files.needsYou" : "chat.statusWorking")}
      className="relative flex size-3 shrink-0 items-center justify-center"
    >
      <span className={cx("absolute size-3 rounded-full bg-accent/30", !needsUser && "animate-ping")} />
      <span className="size-1.5 rounded-full bg-accent" />
    </span>
  );
}

/** What an agent that has started is doing, in a few words. */
export function activity(agent: ThreadSummary, answer: Message | undefined, t: T): string {
  if (agent.status === "done") return t("agents.finished");
  if (agent.status === "error") return t("agents.failed");
  if (agent.status === "stopped") return t("agents.stopped");
  if (agent.compacting) return t("compact.running");
  if (agent.waiting) {
    const step = answer?.steps?.find((s) => s.status === "waiting");
    return step ? stepLabel(step, t) : t("files.waitingDecision");
  }
  if (answer?.role !== "assistant" || answer.durationMs !== undefined) return t("agents.waitingModel");
  const running = answer.steps?.find((s) => s.status === "running");
  if (running) return stepLabel(running, t);
  // Each round ends with a blank line: the model is then thinking about the next step.
  if (answer.content && !answer.content.endsWith("\n\n")) return t("agents.writing");
  return t(answer.reasoning || answer.steps?.length ? "agents.thinking" : "agents.waitingModel");
}

/** A step in a few words, as it runs or once it is over. */
export function stepLabel(step: ToolStep, t: T): string {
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
    case "read_document":
      return failed ? t("pdf.failed") : documentLabel(step, t);
    case "edit_file":
    case "write_file": {
      if (step.status === "waiting") return t("agents.decides", { path });
      if (step.status === "rejected") return t("files.rejected", { path });
      const created = step.diff?.startsWith("--- /dev/null");
      const made = created ? "files.created" : step.tool === "write_file" ? "files.wrote" : "files.edited";
      return pick(() => t("files.preparing", { path }), () => t(made, { path }), () => t("files.changeFailed", { path }));
    }
    case "run_command": {
      const command = step.input;
      if (step.status === "waiting") return t("commands.asks", { command });
      if (step.status === "rejected") return t("commands.rejected", { command });
      return pick(
        () => t("commands.running", { command }),
        () => t(step.command?.job ? "commands.sent" : "commands.ran", { command }),
        () => t("commands.failed", { command }),
      );
    }
    case "read_output": {
      const command = step.input;
      return pick(
        () => t("commands.reading", { command }),
        () => t("commands.read", { command }),
        () => t("commands.readFailed"),
      );
    }
    case "stop_command": {
      const command = step.input;
      return pick(
        () => t("commands.stopping", { command }),
        () => t("commands.stopped", { command }),
        () => t("commands.stopFailed"),
      );
    }
    case "run_agents": {
      const titles = step.input;
      return pick(
        () => t("agents.delegating", { titles }),
        () => t("agents.delegated", { titles }),
        () => t("agents.startFailed"),
      );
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
