import { type AppState, useApp } from "../lib/store";
import { CommandStep, isCommandTool } from "./CommandSteps";
import { FileStep } from "./FileSteps";
import { StepThread } from "./steps";

/** Where the step a thread waits on is among those of its last answer; -1 when there is none. */
export const waitingAt = (s: AppState, threadId: string): number =>
  s.details[threadId]?.messages.at(-1)?.steps?.findIndex((step) => step.status === "waiting") ?? -1;

/**
 * The change or the command a sub-agent waits on, with its buttons, for the user to decide
 * without leaving the thread it works for.
 */
export function AgentDecision({ threadId }: { threadId: string }) {
  const at = useApp((s) => waitingAt(s, threadId));
  const step = useApp((s) => s.details[threadId]?.messages.at(-1)?.steps?.[at]);
  if (!step) return null;
  const Card = isCommandTool(step.tool) ? CommandStep : FileStep;
  return (
    <StepThread.Provider value={threadId}>
      <ol>
        {/* Its own key: the card of the next step must not take the clicks meant for this one. */}
        <Card key={`${at}:${step.id}`} step={step} shown="waiting" />
      </ol>
    </StepThread.Provider>
  );
}
