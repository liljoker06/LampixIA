import { ask } from "@tauri-apps/plugin-dialog";
import {
  Check,
  CircleCheck,
  Copy,
  FileDiff,
  FolderGit2,
  GitBranch,
  GitCommitHorizontal,
  GitMerge,
  RefreshCw,
  ShieldCheck,
  Trash2,
  TriangleAlert,
  Wrench,
  X,
} from "lucide-react";
import { type FormEvent, type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { errorText } from "../lib/format";
import { useApp } from "../lib/store";
import type { RepoInfo, Thread, Worktree, WorktreeDiff, WorktreeFile, WorktreeStatus } from "../lib/types";
import { type WorktreeAction, useWorktrees } from "../lib/worktrees";
import { Button, type Option, Segmented, Slotted, Spinner } from "./controls";
import { UnifiedDiff } from "./DiffView";
import { Expand, Row, Section } from "./panel";
import { IconButton, cx } from "./ui";

type Dialog = { kind: "commit" } | { kind: "remove" } | { kind: "diff"; path: string | null };

/** The line of the right panel that gives the thread a worktree, with what that means one click away. */
export function WorktreeSetup({ thread }: { thread: Thread }) {
  const busy = useWorktrees((s) => s.busy[thread.id]);
  const notify = useApp((s) => s.notify);
  const [open, setOpen] = useState(false);
  const { t } = useT();
  const running = thread.status === "working";

  return (
    <>
      <Row
        icon={busy === "create" ? <Spinner size={14} /> : <Wrench size={14} />}
        title={running ? t("worktree.waitAnswer") : t("worktree.intro")}
        disabled={running || !!busy}
        onClick={() => useWorktrees.getState().create(thread.id).catch(notify)}
        action={<Expand open={open} title={t("panel.aboutWorktree")} onClick={() => setOpen((o) => !o)} />}
      >
        <span className="truncate">{t("worktree.create")}</span>
      </Row>
      {open && (
        <div className="space-y-1 px-2 pt-0.5 pb-1.5 text-[11.5px] leading-relaxed text-muted">
          <p>{t("worktree.intro")}</p>
          <p>{t("worktree.explain")}</p>
        </div>
      )}
    </>
  );
}

/**
 * The thread's worktree, in the right panel: its branch, its changes since the base, and what
 * to do with them (commit, merge, remove). `checkout` is the user's own, that a merge goes to;
 * `onRepoChanged` lets the panel read it again after one.
 */
export function WorktreeSection({
  thread,
  worktree,
  checkout,
  onRepoChanged,
}: {
  thread: Thread;
  worktree: Worktree;
  checkout: RepoInfo | null;
  onRepoChanged: () => void;
}) {
  const status = useWorktrees((s) => s.status[thread.id]);
  const error = useWorktrees((s) => s.errors[thread.id]);
  const loading = useWorktrees((s) => s.loading[thread.id] ?? false);
  const busy = useWorktrees((s) => s.busy[thread.id]);
  const notify = useApp((s) => s.notify);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const { t, tn } = useT();
  const running = thread.status === "working";

  // Read again when the worktree changes and when an answer ends: the model may have edited files.
  useEffect(() => {
    void useWorktrees.getState().refresh(thread.id);
  }, [thread.id, worktree.path, thread.status]);

  const base = worktree.baseBranch;
  const files = status?.files ?? [];
  const uncommitted = status?.uncommitted ?? 0;
  const ahead = status?.ahead ?? 0;
  const idle = !running && !busy;
  const icon = (action: WorktreeAction, still: ReactNode) => (busy === action ? <Spinner size={14} /> : still);

  async function merge() {
    const project = useApp.getState().projects.find((p) => p.id === thread.projectId);
    const confirmed = await ask(
      t("worktree.mergeConfirm", { branch: worktree.branch, base, path: project?.path ?? "" }),
      { title: "Djinio", kind: "info", okLabel: t("worktree.merge", { base }), cancelLabel: t("common.cancel") },
    );
    if (!confirmed) return;
    try {
      await useWorktrees.getState().merge(thread.id);
      onRepoChanged();
    } catch (error) {
      notify(error);
    }
  }

  return (
    <Section>
      <Row
        icon={<FolderGit2 size={14} />}
        title={t("worktree.badgeTitle", { branch: worktree.branch })}
        action={
          <>
            <CopyButton text={worktree.branch} />
            <IconButton
              className="size-6"
              title={t("common.refresh")}
              onClick={() => void useWorktrees.getState().refresh(thread.id)}
            >
              <RefreshCw size={12} className={loading ? "animate-spin" : undefined} />
            </IconButton>
          </>
        }
      >
        <span className="selectable min-w-0 truncate">{worktree.branch}</span>
      </Row>
      <p className="px-2 pb-1 text-[11px] leading-relaxed text-muted">
        {t("worktree.base", { base })}
        {status && ` · ${tn("worktree.ahead", status.ahead)}`}
        {status && status.behind > 0 && ` · ${tn("worktree.behind", status.behind, { base })}`}
      </p>

      {error && !status && (
        <p className="selectable flex items-start gap-1.5 px-2 py-1 text-[11.5px] leading-relaxed text-red-300/90">
          <TriangleAlert size={12} className="mt-0.5 shrink-0" />
          {error}
        </p>
      )}

      <Row
        icon={icon("commit", <GitCommitHorizontal size={14} />)}
        disabled={!idle || uncommitted === 0}
        onClick={() => setDialog({ kind: "commit" })}
      >
        {t("worktree.commit")}
      </Row>
      <Row
        icon={<FileDiff size={14} />}
        title={t(files.length > 0 ? "worktree.viewDiff" : "worktree.noChanges")}
        disabled={files.length === 0}
        onClick={() => setDialog({ kind: "diff", path: null })}
      >
        {t("panel.changes")}
        {status && <Counts added={status.added} removed={status.removed} />}
      </Row>
      {files.length > 0 && (
        <ul className="max-h-48 overflow-y-auto">
          {files.map((file) => (
            <li key={file.path}>
              <FileRow file={file} onClick={() => setDialog({ kind: "diff", path: file.path })} />
            </li>
          ))}
        </ul>
      )}
      {uncommitted > 0 && (
        <p className="px-2 pt-0.5 pb-1 text-[11px] text-amber-200/80">{tn("worktree.uncommitted", uncommitted)}</p>
      )}

      <Row
        icon={icon("merge", <GitMerge size={14} />)}
        disabled={!idle || !status || uncommitted > 0 || ahead === 0}
        onClick={() => void merge()}
      >
        <span className="truncate">{t("worktree.merge", { base })}</span>
      </Row>
      <Row
        icon={icon("remove", <Trash2 size={14} />)}
        title={t("worktree.removeTitle")}
        disabled={!idle}
        onClick={() => setDialog({ kind: "remove" })}
      >
        {t("worktree.remove")}
      </Row>

      <MergeResult threadId={thread.id} base={base} />
      {(running || uncommitted > 0) && (
        <p className="px-2 pt-0.5 pb-1 text-[11px] leading-relaxed text-muted">
          {running ? t("worktree.waitAnswer") : t("worktree.commitFirst")}
        </p>
      )}
      {checkout?.isRepo && (
        <p className="flex items-center gap-1 px-2 pt-0.5 pb-1 text-[11px] text-muted">
          <span className="min-w-0 truncate">
            {t("panel.projectFolder")}
            {checkout.branch && ` · ${checkout.branch}`}
          </span>
          <Counts added={checkout.added} removed={checkout.removed} />
        </p>
      )}

      {dialog?.kind === "commit" && status && (
        <CommitDialog thread={thread} status={status} onClose={() => setDialog(null)} />
      )}
      {dialog?.kind === "remove" && <RemoveDialog thread={thread} onClose={() => setDialog(null)} />}
      {dialog?.kind === "diff" && status && (
        <DiffDialog thread={thread} status={status} initial={dialog.path} onClose={() => setDialog(null)} />
      )}
    </Section>
  );
}

/** "+12 −3", at the end of a line. */
export function Counts({ added, removed }: { added: number | null; removed: number | null }) {
  const { t } = useT();
  if (added === null || removed === null) {
    return <span className="ml-auto shrink-0 text-[11px] text-faint">{t("worktree.binary")}</span>;
  }
  return (
    <span className="ml-auto shrink-0 font-mono text-[11px]">
      <span className="text-emerald-400">+{added}</span> <span className="text-red-400">−{removed}</span>
    </span>
  );
}

const KIND_LETTER = { added: "A", modified: "M", deleted: "D" } as const;
const KIND_COLOR = { added: "text-emerald-400", modified: "text-amber-300", deleted: "text-red-400" } as const;

function FileRow({ file, onClick, active = false }: { file: WorktreeFile; onClick: () => void; active?: boolean }) {
  const { t } = useT();
  const uncommitted = file.staged || file.unstaged || file.untracked;
  const name = file.path.split("/").pop() ?? file.path;
  const dir = file.path.slice(0, file.path.length - name.length);
  return (
    <button
      type="button"
      title={file.path}
      onClick={onClick}
      className={cx(
        "flex h-[26px] w-full min-w-0 items-center gap-2.5 rounded-md px-2 text-left text-[12px]",
        active ? "bg-elev text-text" : "text-text hover:bg-hover",
      )}
    >
      <span className={cx("w-4 shrink-0 text-center font-mono text-[11px]", KIND_COLOR[file.kind])} title={t(`worktree.${file.kind}`)}>
        {KIND_LETTER[file.kind]}
      </span>
      <span className="min-w-0 truncate">
        {name}
        {dir && <span className="ml-1.5 text-[11px] text-faint">{dir.replace(/\/$/, "")}</span>}
      </span>
      {uncommitted && (
        <span className="size-1.5 shrink-0 rounded-full bg-accent/80" title={t("worktree.notCommitted")} />
      )}
      <Counts added={file.added} removed={file.removed} />
    </button>
  );
}

function CopyButton({ text }: { text: string }) {
  const { t } = useT();
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  async function copy() {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), 1500);
  }
  return (
    <IconButton className="size-6" title={copied ? t("common.copied") : t("worktree.copyBranch")} onClick={() => void copy()}>
      {copied ? <Check size={12} className="text-emerald-400" /> : <Copy size={12} />}
    </IconButton>
  );
}

