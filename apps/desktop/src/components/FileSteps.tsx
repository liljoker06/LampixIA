import {
  Check,
  CheckCheck,
  ChevronRight,
  CircleAlert,
  FilePen,
  FilePlus,
  FileSearch,
  FileText,
  FolderTree,
  LoaderCircle,
  X,
} from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
import { type PluralKey, type Translator, useT } from "../i18n";
import { api } from "../lib/api";
import { useApp } from "../lib/store";
import type { Decision, FileToolName, ToolStep } from "../lib/types";
import { Button } from "./controls";
import { cx } from "./ui";

/** How a step reads: a step still running, or waiting, in an answer that is over was cut short. */
export type FileShown = "running" | "waiting" | "done" | "failed" | "rejected" | "stopped";

const FILE_TOOLS: ReadonlySet<string> = new Set<FileToolName>([
  "list_files",
  "search_files",
  "read_file",
  "edit_file",
  "write_file",
]);

export const isFileTool = (tool: string) => FILE_TOOLS.has(tool);
const isChange = (tool: string) => tool === "edit_file" || tool === "write_file";
/** A new file's diff starts from nothing. */
const isNewFile = (step: ToolStep) => !!step.diff?.startsWith("--- /dev/null");

/** The parts of the steps' summary line about the project's files: "3 files read · 1 change". */
export function fileSummary(steps: ToolStep[], tn: Translator["tn"]): string[] {
  const count = (test: (step: ToolStep) => boolean) => steps.filter(test).length;
  const parts: [number, PluralKey][] = [
    [count((s) => s.tool === "list_files"), "files.lists"],
    [count((s) => s.tool === "search_files"), "files.searches"],
    [count((s) => s.tool === "read_file"), "files.reads"],
    [count((s) => isChange(s.tool)), "files.changes"],
  ];
  return parts.filter(([n]) => n > 0).map(([n, key]) => tn(key, n));
}

/** One use of a file tool: what was listed, searched or read, or the change made (or to decide on). */
export function FileStep({ step, shown }: { step: ToolStep; shown: FileShown }) {
  switch (step.tool) {
    case "list_files":
      return <ListStep step={step} shown={shown} />;
    case "search_files":
      return <SearchStep step={step} shown={shown} />;
    case "read_file":
      return <ReadStep step={step} shown={shown} />;
    default:
      return <ChangeStep step={step} shown={shown} />;
  }
}

function ListStep({ step, shown }: { step: ToolStep; shown: FileShown }) {
  const { t, tn } = useT();
  const path = step.input || t("files.rootFolder");

  if (shown === "running") return <Line icon={<Spinning />}>{t("files.listing", { path })}</Line>;
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("files.listFailed", { path })} />;

  const count = step.files?.count ?? 0;
  return (
    <Line
      icon={<FolderTree size={12} className="shrink-0 text-faint" />}
      title={path}
      detail={step.files?.more ? t("files.entriesMore", { count }) : tn("files.entries", count)}
    >
      {t("files.listed", { path })}
    </Line>
  );
}

function ReadStep({ step, shown }: { step: ToolStep; shown: FileShown }) {
  const { t, tn } = useT();
  const path = step.input;

  if (shown === "running") return <Line icon={<Spinning />}>{t("files.reading", { path })}</Line>;
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("files.readFailed", { path })} />;

  const facts = step.files;
  // Part of the file: which lines; all of it: how long it is.
  const detail =
    facts?.more && facts.lines
      ? t("files.lineRange", { first: facts.lines[0], last: facts.lines[1] })
      : tn("files.lines", facts?.count ?? 0);
  return (
    <Line icon={<FileText size={12} className="shrink-0 text-faint" />} title={path} detail={detail}>
      {t("files.read", { path })}
    </Line>
  );
}

