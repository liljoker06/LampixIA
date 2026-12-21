import {
  ChevronRight,
  ChevronsRight,
  CircleAlert,
  Clock,
  type LucideIcon,
  Play,
  ShieldCheck,
  SquareTerminal,
  X,
} from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { type Translator, useT } from "../i18n";
import { duration } from "../lib/format";
import type { CommandRun, ToolStep } from "../lib/types";
import { Button, Slotted } from "./controls";
import { CARD_BUTTONS, Failure, Line, type Shown, Spinning, useDecision } from "./steps";
import { cx } from "./ui";

export const isCommandTool = (tool: string) => tool === "run_command";

/** Whether a command that is over told of a problem: another code than 0, or none (it was cut short). */
export const hadProblem = (step: ToolStep) =>
  isCommandTool(step.tool) && step.status === "done" && (!!step.command?.timedOut || step.command?.exitCode !== 0);

/** The part of the steps' summary line about commands: "2 commands". */
export function commandSummary(steps: ToolStep[], tn: Translator["tn"]): string[] {
  const count = steps.filter((s) => isCommandTool(s.tool)).length;
  return count > 0 ? [tn("commands.runs", count)] : [];
}

/** A command: to decide on while it waits, with what it prints while it runs, then how it ended. */
export function CommandStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t } = useT();
  const command = step.input;

  if (shown === "waiting") return <ApprovalCard step={step} />;
  if (shown === "running") return <RunningCommand step={step} />;
  if (shown === "failed") return <Failure step={step} shown={shown} label={t("commands.failed", { command })} />;
  // Refused, or the answer was stopped before the user decided: nothing ran.
  if (shown === "rejected" || step.status === "waiting") {
    return (
      <Line
        icon={<X size={12} className="shrink-0 text-faint" />}
        title={command}
        detail={shown === "stopped" ? t("chat.stopped") : undefined}
      >
        {t("commands.rejected", { command })}
      </Line>
    );
  }
  return <EndedCommand step={step} stopped={shown === "stopped"} />;
}

/** A command the model asks to run: all of it, and the user's answers. */
function ApprovalCard({ step }: { step: ToolStep }) {
  const { t } = useT();
  const answer = useDecision(step);
  const run = step.command;

  return (
    <li className="my-1 rounded-lg border border-accent/30 bg-accent/[0.04] p-2.5">
      <p className="flex items-center gap-1.5 text-[12.5px] font-medium text-text">
        <SquareTerminal size={13} className="shrink-0 text-accent" />
        {t("commands.wantsRun")}
      </p>
      {/* Never cut nor scrolled: the user must see everything that will run. */}
      <pre className="selectable mt-2 rounded-md border border-line bg-bg/70 px-2.5 py-1.5 font-mono text-[12px] leading-[1.5] break-words whitespace-pre-wrap text-text">
        {spelledOut(step.input)}
      </pre>
      <div className="mt-1.5 space-y-0.5 text-[11.5px] text-muted">
        {step.reason && (
          <p className="flex items-start gap-1.5 text-amber-300/90">
            <CircleAlert size={12} className="mt-[3px] shrink-0" />
            {step.reason}
          </p>
        )}
        {run?.folder && <CommandFolder path={run.folder} />}
        <p>{t("commands.approvalHint")}</p>
      </div>
      <div className={CARD_BUTTONS}>
        <Button variant="primary" icon={<Play size={12} />} {...answer("accept")}>
          {t("commands.run")}
        </Button>
        <Button icon={<X size={13} />} {...answer("reject")}>
          {t("commands.refuse")}
        </Button>
        <Button
          variant="ghost"
          icon={<ChevronsRight size={13} />}
          title={t("commands.runAllHint")}
          {...answer("acceptAll")}
        >
          {t("commands.runAll")}
        </Button>
        {run?.canAllow && (
          <Button
            variant="ghost"
            icon={<ShieldCheck size={13} />}
            title={t("commands.alwaysHint")}
            {...answer("always")}
          >
            {t("commands.always")}
          </Button>
        )}
      </div>
    </li>
  );
}

/**
 * Characters that don't show, or that turn the text around them, by their code: a command could
 * otherwise read differently from what it does.
 */
function spelledOut(command: string): string {
  return command.replace(
    /[^\P{C}\n\t]|[\p{Zl}\p{Zp}\u{115f}\u{1160}\u{3164}\u{ffa0}]/gu,
    (char) => `⟨U+${char.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}⟩`,
  );
}