/** What the last merge did: merged, nothing to merge, or undone because of conflicts. */
function MergeResult({ threadId, base }: { threadId: string; base: string }) {
  const outcome = useWorktrees((s) => s.merged[threadId]);
  const { t } = useT();
  if (!outcome) return null;
  if (outcome.status === "merged") {
    return (
      <p className="flex items-start gap-1.5 px-2 pt-1.5 text-[11.5px] leading-relaxed text-emerald-300/90">
        <CircleCheck size={12} className="mt-0.5 shrink-0" />
        {t("worktree.merged", { base, commit: outcome.commit })}
      </p>
    );
  }
  if (outcome.status === "upToDate") {
    return <p className="px-2 pt-1.5 text-[11.5px] leading-relaxed text-faint">{t("worktree.upToDate", { base })}</p>;
  }
  return (
    <div role="alert" className="mx-2 mt-1.5 rounded-md border border-amber-400/25 bg-amber-400/5 p-2 text-[11.5px] leading-relaxed">
      <p className="flex items-start gap-1.5 text-amber-200/90">
        <TriangleAlert size={12} className="mt-0.5 shrink-0" />
        {t("worktree.conflicts", { base })}
      </p>
      <ul className="selectable mt-1 space-y-0.5 pl-[18px] font-mono text-[11px] text-text">
        {outcome.files.map((file) => (
          <li key={file} className="truncate" title={file}>
            {file}
          </li>
        ))}
      </ul>
    </div>
  );
}

