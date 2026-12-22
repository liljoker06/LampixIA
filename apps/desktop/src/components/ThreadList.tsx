import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  Archive,
  ArchiveRestore,
  ChevronRight,
  CircleCheck,
  FolderGit2,
  FolderOpen,
  FolderPlus,
  FolderX,
  MessageSquarePlus,
  SquarePen,
  Trash2,
} from "lucide-react";
import { type MouseEvent, type ReactNode, useState } from "react";
import { useT } from "../i18n";
import { ago } from "../lib/format";
import { needingUser, rootOf } from "../lib/lineage";
import { archive, atRest, deleteProject, removeProject, threadsIn } from "../lib/projects";
import { useSidebar } from "../lib/sidebar";
import { threadTitle, useApp } from "../lib/store";
import type { Project, ThreadSummary } from "../lib/types";
import { confirmThreadDelete } from "../lib/worktrees";
import { BackgroundBadge } from "./Background";
import { Menu } from "./Menu";
import { IconButton, ProjectBadge, StatusIcon, cx, useNow } from "./ui";

/** Threads a folder shows before "Show all". */
const SHOWN = 5;

/** The user's threads: a folder for each project, then those without one, then those put away. */
export function ThreadList() {
  const all = useApp((s) => s.threads);
  const projects = useApp((s) => s.projects);
  const search = useApp((s) => s.search);
  const pickProject = useApp((s) => s.pickProject);
  const [archiveOpen, setArchiveOpen] = useState(false);
  const { t } = useT();

  const query = search.trim().toLowerCase();
  const own = all.filter((thread) => !thread.parent);
  if (query) return <Results threads={own} projects={projects} query={query} />;

  const current = own.filter((thread) => !thread.archived);
  const known = new Set(projects.map((project) => project.id));
  const loose = current.filter((thread) => !thread.projectId || !known.has(thread.projectId));
  const away = own.filter((thread) => thread.archived);
  // The project last worked on first.
  const latest = (project: Project) => Math.max(project.createdAt, ...threadsIn(own, project.id).map((x) => x.updatedAt));
  const folders = [...projects].sort((a, b) => latest(b) - latest(a));

  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
      <Heading label={t("sidebar.projects")}>
        <IconButton className="size-6" title={t("chat.addProject")} onClick={() => void pickProject()}>
          <FolderPlus size={14} />
        </IconButton>
      </Heading>
      {folders.length === 0 && (
        <button
          type="button"
          onClick={() => void pickProject()}
          className="w-full rounded-lg border border-dashed border-line px-3 py-2.5 text-left text-[11.5px] leading-relaxed text-muted hover:bg-hover"
        >
          {t("sidebar.noProjects")}
        </button>
      )}
      {folders.map((project) => (
        <Folder key={project.id} project={project} threads={threadsIn(current, project.id)} />
      ))}

      <Heading label={t("sidebar.conversations")}>
        <TidyButton threads={loose} />
      </Heading>
      <Rows threads={loose} empty={t("sidebar.noThreads")} />

      {away.length > 0 && (
        <>
          <button
            type="button"
            title={t("sidebar.archivedHint")}
            aria-expanded={archiveOpen}
            onClick={() => setArchiveOpen((open) => !open)}
            className="mt-3 flex h-7 w-full items-center gap-1.5 rounded-md px-2 text-[11.5px] text-muted hover:text-text"
          >
            <Archive size={12} />
            <span>{t("sidebar.archived")}</span>
            <span className="ml-auto tabular-nums">{away.length}</span>
            <ChevronRight size={12} className={cx("transition-transform", archiveOpen && "rotate-90")} />
          </button>
          {archiveOpen && <Rows threads={away} />}
        </>
      )}
    </div>
  );
}

/** A search looks everywhere, archives included, in one list. */
function Results({ threads, projects, query }: { threads: ThreadSummary[]; projects: Project[]; query: string }) {
  const { t } = useT();
  const nameOf = (thread: ThreadSummary) => projects.find((project) => project.id === thread.projectId)?.name;
  const found = threads.filter((thread) =>
    [threadTitle(thread.title, t), nameOf(thread), thread.worktree?.branch, thread.model?.model].some((text) =>
      text?.toLowerCase().includes(query),
    ),
  );
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
      <Rows threads={found} empty={t("sidebar.noResults")} all />
    </div>
  );
}

function Heading({ label, children }: { label: string; children?: ReactNode }) {
  return (
    <div className="group/heading mt-3 flex h-7 items-center pl-2 first:mt-0">
      <h2 className="mr-auto text-[11px] font-medium text-muted">{label}</h2>
      {children}
    </div>
  );
}