function RunningCommand({ step }: { step: ToolStep }) {
  const { t } = useT();
  const run = step.command;
  return (
    <li className="text-[12px]">
      <div title={step.input} className="flex min-w-0 items-center gap-1.5 text-muted">
        <Spinning />
        <span className="truncate">
          <Slotted
            text={t("commands.running")}
            slots={{ command: <span className="font-mono text-[11.5px]">{step.input}</span> }}
          />
        </span>
      </div>
      {run?.output && (
        <div className="mt-1 mb-1.5 pl-[18px]">
          <Output run={run} className="max-h-32" />
        </div>
      )}
    </li>
  );
}

/** A command that ran: how it ended on its line, what it printed under it on a click. */
function EndedCommand({ step, stopped }: { step: ToolStep; stopped: boolean }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const run = step.command;

  let Icon: LucideIcon = SquareTerminal;
  let ending: string;
  let tone = "text-faint";
  if (stopped) {
    Icon = X;
    ending = t("chat.stopped");
  } else if (run?.timedOut) {
    Icon = Clock;
    ending = t("commands.timedOut");
    tone = "text-amber-300/90";
  } else if (run?.exitCode === undefined) {
    Icon = CircleAlert;
    ending = t("commands.interrupted");
    tone = "text-amber-300/90";
  } else {
    if (run.exitCode !== 0) {
      Icon = CircleAlert;
      tone = "text-red-300/90";
    }
    // As text: a code is no quantity, "-1,073,741,510" would not be found on the web.
    ending = t("commands.exit", { code: String(run.exitCode) });
  }

  return (
    <li className="text-[12px]">
      <button
        type="button"
        aria-expanded={open}
        title={step.input}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full min-w-0 items-start gap-1.5 text-left text-muted hover:text-text"
      >
        <Icon size={12} className={cx("mt-[3px] shrink-0", tone)} />
        <span className={cx("min-w-0 font-mono text-[11.5px] leading-[18px]", open ? "break-words whitespace-pre-wrap" : "truncate")}>
          {step.input}
        </span>
        <span title={t("commands.exitHint")} className={cx("shrink-0", tone)}>
          · {ending}
          {run?.durationMs !== undefined && ` · ${duration(run.durationMs)}`}
        </span>
        {run?.allowed && (
          <span title={t("commands.allowedHint")} className="shrink-0 text-faint">
            · {t("commands.allowed")}
          </span>
        )}
        <ChevronRight size={12} className={cx("mt-[3px] shrink-0 text-faint transition-transform", open && "rotate-90")} />
      </button>
      {open && (
        <div className="mt-1 mb-1.5 space-y-1 pl-[18px] text-[11.5px] text-muted">
          {run?.folder && <CommandFolder path={run.folder} />}
          {run?.output ? <Output run={run} className="max-h-72" /> : <p className="text-faint italic">{t("commands.noOutput")}</p>}
        </div>
      )}
    </li>
  );
}

/** The folder a command runs in, when it is not the project's own. */
export function CommandFolder({ path }: { path: string }) {
  const { t } = useT();
  return (
    <p className="break-words">
      <Slotted text={t("commands.inFolder")} slots={{ folder: <span className="font-mono text-[11px]">{path}</span> }} />
    </p>
  );
}

/** What a command printed, from its end: followed as it grows, unless the user scrolled up to read. */
function Output({ run, className }: { run: CommandRun; className: string }) {
  const { t } = useT();
  const box = useRef<HTMLPreElement>(null);
  const following = useRef(true);
  const text = run.output?.trimEnd();

  useLayoutEffect(() => {
    if (box.current && following.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text]);

  function onScroll() {
    const el = box.current!;
    following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }

  return (
    <div>
      {run.cut && <p className="mb-1 text-[11px] text-faint">{t("commands.cut")}</p>}
      {/* Reached with the keyboard too, to scroll it. */}
      <pre
        ref={box}
        tabIndex={0}
        role="region"
        aria-label={t("commands.output")}
        onScroll={onScroll}
        className={cx(
          "selectable overflow-y-auto rounded-md border border-line bg-bg/70 px-2.5 py-1.5 font-mono text-[11.5px] leading-[1.5] break-words whitespace-pre-wrap text-muted outline-none focus-visible:border-line-strong",
          className,
        )}
      >
        {text}
      </pre>
    </div>
  );
}