function CommitDialog({ thread, status, onClose }: { thread: Thread; status: WorktreeStatus; onClose: () => void }) {
  const { t, tn } = useT();
  const inform = useApp((s) => s.inform);
  const busy = useWorktrees((s) => s.busy[thread.id] === "commit");
  const [message, setMessage] = useState(() => thread.title.trim() || t("worktree.defaultMessage"));
  const [error, setError] = useState<string | null>(null);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!message.trim() || busy) return;
    setError(null);
    try {
      const commit = await useWorktrees.getState().commit(thread.id, message);
      inform(t("worktree.committed", { commit }));
      onClose();
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <Modal title={t("worktree.commitTitle")} onClose={onClose}>
      <form onSubmit={(e) => void submit(e)} className="space-y-3 p-4">
        <p className="text-[12px] leading-relaxed text-muted">
          {tn("worktree.commitBody", status.uncommitted, { branch: thread.worktree?.branch ?? "" })}
        </p>
        <label className="block text-[11.5px] text-muted" htmlFor="worktree-commit-message">
          {t("worktree.commitMessage")}
        </label>
        <textarea
          id="worktree-commit-message"
          autoFocus
          rows={4}
          value={message}
          onChange={(e) => setMessage(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) void submit(e);
          }}
          spellCheck={false}
          className="w-full resize-none rounded-md border border-line bg-bg px-2 py-1.5 font-mono text-[12px] text-text outline-none focus:border-faint"
        />
        {error && <ErrorLine text={error} />}
        <div className="flex justify-end gap-2">
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button type="submit" variant="primary" busy={busy} disabled={!message.trim()} icon={<GitCommitHorizontal size={12} />}>
            {t("worktree.commitAction")}
          </Button>
        </div>
      </form>
    </Modal>
  );
}

