import { CircleAlert, LoaderCircle } from "lucide-react";
import { type ReactNode, createContext, useContext, useEffect, useState } from "react";
import { useT } from "../i18n";
import { useApp } from "../lib/store";
import type { Decision, ToolStep } from "../lib/types";

// What the steps above an answer share, whatever their tool: their lines, and the user's decision.

/** How a step reads: a step still running, or waiting, in an answer that is over was cut short. */
export type Shown = "running" | "waiting" | "done" | "failed" | "rejected" | "stopped";

export function Line({
  icon,
  title,
  detail,
  children,
}: {
  icon: ReactNode;
  title?: string;
  detail?: string;
  children: ReactNode;
}) {
  return (
    <li title={title} className="flex min-w-0 items-center gap-1.5 text-[12px] text-muted">
      {icon}
      <span className="truncate">{children}</span>
      {detail && <span className="shrink-0 text-faint">· {detail}</span>}
    </li>
  );
}

/** A step that failed, with the backend's reason, or that the user stopped. */
export function Failure({ step, shown, label }: { step: ToolStep; shown: Shown; label: string }) {
  const { t } = useT();
  return (
    <li className="text-[12px]">
      <div title={step.input} className="flex min-w-0 items-center gap-1.5 text-red-300/75">
        <CircleAlert size={12} className="shrink-0" />
        <span className="truncate">{label}</span>
        {shown === "stopped" && <span className="shrink-0 text-faint">· {t("chat.stopped")}</span>}
      </div>
      <Reason step={step} />
    </li>
  );
}

/** Why a step failed, under its line. */
export function Reason({ step }: { step: ToolStep }) {
  if (!step.error) return null;
  return (
    <p className="selectable mt-0.5 pl-[18px] text-[11.5px] leading-relaxed break-words text-red-300/60">{step.error}</p>
  );
}

export function Spinning() {
  return <LoaderCircle size={12} className="shrink-0 animate-spin text-accent" />;
}

/** The buttons of a card that waits for the user: in a narrow panel, their text wraps. */
export const CARD_BUTTONS =
  "mt-2.5 flex flex-wrap items-center gap-1.5 [&>button]:h-auto [&>button]:min-h-7 [&>button]:max-w-full [&>button]:py-1 [&>button]:text-left [&>button>svg]:shrink-0";

/** How long a new card ignores clicks, in ms. */
const SETTLE_MS = 600;
/** When the user last decided: with several cards in sight, one that is decided on lets another take its place. */
let decidedAt = 0;

/** The thread whose steps are shown, when it isn't the open one: a sub-agent's. */
export const StepThread = createContext<string | null>(null);

/** The thread the steps shown belong to. */
export function useStepThread(): string | null {
  const selected = useApp((s) => s.selectedId);
  return useContext(StepThread) ?? selected;
}

/** The answers to a step that waits for the user: what each button of its card needs. */
export function useDecision(step: ToolStep) {
  const threadId = useStepThread();
  const [sent, setSent] = useState<Decision | null>(null);
  const [settled, setSettled] = useState(false);

  // The next card can take the place of the one just decided: the second click of a
  // double-click must not accept what the user hasn't seen.
  useEffect(() => {
    const timer = setTimeout(() => setSettled(true), SETTLE_MS);
    return () => clearTimeout(timer);
  }, []);

  async function decide(decision: Decision) {
    if (!threadId || sent || !settled || Date.now() - decidedAt < SETTLE_MS) return;
    decidedAt = Date.now();
    setSent(decision);
    const { decide, notify } = useApp.getState();
    try {
      await decide(threadId, step, decision);
    } catch (error) {
      setSent(null);
      notify(error);
    }
  }

  return (decision: Decision) => ({
    busy: sent === decision,
    disabled: !!sent || !settled,
    onClick: () => void decide(decision),
  });
}