function SearchStep({ step, shown }: { step: ToolStep; shown: FileShown }) {
  const { t, tn } = useT();
  const [open, setOpen] = useState(false);
  const pattern = step.input;

  if (shown === "running") return <Line icon={<Spinning />}>{t("files.searching", { pattern })}</Line>;
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("files.searchFailed", { pattern })} />;

  const count = step.files?.count ?? 0;
  const paths = step.files?.paths ?? [];
  return (
    <li>
      <button
        type="button"
        disabled={paths.length === 0}
        aria-expanded={paths.length > 0 ? open : undefined}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full min-w-0 items-center gap-1.5 text-left text-[12px] text-muted hover:text-text disabled:hover:text-muted"
      >
        <FileSearch size={12} className="shrink-0 text-faint" />
        <span className="truncate" title={pattern}>
          {t("files.searched", { pattern })}
        </span>
        <span className="shrink-0 text-faint">
          · {step.files?.more ? t("files.matchesMore", { count }) : tn("files.matches", count)}
        </span>
        {paths.length > 0 && (
          <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
        )}
      </button>
      {open && (
        <ul className="selectable mt-1 mb-1.5 space-y-0.5 pl-[18px] font-mono text-[11.5px] text-muted">
          {paths.map((path) => (
            <li key={path} className="truncate" title={path}>
              {path}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** `edit_file` and `write_file`: the change to decide on while it waits, then what became of it. */
function ChangeStep({ step, shown }: { step: ToolStep; shown: FileShown }) {
  const { t } = useT();
  const [open, setOpen] = useState(false);
  const path = step.input;

  if (shown === "running") return <Line icon={<Spinning />}>{t("files.preparing", { path })}</Line>;
  if (shown === "waiting") return <ApprovalCard step={step} />;

  const diff = step.diff;
  // Refused before any diff was made (a protected file, text not found…): only the reason.
  if (!diff) return <Failure step={step} shown={shown} label={t("files.changeFailed", { path })} />;

  const created = isNewFile(step);
  let icon: ReactNode;
  let label: string;
  switch (shown) {
    case "done":
      icon = created ? <FilePlus size={12} className="shrink-0 text-faint" /> : <FilePen size={12} className="shrink-0 text-faint" />;
      label = t(created ? "files.created" : step.tool === "write_file" ? "files.wrote" : "files.edited", { path });
      break;
    case "rejected":
      icon = <X size={12} className="shrink-0 text-faint" />;
      label = t("files.rejected", { path });
      break;
    case "stopped":
      icon = <X size={12} className="shrink-0 text-faint" />;
      label = t("files.notMade", { path });
      break;
    default:
      icon = <CircleAlert size={12} className="shrink-0" />;
      label = t("files.changeFailed", { path });
  }
  const failed = shown === "failed";
  return (
    <li className="text-[12px]">
      <button
        type="button"
        aria-expanded={open}
        title={path}
        onClick={() => setOpen((v) => !v)}
        className={cx(
          "flex w-full min-w-0 items-center gap-1.5 text-left",
          failed ? "text-red-300/75" : "text-muted hover:text-text",
        )}
      >
        {icon}
        <span className="truncate">{label}</span>
        <DiffCounts diff={diff} />
        {shown === "stopped" && <span className="shrink-0 text-faint">· {t("chat.stopped")}</span>}
        <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
      </button>
      {failed && step.error && (
        <p className="selectable mt-0.5 pl-[18px] text-[11.5px] leading-relaxed break-words text-red-300/60">
          {step.error}
        </p>
      )}
      {open && (
        <div className="mt-1 mb-1.5 pl-[18px]">
          <DiffView diff={diff} />
        </div>
      )}
    </li>
  );
}

/** How long a new card ignores clicks, in ms. */
const SETTLE_MS = 600;

/** A change the model proposes: the diff, and the user's three answers. */
function ApprovalCard({ step }: { step: ToolStep }) {
  const { t } = useT();
  // The steps shown are the open thread's: its id is the selected one.
  const threadId = useApp((s) => s.selectedId);
  const [sent, setSent] = useState<Decision | null>(null);
  const [settled, setSettled] = useState(false);
  const path = step.input;
  const created = isNewFile(step);
  const notes = useMemo(() => diffNotes(step.diff ?? ""), [step.diff]);

  // The next change can take the place of the one just decided: the second click of a
  // double-click must not accept what the user hasn't seen.
  useEffect(() => {
    const timer = setTimeout(() => setSettled(true), SETTLE_MS);
    return () => clearTimeout(timer);
  }, []);

  async function decide(decision: Decision) {
    if (!threadId || sent || !settled) return;
    setSent(decision);
    try {
      await api.toolDecide(threadId, step.id, decision);
    } catch (error) {
      setSent(null);
      useApp.getState().notify(error);
    }
  }

  const question = created ? "files.wantsCreate" : step.tool === "write_file" ? "files.wantsWrite" : "files.wantsEdit";
  return (
    <li className="my-1 rounded-lg border border-accent/30 bg-accent/[0.04] p-2.5">
      <div className="flex min-w-0 items-center gap-1.5 text-[12.5px]">
        {created ? (
          <FilePlus size={13} className="shrink-0 text-accent" />
        ) : (
          <FilePen size={13} className="shrink-0 text-accent" />
        )}
        <span className="truncate font-medium text-text" title={path}>
          {t(question, { path })}
        </span>
        {step.diff && <DiffCounts diff={step.diff} />}
      </div>
      {notes.map((note) => (
        <p key={note} className="mt-0.5 flex items-start gap-1.5 pl-[19px] text-[11.5px] text-amber-300/90">
          <CircleAlert size={12} className="mt-0.5 shrink-0" />
          {note}
        </p>
      ))}
      {step.reason && <p className="mt-0.5 pl-[19px] text-[11.5px] text-amber-300/90">{step.reason}</p>}
      <p className="mt-0.5 pl-[19px] text-[11.5px] text-muted">{t("files.approvalHint")}</p>
      {step.diff && (
        <div className="mt-2">
          <DiffView diff={step.diff} />
        </div>
      )}
      <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
        <Button
          variant="primary"
          icon={<Check size={13} />}
          busy={sent === "accept"}
          disabled={!!sent || !settled}
          onClick={() => void decide("accept")}
        >
          {t("files.accept")}
        </Button>
        <Button
          icon={<X size={13} />}
          busy={sent === "reject"}
          disabled={!!sent || !settled}
          onClick={() => void decide("reject")}
        >
          {t("files.reject")}
        </Button>
        <Button
          variant="ghost"
          icon={<CheckCheck size={13} />}
          busy={sent === "acceptAll"}
          disabled={!!sent || !settled}
          title={t("files.acceptAllHint")}
          onClick={() => void decide("acceptAll")}
        >
          {t("files.acceptAll")}
        </Button>
      </div>
    </li>
  );
}

/** The diff's lines without its two header lines (the path is shown above it). */
function diffBody(diff: string): string[] {
  const lines = diff.split("\n");
  if (lines.at(-1) === "") lines.pop();
  return lines[0]?.startsWith("--- ") && lines[1]?.startsWith("+++ ") ? lines.slice(2) : lines;
}

/**
 * What the backend adds to a diff for the user (lines starting with "\\"): a part not shown,
 * line endings that change. Shown on the card, where they can't be missed.
 */
function diffNotes(diff: string): string[] {
  return diffBody(diff)
    .filter((line) => line.startsWith("\\ ") && line !== "\\ No newline at end of file")
    .map((line) => line.slice(2));
}

/** "+3 −1": the lines the change adds and removes. */
function DiffCounts({ diff }: { diff: string }) {
  const { added, removed } = useMemo(() => {
    let added = 0;
    let removed = 0;
    for (const line of diffBody(diff)) {
      if (line.startsWith("+")) added++;
      else if (line.startsWith("-")) removed++;
    }
    return { added, removed };
  }, [diff]);
  return (
    <span className="shrink-0 font-mono text-[11px]">
      <span className="text-emerald-400/80">+{added}</span> <span className="text-red-400/80">−{removed}</span>
    </span>
  );
}

function lineClass(line: string): string {
  if (line.startsWith("@@")) return "bg-text/[0.03] text-faint";
  if (line.startsWith("+")) return "bg-emerald-500/10 text-emerald-200/90";
  if (line.startsWith("-")) return "bg-red-500/10 text-red-200/90";
  if (line.startsWith("\\")) return "text-faint italic";
  return "text-muted";
}

/** A unified diff, line by line: additions green, removals red, hunk headers faint. */
function DiffView({ diff }: { diff: string }) {
  const lines = useMemo(() => diffBody(diff), [diff]);
  const { t } = useT();
  if (lines.length === 0) return <p className="text-[11.5px] text-faint italic">{t("files.emptyFile")}</p>;
  return (
    <div className="selectable max-h-72 overflow-auto rounded-md border border-line bg-bg/70 py-1 font-mono text-[11.5px] leading-[1.5]">
      <div className="w-max min-w-full">
        {lines.map((line, i) => (
          // Lines have no identity of their own: their position is it.
          <div key={i} className={cx("px-2.5 whitespace-pre", lineClass(line))}>
            {line || " "}
          </div>
        ))}
      </div>
    </div>
  );
}

/** A step that failed, with the backend's reason, or that the user stopped. */
function Failure({ step, shown, label }: { step: ToolStep; shown: FileShown; label: string }) {
  const { t } = useT();
  return (
    <li className="text-[12px]">
      <div title={step.input} className="flex min-w-0 items-center gap-1.5 text-red-300/75">
        <CircleAlert size={12} className="shrink-0" />
        <span className="truncate">{label}</span>
        {shown === "stopped" && <span className="shrink-0 text-faint">· {t("chat.stopped")}</span>}
      </div>
      {step.error && (
        <p className="selectable mt-0.5 pl-[18px] text-[11.5px] leading-relaxed break-words text-red-300/60">
          {step.error}
        </p>
      )}
    </li>
  );
}

function Line({ icon, title, detail, children }: { icon: ReactNode; title?: string; detail?: string; children: ReactNode }) {
  return (
    <li title={title} className="flex min-w-0 items-center gap-1.5 text-[12px] text-muted">
      {icon}
      <span className="truncate">{children}</span>
      {detail && <span className="shrink-0 text-faint">· {detail}</span>}
    </li>
  );
}

function Spinning() {
  return <LoaderCircle size={12} className="shrink-0 animate-spin text-accent" />;
}