/** Puts away every thread of a list that is over. */
function TidyButton({ threads }: { threads: ThreadSummary[] }) {
  const { t } = useT();
  const over = atRest(threads);
  if (over.length < 2) return null;
  return (
    <IconButton
      className="size-6 opacity-0 group-hover/heading:opacity-100 focus-visible:opacity-100"
      title={t("sidebar.archiveAll")}
      onClick={() => void archive(over)}
    >
      <Archive size={13} />
    </IconButton>
  );
}

/** A project and its threads. Closed, it still says when a model works in it, or needs the user. */
function Folder({ project, threads }: { project: Project; threads: ThreadSummary[] }) {
  const open = useSidebar((s) => !s.closed.includes(project.id));
  const toggleFolder = useSidebar((s) => s.toggleFolder);
  const newDraft = useApp((s) => s.newDraft);
  const notify = useApp((s) => s.notify);
  const needing = useApp((s) => s.threads.some((thread) => thread.waiting && thread.projectId === project.id));
  const working = threads.filter((thread) => thread.status === "working").length;
  const { t, tn } = useT();
  const over = atRest(threads);

  function newThread() {
    if (!open) toggleFolder(project.id);
    newDraft(project.id);
  }

  return (
    <section>
      <div className="group/folder flex h-8 items-center rounded-lg pr-1 hover:bg-hover/70">
        <button
          type="button"
          title={project.path}
          aria-expanded={open}
          onClick={() => toggleFolder(project.id)}
          className="flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-lg pl-1 text-left"
        >
          <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
          <ProjectBadge name={project.name} />
          <span className="truncate text-[12.5px] font-medium text-text">{project.name}</span>
          {!open && needing && <span title={t("files.needsYouHint")} className="size-1.5 shrink-0 rounded-full bg-accent" />}
          {!open && !needing && working > 0 && <StatusIcon status="working" size={12} />}
          {!open && threads.length > 0 && (
            <span className="ml-auto pr-1 text-[11px] text-faint tabular-nums group-hover/folder:hidden">{threads.length}</span>
          )}
        </button>
        <span className="flex shrink-0 opacity-0 group-hover/folder:opacity-100 group-has-focus-visible/folder:opacity-100 has-aria-expanded:opacity-100">
          <IconButton className="size-6" title={t("sidebar.newInProject", { name: project.name })} onClick={newThread}>
            <SquarePen size={13} />
          </IconButton>
          <Menu
            title={t("sidebar.projectMenu", { name: project.name })}
            groups={[
              [
                { label: t("sidebar.newThread"), icon: <MessageSquarePlus size={13} />, run: newThread },
                {
                  label: t("panel.showFolder"),
                  icon: <FolderOpen size={13} />,
                  run: () => void revealItemInDir(project.path).catch(notify),
                },
                {
                  label: over.length > 0 ? tn("sidebar.archiveOver", over.length) : t("sidebar.archiveAll"),
                  icon: <Archive size={13} />,
                  disabled: over.length === 0,
                  run: () => void archive(over),
                },
              ],
              [
                { label: t("sidebar.removeProject"), icon: <FolderX size={13} />, run: () => void removeProject(project) },
                {
                  label: t("sidebar.deleteProject"),
                  icon: <Trash2 size={13} />,
                  danger: true,
                  run: () => void deleteProject(project),
                },
              ],
            ]}
          />
        </span>
      </div>
      {open && (
        <div className="ml-[13px] border-l border-line pl-1.5">
          <Rows threads={threads} empty={t("sidebar.emptyProject")} />
        </div>
      )}
    </section>
  );
}

/** The latest threads of a list, and the others on demand. Those that need the user, or work, always show. */
function Rows({ threads, empty, all = false }: { threads: ThreadSummary[]; empty?: string; all?: boolean }) {
  const everyThread = useApp((s) => s.threads);
  const openId = useApp((s) => (s.view === "threads" ? rootOf(s.threads, s.selectedId)?.id : undefined));
  const [whole, setWhole] = useState(false);
  const now = useNow(30_000);
  const { t } = useT();
  if (threads.length === 0) return empty ? <p className="px-2 py-1.5 text-[11.5px] text-faint">{empty}</p> : null;

  const needing = needingUser(everyThread);
  const shown =
    all || whole
      ? threads
      : threads.filter(
          (thread, i) => i < SHOWN || thread.status === "working" || needing.has(thread.id) || thread.id === openId,
        );
  const more = threads.length - shown.length;
  return (
    <>
      {shown.map((thread) => (
        <ThreadRow
          key={thread.id}
          thread={thread}
          active={thread.id === openId}
          needsUser={needing.has(thread.id)}
          now={now}
        />
      ))}
      {(more > 0 || whole) && threads.length > SHOWN && (
        <button
          type="button"
          onClick={() => setWhole((shown) => !shown)}
          className="h-6 rounded-md px-2 text-[11.5px] text-muted hover:text-text"
        >
          {more > 0 ? t("sidebar.showAll", { count: threads.length }) : t("sidebar.showFewer")}
        </button>
      )}
    </>
  );
}

