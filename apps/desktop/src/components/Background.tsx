import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, ChevronRight, CircleAlert, ExternalLink, Square, SquareTerminal, X } from "lucide-react";
import { useMemo, useState } from "react";
import { useT } from "../i18n";
import { useBackground } from "../lib/background";
import { duration } from "../lib/format";
import { useApp } from "../lib/store";
import type { BackgroundCommand, EndedCommand, ToolStep } from "../lib/types";
import { CommandFolder, CommandOutput } from "./CommandOutput";
import { Slotted } from "./controls";
import { Section } from "./panel";
import { Line } from "./steps";
import { Elapsed, IconButton, cx } from "./ui";

/** In the right panel: the open thread's commands that go on in the background, and those that ended there. */
export function BackgroundSection({ threadId }: { threadId: string }) {
  const { t } = useT();
  const all = useBackground((s) => s.commands);
  // At work first, then the latest to end.
  const commands = useMemo(
    () =>
      all
        .filter((command) => command.threadId === threadId)
        .sort((a, b) => (b.endedAt ?? Infinity) - (a.endedAt ?? Infinity) || a.startedAt - b.startedAt),
    [all, threadId],
  );
  if (commands.length === 0) return null;
  return (
    <Section title={t("commands.background")}>
      <ul className="max-h-[45vh] space-y-1 overflow-y-auto px-2 pb-1">
        {commands.map((command) => (
          <BackgroundItem key={command.id} command={command} />
        ))}
      </ul>
    </Section>
  );
}

/** In an answer: the command it left in the background, as it stands now. */
export function BackgroundStep({ step }: { step: ToolStep }) {
  const { t } = useT();
  const command = useBackground((s) => s.commands.find((command) => command.id === step.command?.job));
  if (command) return <BackgroundItem command={command} />;
  // Taken off the list, or it ended with the app.
  return (
    <Line
      icon={<SquareTerminal size={12} className="shrink-0 text-faint" />}
      title={step.input}
      detail={t("commands.wasBackground")}
    >
      <span className="font-mono text-[11.5px]">{step.input}</span>
    </Line>
  );
}

/** A command, how it stands, the address of the server it started, and Stop; what it printed on a click. */
function BackgroundItem({ command }: { command: BackgroundCommand }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const { stop, forget } = useBackground.getState();
  const notify = useApp((s) => s.notify);
  const { id, address, state } = command;
  const running = state === "running";

  return (
    <li className="text-[12px]">
      <div className="flex min-w-0 items-center gap-1.5">
        <button
          type="button"
          aria-expanded={open}
          title={command.command}
          onClick={() => setOpen((v) => !v)}
          className="flex min-w-0 flex-1 items-center gap-1.5 text-left text-text hover:text-text"
        >
          <StateIcon command={command} />
          <span className={cx("truncate font-mono text-[11.5px]", !running && "text-muted")}>{command.command}</span>
          <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
        </button>
        <IconButton
          className="size-6"
          title={t(running ? "commands.stop" : "commands.takeOff")}
          aria-label={t(running ? "commands.stop" : "commands.takeOff")}
          onClick={() => void (running ? stop(id) : forget(id))}
        >
          {running ? <Square size={10} fill="currentColor" /> : <X size={12} />}
        </IconButton>
      </div>
      <div className="flex min-w-0 items-center gap-1 pl-[18px] text-[11px] text-muted">
        <span className="shrink-0 tabular-nums">
          {running ? <Elapsed since={command.startedAt} /> : <Ending command={command} />}
        </span>
        {running && address && (
          <>
            <span className="text-faint">·</span>
            <button
              type="button"
              title={t("commands.openAddress", { address })}
              onClick={() => void openUrl(address).catch(notify)}
              className="flex min-w-0 items-center gap-1 text-accent underline-offset-2 hover:underline"
            >
              <span className="truncate">{address.replace(/^https?:\/\/|\/$/g, "")}</span>
              <ExternalLink size={11} className="shrink-0" />
            </button>
          </>
        )}
      </div>
      {open && (
        <div className="mt-1 mb-1.5 space-y-1 text-[11.5px] text-muted">
          {command.folder && <CommandFolder path={command.folder} />}
          {command.output ? (
            <CommandOutput output={command.output} cut={command.cut} className="max-h-56" />
          ) : (
            <p className="text-faint italic">{t("commands.noOutput")}</p>
          )}
        </div>
      )}
    </li>
  );
}

function StateIcon({ command }: { command: BackgroundCommand }) {
  const { t } = useT();
  if (command.state === "running") {
    return (
      <span
        role="img"
        aria-label={t("commands.goesOn")}
        className="relative flex size-3 shrink-0 items-center justify-center"
      >
        <span className="absolute size-3 animate-ping rounded-full bg-emerald-400/25" />
        <span className="size-1.5 rounded-full bg-emerald-400" />
      </span>
    );
  }
  if (command.state === "stopped") return <X size={12} className="shrink-0 text-faint" />;
  if (command.exitCode === 0) return <Check size={12} className="shrink-0 text-faint" />;
  return <CircleAlert size={12} className="shrink-0 text-red-300/90" />;
}

/** "exit 1 · 12 s". */
function Ending({ command }: { command: BackgroundCommand }) {
  const { t } = useT();
  const how =
    command.state === "stopped"
      ? t("chat.stopped")
      : command.exitCode === null
        ? t("commands.interrupted")
        : t("commands.exit", { code: String(command.exitCode) });
  const took = (command.endedAt ?? command.startedAt) - command.startedAt;
  return (
    <span title={command.state === "ended" ? t("commands.exitHint") : undefined}>
      {how} · {duration(took)}
    </span>
  );
}

/** In the thread list: a command of this thread is at work, even with no answer in progress. */
export function BackgroundBadge({ threadId }: { threadId: string }) {
  const { t } = useT();
  const command = useBackground((s) => s.commands.find((c) => c.threadId === threadId && c.state === "running")?.command);
  if (!command) return null;
  const label = t("commands.badge", { command });
  return (
    <span role="img" aria-label={label} title={label} className="shrink-0 text-emerald-400">
      <SquareTerminal size={12} />
    </span>
  );
}

/** In place of the message the app wrote to the model when commands ended: which ones, and how. */
export function EndedMark({ ended }: { ended: EndedCommand[] }) {
  const { t } = useT();
  return (
    <ul className="space-y-1">
      {ended.map(({ command, exitCode }, i) => (
        <li key={i} className="flex items-center gap-3 text-[11.5px] text-faint">
          <span className="h-px min-w-4 flex-1 bg-line" />
          <span title={command} className="flex min-w-0 items-center gap-1.5">
            <SquareTerminal size={12} className="shrink-0" />
            <span className="truncate">
              <Slotted
                text={t("commands.endedMark")}
                slots={{ command: <span className="font-mono text-[11px] text-muted">{command}</span> }}
              />
            </span>
            <span className={cx("shrink-0", exitCode !== 0 && "text-red-300/90")}>
              · {exitCode === undefined ? t("commands.interrupted") : t("commands.exit", { code: String(exitCode) })}
            </span>
          </span>
          <span className="h-px min-w-4 flex-1 bg-line" />
        </li>
      ))}
    </ul>
  );
}
