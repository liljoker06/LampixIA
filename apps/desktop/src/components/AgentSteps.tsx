import { ChevronRight, Network } from "lucide-react";
import { type Translator, useT } from "../i18n";
import { duration } from "../lib/format";
import { needingUser } from "../lib/lineage";
import { useApp } from "../lib/store";
import type { AgentRef, ToolStep } from "../lib/types";
import { AgentDecision } from "./AgentDecision";
import { AgentLine } from "./AgentLine";
import { Failure, Line, Reason, type Shown, Spinning } from "./steps";
import { cx } from "./ui";

export const isAgentTool = (tool: string) => tool === "run_agents";

/** The part of the steps' summary line about sub-agents: "3 sub-agents". */
export function agentSummary(steps: ToolStep[], tn: Translator["tn"]): string[] {
  const count = steps.filter((s) => isAgentTool(s.tool)).reduce((n, s) => n + (s.agents?.length ?? 0), 0);
  return count > 0 ? [tn("agents.subs", count)] : [];
}

/** The sub-agents a step started: what each one is doing, what it asks, one click away from its thread. */
export function AgentStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t, tn } = useT();
  const agents = step.agents ?? [];
  const running = shown === "running";
  const needsUser = useApp((s) => {
    const needing = needingUser(s.threads);
    return agents.some((agent) => needing.has(agent.threadId));
  });

  if (agents.length === 0) {
    if (running) return <Line icon={<Spinning />}>{t("agents.starting")}</Line>;
    return <Failure step={step} shown={shown} label={t("agents.startFailed")} />;
  }
  return (
    <li
      className={cx(
        "my-1 rounded-lg border p-2.5",
        needsUser ? "border-accent/30 bg-accent/[0.04]" : "border-line bg-panel",
      )}
    >
      <p className="flex items-center gap-1.5 text-[12.5px] text-text">
        <Network size={13} className={cx("shrink-0", running ? "text-accent" : "text-faint")} />
        <span className="font-medium">{tn("agents.subs", agents.length)}</span>
      </p>
      {running && <p className="mt-0.5 pl-[19px] text-[11.5px] text-muted">{t("agents.teamHint")}</p>}
      {shown === "failed" && <Reason step={step} />}
      <ul className="mt-1.5 space-y-0.5">
        {agents.map((agent) => (
          <SubAgent key={agent.threadId} agent={agent} />
        ))}
      </ul>
    </li>
  );
}

/** One sub-agent, as its thread says; its title alone until that thread is known. */
function SubAgent({ agent }: { agent: AgentRef }) {
  const { t } = useT();
  const thread = useApp((s) => s.threads.find((thread) => thread.id === agent.threadId));
  const needsUser = useApp((s) => needingUser(s.threads).has(agent.threadId));
  const select = useApp((s) => s.select);

  if (!thread) return <li className="truncate py-1 pr-1.5 pl-6 text-[12px] text-muted">{agent.title}</li>;
  // How long it took, in whole seconds like the time it shows while it works.
  const took = Math.floor((thread.updatedAt - thread.createdAt) / 1000) * 1000;
  return (
    <li>
      <button
        type="button"
        title={t("agents.openThread")}
        onClick={() => void select(thread.id)}
        className={cx(
          "group flex w-full items-center gap-1.5 rounded-md px-1.5 py-1 text-left",
          needsUser ? "bg-accent/10 hover:bg-accent/15" : "hover:bg-hover",
        )}
      >
        <span className="min-w-0 flex-1">
          <AgentLine agent={thread} needsUser={needsUser} ended={duration(took)} />
        </span>
        {needsUser && <span className="shrink-0 px-1 text-[11px] font-medium text-accent">{t("files.needsYou")}</span>}
        <ChevronRight size={12} className="shrink-0 text-faint group-hover:text-text" />
      </button>
      {thread.waiting && <AgentDecision threadId={thread.id} />}
    </li>
  );
}