/** What a removal would lose, just read; `unknown` says why it couldn't be. */
type Losses = { uncommitted: number; unmerged: number } | { unknown: string };

/** Removing a worktree: a warning for each thing that would be lost, and whether the branch goes too. */
function RemoveDialog({ thread, onClose }: { thread: Thread; onClose: () => void }) {
  const { t, tn } = useT();
  const busy = useWorktrees((s) => s.busy[thread.id] === "remove");
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [losses, setLosses] = useState<Losses | null>(null);
  const seq = useRef(0);

  // Read when the dialog opens, never taken from the panel: files may have been edited or
  // committed since, in the user's editor.
  const check = useCallback(async () => {
    const mine = ++seq.current;
    setLosses(null);
    let next: Losses;
    try {
      const { uncommitted, unmerged } = await api.worktreeStatus(thread.id);
      next = { uncommitted, unmerged };
    } catch (err) {
      next = { unknown: errorText(err) };
    }
    if (mine === seq.current) setLosses(next);
  }, [thread.id]);

  useEffect(() => {
    void check();
    return () => {
      seq.current++; // an answer on its way is for a dialog that is gone
    };
  }, [check]);

  const worktree = thread.worktree;
  if (!worktree) return null;

  const unknown = losses && "unknown" in losses ? losses.unknown : null;
  const uncommitted = losses && "uncommitted" in losses ? losses.uncommitted : 0;
  const unmerged = losses && "unmerged" in losses ? losses.unmerged : 0;
  // The user agrees here to lose what is listed, each thing on its own: the backend looks
  // again, and refuses the removal if there is anything else to lose by then.
  const discardUncommitted = unknown !== null || uncommitted > 0;
  const discardCommits = deleteBranch && (unknown !== null || unmerged > 0);

  async function remove() {
    setError(null);
    try {
      await useWorktrees.getState().remove(thread.id, { deleteBranch, discardUncommitted, discardCommits });
      onClose();
    } catch (err) {
      // The worktree may be gone while its branch, or a file in use, could not be deleted:
      // this dialog then disappears with it, so the reason goes to a toast.
      if (!useApp.getState().details[thread.id]?.worktree) return useApp.getState().notify(err);
      setError(errorText(err));
      void check(); // refused: show what there is to lose now
    }
  }

  return (
    <Modal title={t("worktree.removeTitle")} onClose={onClose}>
      <div className="space-y-3 p-4 text-[12px] leading-relaxed">
        <p className="text-muted">{t("worktree.removeBody")}</p>
        {!losses && (
          <p className="flex items-center gap-2 text-muted">
            <Spinner size={13} /> {t("worktree.removeChecking")}
          </p>
        )}
        {unknown !== null && <Warning>{t("worktree.removeUnknown", { error: unknown })}</Warning>}
        {uncommitted > 0 && <Warning>{tn("worktree.removeUncommitted", uncommitted)}</Warning>}
        <label className="flex items-start gap-2 text-text">
          <input
            type="checkbox"
            checked={deleteBranch}
            onChange={(e) => setDeleteBranch(e.target.checked)}
            className="mt-0.5 accent-amber-500"
          />
          <span className="min-w-0">
            <Slotted
              text={t("worktree.deleteBranch")}
              slots={{
                branch: <code className="rounded border border-line bg-elev px-1 font-mono text-[11px]">{worktree.branch}</code>,
              }}
            />
            {!deleteBranch && <span className="block text-[11.5px] text-faint">{t("worktree.branchKept")}</span>}
          </span>
        </label>
        {deleteBranch && unknown !== null && (
          <Warning>{t("worktree.unmergedUnknown", { base: worktree.baseBranch })}</Warning>
        )}
        {deleteBranch && unmerged > 0 && (
          <Warning>{tn("worktree.unmerged", unmerged, { base: worktree.baseBranch })}</Warning>
        )}
        {error && <ErrorLine text={error} />}
        <div className="flex justify-end gap-2 pt-1">
          <Button onClick={onClose}>{t("common.cancel")}</Button>
          <Button
            variant="danger"
            busy={busy}
            disabled={!losses}
            icon={<Trash2 size={12} />}
            onClick={() => void remove()}
          >
            {discardUncommitted || discardCommits ? t("worktree.discardAndRemove") : t("worktree.removeAction")}
          </Button>
        </div>
      </div>
    </Modal>
  );
}