function ThreadRow({
  thread,
  active,
  needsUser,
  now,
}: {
  thread: ThreadSummary;
  active: boolean;
  /** It waits for the user, or one of its sub-agents does. */
  needsUser: boolean;
  now: number;
}) {
  const fresh = useSidebar((s) => s.fresh.includes(thread.id));
  const select = useApp((s) => s.select);
  const deleteThread = useApp((s) => s.deleteThread);
  const { t } = useT();
  const title = threadTitle(thread.title, t);
  const { worktree, model } = thread;
  const facts = [
    title,
    worktree && t("worktree.badgeTitle", { branch: worktree.branch }),
    model?.model,
    ago(thread.updatedAt, now),
  ];

  async function remove() {
    // Also asks whether the thread's worktree goes with it.
    const choice = await confirmThreadDelete(thread, title);
    if (choice) await deleteThread(thread.id, choice.removeWorktree);
  }
  const act = (action: () => Promise<void>) => (event: MouseEvent) => {
    event.stopPropagation();
    void action();
  };

  return (
    <div
      role="button"
      tabIndex={0}
      title={facts.filter(Boolean).join("\n")}
      aria-current={active || undefined}
      onClick={() => void select(thread.id)}
      // Not the Enter that presses a button, inside.
      onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && void select(thread.id)}
      className={cx(
        "group flex h-7 cursor-default items-center gap-1.5 rounded-lg pr-1 pl-2 outline-none focus-visible:ring-1 focus-visible:ring-muted",
        active ? "bg-elev" : "hover:bg-hover/70",
      )}
    >
      {worktree && <FolderGit2 size={12} className="shrink-0 text-muted" />}
      <span
        className={cx(
          "min-w-0 flex-1 truncate text-[12.5px]",
          active || fresh || needsUser ? "font-medium text-text" : "text-text/85",
        )}
      >
        {title}
      </span>
      <BackgroundBadge threadId={thread.id} />
      <span className="flex shrink-0 items-center pr-1 text-[10.5px] text-muted group-hover:hidden group-has-focus-visible:hidden">
        <ThreadState thread={thread} needsUser={needsUser} fresh={fresh} now={now} />
      </span>
      <span className="hidden shrink-0 group-hover:flex group-focus-visible:flex group-has-focus-visible:flex">
        {(thread.archived || thread.status !== "working") && (
          <IconButton
            className="size-6"
            title={t(thread.archived ? "sidebar.restore" : "sidebar.archive")}
            onClick={act(() => archive([thread], !thread.archived))}
          >
            {thread.archived ? <ArchiveRestore size={12} /> : <Archive size={12} />}
          </IconButton>
        )}
        <IconButton className="size-6 hover:text-red-400" title={t("sidebar.deleteThread")} onClick={act(remove)}>
          <Trash2 size={12} />
        </IconButton>
      </span>
    </div>
  );
}

/** At the end of a row: what the thread is doing, or when it last did something. */
function ThreadState({
  thread,
  needsUser,
  fresh,
  now,
}: {
  thread: ThreadSummary;
  needsUser: boolean;
  fresh: boolean;
  now: number;
}) {
  const { t } = useT();
  if (needsUser) {
    // A change or a command waits for the user: the one status worth catching the eye.
    return (
      <span title={t("files.needsYouHint")} className="flex items-center gap-1 text-accent">
        <span className="size-1.5 rounded-full bg-accent" />
        {t("files.needsYou")}
      </span>
    );
  }
  if (thread.status === "working" || thread.status === "error") return <StatusIcon status={thread.status} size={12} />;
  if (fresh) {
    return (
      <span title={t("chat.statusDone")} className="text-emerald-400">
        <CircleCheck size={12} aria-label={t("chat.statusDone")} />
      </span>
    );
  }
  return ago(thread.updatedAt, now);
}