/** The worktree's changes: the files on the left, the diff of the one chosen (or of all) on the right. */
function DiffDialog({
  thread,
  status,
  initial,
  onClose,
}: {
  thread: Thread;
  status: WorktreeStatus;
  initial: string | null;
  onClose: () => void;
}) {
  const { t } = useT();
  const [path, setPath] = useState<string | null>(initial);
  const [diff, setDiff] = useState<WorktreeDiff | null>(null);
  const [error, setError] = useState<string | null>(null);
  const seq = useRef(0);

  const load = useCallback(async () => {
    const mine = ++seq.current;
    setDiff(null);
    setError(null);
    try {
      const next = await api.worktreeDiff(thread.id, path);
      if (mine === seq.current) setDiff(next);
    } catch (err) {
      if (mine === seq.current) setError(errorText(err));
    }
  }, [thread.id, path]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <Modal
      wide
      title={t("worktree.diffTitle", { branch: thread.worktree?.branch ?? "" })}
      onClose={onClose}
      action={
        <IconButton title={t("common.refresh")} onClick={() => void load()}>
          <RefreshCw size={13} />
        </IconButton>
      }
    >
      <div className="flex min-h-0 flex-1">
        <nav className="w-64 shrink-0 overflow-y-auto border-r border-line p-1.5">
          <button
            type="button"
            onClick={() => setPath(null)}
            className={cx(
              "flex h-7 w-full items-center gap-2 rounded-md px-2.5 text-left text-[12px]",
              path === null ? "bg-elev text-text" : "text-muted hover:bg-hover hover:text-text",
            )}
          >
            <FileDiff size={13} className="shrink-0" />
            {t("worktree.allFiles")}
            <Counts added={status.added} removed={status.removed} />
          </button>
          {status.files.map((file) => (
            <FileRow key={file.path} file={file} active={path === file.path} onClick={() => setPath(file.path)} />
          ))}
        </nav>
        <div className="flex min-w-0 flex-1 flex-col">
          {!diff && !error && (
            <div className="flex items-center gap-2 p-4 text-[12px] text-muted">
              <Spinner size={13} /> {t("common.loading")}
            </div>
          )}
          {error && (
            <div className="p-4">
              <ErrorLine text={error} />
            </div>
          )}
          {diff && diff.text === "" && <p className="p-4 text-[12px] text-faint">{t("worktree.diffEmpty")}</p>}
          {diff && diff.text !== "" && <UnifiedDiff text={diff.text} className="min-h-0 flex-1" />}
          {diff?.truncated && (
            <p className="flex items-center gap-1.5 border-t border-line px-4 py-2 text-[11.5px] text-amber-200/80">
              <TriangleAlert size={12} className="shrink-0" />
              {t("worktree.diffTruncated")}
            </p>
          )}
        </div>
      </div>
    </Modal>
  );
}

function Modal({
  title,
  action,
  wide = false,
  onClose,
  children,
}: {
  title: string;
  action?: ReactNode;
  wide?: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const { t } = useT();
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && close.current();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  // In a portal: the right panel scrolls, and must not clip or move the dialog.
  return createPortal(
    <div
      className="fixed inset-0 z-40 flex items-center justify-center bg-black/50 p-6"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={cx(
          "flex max-h-full flex-col overflow-hidden rounded-xl border border-line bg-panel shadow-2xl shadow-shade",
          wide ? "h-[85vh] w-[min(1100px,100%)]" : "w-[min(460px,100%)]",
        )}
      >
        <header className="flex h-11 shrink-0 items-center gap-1 border-b border-line pr-2 pl-4">
          <span className="min-w-0 truncate text-[13px] font-medium">{title}</span>
          <span className="ml-auto" />
          {action}
          <IconButton title={t("common.close")} onClick={onClose}>
            <X size={14} />
          </IconButton>
        </header>
        {children}
      </div>
    </div>,
    document.body,
  );
}

function Warning({ children }: { children: ReactNode }) {
  return (
    <p className="flex items-start gap-1.5 text-amber-200/90">
      <TriangleAlert size={13} className="mt-0.5 shrink-0" />
      <span>{children}</span>
    </p>
  );
}

function ErrorLine({ text }: { text: string }) {
  return (
    <p role="alert" className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
      <TriangleAlert size={13} className="mt-0.5 shrink-0" />
      {text}
    </p>
  );
}

/** The branch of a thread that works in a worktree, for the thread's header. */
export function BranchBadge({ branch, className }: { branch: string; className?: string }) {
  const { t } = useT();
  return (
    <span
      title={t("worktree.badgeTitle", { branch })}
      className={cx(
        "inline-flex h-[18px] min-w-0 items-center gap-1 rounded border border-line px-1.5 font-mono text-[10.5px] text-muted",
        className,
      )}
    >
      <GitBranch size={10} className="shrink-0 text-accent/80" />
      <span className="truncate">{branch.replace(/^lampix\//, "")}</span>
    </span>
  );
}

/** Settings: whether new threads in a git project start in a worktree. */
export function WorktreeSettingsSection() {
  const { t } = useT();
  const settings = useWorktrees((s) => s.settings);
  const settingsError = useWorktrees((s) => s.settingsError);
  const notify = useApp((s) => s.notify);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void useWorktrees.getState().loadSettings();
  }, []);

  async function save(auto: boolean) {
    setSaving(true);
    try {
      await useWorktrees.getState().setAuto(auto);
    } catch (error) {
      notify(error);
    } finally {
      setSaving(false);
    }
  }

  const options: Option<"on" | "off">[] = [
    { value: "on", label: t("worktree.on"), disabled: !settings || saving },
    { value: "off", label: t("worktree.off"), disabled: !settings || saving },
  ];

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <FolderGit2 size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("worktree.settingsTitle")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("worktree.settingsIntro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        <div className="flex flex-wrap items-center gap-3">
          <div className="min-w-0 flex-1">
            <p className="text-[12.5px] text-text">{t("worktree.autoLabel")}</p>
            <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">{t("worktree.autoHint")}</p>
          </div>
          <Segmented<"on" | "off">
            label={t("worktree.autoLabel")}
            value={settings?.auto ? "on" : "off"}
            options={options}
            onChange={(value) => void save(value === "on")}
          />
        </div>

        {settingsError && !settings && <ErrorLine text={t("worktree.settingsError", { error: settingsError })} />}

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          {(["worktree.where", "worktree.mergeSafe"] as const).map((key) => (
            <li key={key} className="flex gap-1.5">
              <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
              <span>{t(key)}</span>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
