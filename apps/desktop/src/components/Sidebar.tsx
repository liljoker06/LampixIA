import {
  Boxes,
  Check,
  ChevronRight,
  CircleArrowUp,
  CircleCheck,
  CircleDashed,
  FolderGit2,
  FolderPlus,
  ListFilter,
  type LucideIcon,
  PanelLeft,
  RefreshCw,
  Search,
  Server,
  Settings,
  SquareDashed,
  SquarePen,
  Trash2,
} from "lucide-react";
import { type MouseEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Key, useT } from "../i18n";
import { ago } from "../lib/format";
import { needingUser, rootOf } from "../lib/lineage";
import { SETTLED_DAYS, SIDEBAR_SHORTCUT, isSettled, useSidebar } from "../lib/sidebar";
import { type View, threadTitle, useApp } from "../lib/store";
import type { Project, ThreadSummary } from "../lib/types";
import { cardVisible, useUpdates } from "../lib/updates";
import { confirmThreadDelete } from "../lib/worktrees";
import { BackgroundBadge } from "./Background";
import { ModelIcon } from "./panel";
import { TasksTray } from "./Tasks";
import { UpdateCard } from "./UpdateCard";
import { Elapsed, IconButton, ProjectBadge, StatusIcon, cx, useNow } from "./ui";

export function Sidebar() {
  const all = useApp((s) => s.threads);
  // A sub-agent's thread shows through its parent's: that is the one listed, and highlighted.
  const openId = useApp((s) => (s.view === "threads" ? rootOf(s.threads, s.selectedId)?.id : undefined));
  const projects = useApp((s) => s.projects);
  const search = useApp((s) => s.search);
  const filter = useSidebar((s) => s.project);
  const now = useNow(30_000);
  const updateCard = useUpdates(cardVisible);
  const [workingOpen, setWorkingOpen] = useState(true);
  const [settledOpen, setSettledOpen] = useState(false);
  const { t } = useT();

  const threads = all.filter((thread) => !thread.parent);
  const needing = needingUser(all);
  const projectById = new Map(projects.map((p) => [p.id, p]));
  const projectOf = (thread: ThreadSummary) =>
    thread.projectId ? projectById.get(thread.projectId) : undefined;
  // A project removed from the app no longer filters anything.
  const project = filter && !projectById.has(filter) ? undefined : filter;
  const query = search.trim().toLowerCase();

  // Everything a row shows can be searched: "New thread" finds the untitled ones.
  const visible = threads.filter((thread) => {
    // A thread that waits for the user is never hidden by the filter.
    if (project !== undefined && !needing.has(thread.id) && (projectOf(thread)?.id ?? null) !== project) return false;
    if (!query) return true;
    const texts = [threadTitle(thread.title, t), projectOf(thread)?.name, thread.worktree?.branch, thread.model?.model];
    return texts.some((text) => text?.toLowerCase().includes(query));
  });
  const working = visible.filter((thread) => thread.status === "working");
  const others = visible.filter((thread) => thread.status !== "working");
  // A search looks through the settled threads too, in one list.
  const settled = query ? [] : others.filter((thread) => isSettled(thread, now));
  const recent = query ? others : others.filter((thread) => !isSettled(thread, now));

  const row = (thread: ThreadSummary) => (
    <ThreadRow
      key={thread.id}
      thread={thread}
      project={projectOf(thread)}
      active={thread.id === openId}
      needsUser={needing.has(thread.id)}
      now={now}
    />
  );

  return (
    <aside className="flex flex-col border-r border-line bg-bg">
      <div className="flex h-12 shrink-0 items-center gap-2 pr-3 pl-2.5">
        <IconButton
          title={t("sidebar.hide", { shortcut: SIDEBAR_SHORTCUT })}
          onClick={() => useSidebar.getState().toggle()}
        >
          <PanelLeft size={15} />
        </IconButton>
        <img src="/logo.svg" alt="" className="size-5" />
        <span className="text-[13.5px] font-semibold tracking-tight">Djinio</span>
      </div>

      <Tools projects={projects} project={project} />

      <div className="min-h-0 flex-1 space-y-1 overflow-y-auto px-2 pb-2">
        {recent.map(row)}
        {threads.length === 0 ? (
          <Hint>
            {t("sidebar.empty")}
            <br />
            {t("sidebar.emptyHint")}
          </Hint>
        ) : visible.length === 0 ? (
          <Hint>{t("sidebar.noResults")}</Hint>
        ) : (
          recent.length === 0 && working.length === 0 && <Hint>{t("sidebar.noRecent")}</Hint>
        )}
      </div>

      {working.length > 0 && (
        <Group
          label={t("sidebar.working")}
          count={working.length}
          open={workingOpen}
          onToggle={() => setWorkingOpen((open) => !open)}
          className="max-h-[40%]"
        >
          {working.map(row)}
        </Group>
      )}
      {settled.length > 0 && (
        <Group
          label={t("sidebar.settled")}
          hint={t("sidebar.settledHint", { days: SETTLED_DAYS })}
          count={settled.length}
          open={settledOpen}
          onToggle={() => setSettledOpen((open) => !open)}
          className="max-h-[50%]"
        >
          {settled.map(row)}
        </Group>
      )}

      {updateCard && (
        <div className="shrink-0 px-2 pt-1 pb-2">
          <UpdateCard />
        </div>
      )}
      <TasksTray />
      <Footer />
    </aside>
  );
}

function Hint({ children }: { children: ReactNode }) {
  return <p className="px-3 py-6 text-center text-[12px] leading-relaxed text-faint">{children}</p>;
}

/** The search, then the filter, a new project and a new thread. */
function Tools({ projects, project }: { projects: Project[]; project: string | null | undefined }) {
  const search = useApp((s) => s.search);
  const setSearch = useApp((s) => s.setSearch);
  const newDraft = useApp((s) => s.newDraft);
  const pickProject = useApp((s) => s.pickProject);
  const { t } = useT();

  return (
    <div className="relative flex shrink-0 items-center px-2 pt-0.5 pb-2">
      <label className="mr-0.5 flex h-7 min-w-0 flex-1 items-center gap-2 rounded-md px-2 text-muted focus-within:bg-hover hover:bg-hover">
        <Search size={14} className="shrink-0" />
        <input
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && setSearch("")}
          placeholder={t("sidebar.search")}
          aria-label={t("sidebar.search")}
          spellCheck={false}
          className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-text/85"
        />
      </label>
      <ProjectFilter projects={projects} project={project} />
      <IconButton title={t("chat.addProject")} onClick={() => void pickProject()}>
        <FolderPlus size={15} />
      </IconButton>
      {/* In the project being listed, if there is one. */}
      <IconButton title={t("sidebar.newThread")} onClick={() => newDraft(project)}>
        <SquarePen size={15} />
      </IconButton>
    </div>
  );
}

/** Which threads the list shows: opens on a click, until a choice, a click elsewhere or Escape. */
function ProjectFilter({ projects, project }: { projects: Project[]; project: string | null | undefined }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const { t } = useT();

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const options: { value: string | null | undefined; label: string; icon: ReactNode }[] = [
    { value: undefined, label: t("sidebar.allProjects"), icon: <ListFilter size={13} /> },
    { value: null, label: t("chat.noProject"), icon: <SquareDashed size={13} /> },
    ...projects.map((p) => ({ value: p.id, label: p.name, icon: <ProjectBadge name={p.name} /> })),
  ];
  const chosen = options.find((o) => o.value === project);
  const title = t("sidebar.filter");

  return (
    <div ref={root}>
      <IconButton
        title={project === undefined ? title : `${title} · ${chosen?.label}`}
        aria-expanded={open}
        className={open ? "bg-hover" : undefined}
        onClick={() => setOpen((o) => !o)}
      >
        <ListFilter size={15} className={project === undefined ? undefined : "text-accent"} />
      </IconButton>
      {open && (
        <div
          role="radiogroup"
          aria-label={title}
          className="absolute inset-x-2 top-full z-20 -mt-1 max-h-72 overflow-y-auto rounded-lg border border-line bg-panel p-1 shadow-lg shadow-shade"
        >
          {options.map((o) => (
            <button
              key={String(o.value)}
              type="button"
              role="radio"
              aria-checked={o.value === project}
              onClick={() => {
                useSidebar.getState().setProject(o.value);
                setOpen(false);
              }}
              className="flex h-7 w-full items-center gap-2 rounded-md px-2 text-left text-[12.5px] text-text hover:bg-hover"
            >
              <span className="flex w-4 shrink-0 justify-center text-muted">{o.icon}</span>
              <span className="min-w-0 flex-1 truncate">{o.label}</span>
              {o.value === project && <Check size={13} className="shrink-0 text-accent" />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** Threads at the bottom of the list, under a line with their number that opens and closes them. */
function Group({
  label,
  hint,
  count,
  open,
  onToggle,
  className,
  children,
}: {
  label: string;
  hint?: string;
  count: number;
  open: boolean;
  onToggle: () => void;
  className: string;
  children: ReactNode;
}) {
  return (
    <section className={cx("flex min-h-8 flex-col pb-1", className)}>
      <button
        type="button"
        title={hint}
        aria-expanded={open}
        onClick={onToggle}
        className="mx-2 flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2 text-[11.5px] text-muted hover:text-text"
      >
        <span className="mr-auto">{label}</span>
        <span className="tabular-nums">{count}</span>
        <ChevronRight size={12} className={cx("transition-transform", open && "rotate-90")} />
      </button>
      {open && <div className="min-h-0 space-y-1 overflow-y-auto px-2">{children}</div>}
    </section>
  );
}

function ThreadRow({
  thread,
  project,
  active,
  needsUser,
  now,
}: {
  thread: ThreadSummary;
  project?: Project;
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
  const { worktree, model, status } = thread;

  async function remove(event: MouseEvent) {
    event.stopPropagation();
    // Also asks whether the thread's worktree goes with it.
    const choice = await confirmThreadDelete(thread, title);
    if (choice) await deleteThread(thread.id, choice.removeWorktree);
  }

  return (
    <div
      role="button"
      tabIndex={0}
      aria-current={active || undefined}
      onClick={() => void select(thread.id)}
      // Not the Enter that presses the delete button, inside.
      onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && void select(thread.id)}
      className={cx(
        "group cursor-default rounded-lg px-2 py-2 outline-none focus-visible:ring-1 focus-visible:ring-muted",
        active ? "bg-elev" : "hover:bg-hover/70",
      )}
    >
      <div className="flex h-4 items-center gap-1.5 text-[11px] text-muted">
        {project ? (
          <ProjectBadge name={project.name} />
        ) : (
          <span className="flex w-4 shrink-0 justify-center">
            <SquareDashed size={13} />
          </span>
        )}
        <span className="min-w-0 truncate">{project?.name ?? t("chat.noProject")}</span>
        <ThreadState thread={thread} needsUser={needsUser} fresh={fresh} now={now} />
      </div>
      <div className={cx("mt-1 truncate text-[12.5px] text-text", (active || fresh) && "font-medium")}>{title}</div>
      <div className="mt-0.5 flex h-4 items-center gap-1 text-[10.5px] text-muted">
        {worktree && <FolderGit2 size={11} className="shrink-0" />}
        <span
          title={worktree && t("worktree.badgeTitle", { branch: worktree.branch })}
          className="min-w-0 truncate"
        >
          {worktree?.branch ?? model?.model ?? "—"}
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-1 pl-1">
          <BackgroundBadge threadId={thread.id} />
          <button
            type="button"
            title={t("sidebar.deleteThread")}
            onClick={(e) => void remove(e)}
            className="hidden rounded p-0.5 text-muted group-hover:block group-focus-visible:block group-has-focus-visible:block hover:text-red-400"
          >
            <Trash2 size={12} />
          </button>
          {status === "error" || status === "stopped" ? (
            <StatusIcon status={status} size={13} />
          ) : (
            model && <ModelIcon model={model.model} />
          )}
        </span>
      </div>
    </div>
  );
}

/** At the end of a thread's first line: what it is doing, or when it last did something. */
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
  const className = "ml-auto flex shrink-0 items-center gap-1";
  if (needsUser) {
    // A change or a command waits for the user: the one status worth catching the eye.
    return (
      <span title={t("files.needsYouHint")} className={cx(className, "text-accent")}>
        <span className="size-1.5 rounded-full bg-accent" />
        <span>{t("files.needsYou")}</span>
        <Elapsed since={thread.updatedAt} />
      </span>
    );
  }
  if (thread.status === "working") {
    return (
      <span className={className}>
        <CircleDashed size={12} className="animate-spin text-accent" />
        <span>{t("sidebar.working")}</span>
        <Elapsed since={thread.updatedAt} />
      </span>
    );
  }
  if (fresh) {
    return (
      <span className={cx(className, "text-emerald-400")}>
        <CircleCheck size={12} />
        {t("chat.statusDone")}
      </span>
    );
  }
  return <span className={className}>{ago(thread.updatedAt, now)}</span>;
}

const VIEWS: { view: View; label: Key; Icon: LucideIcon }[] = [
  { view: "settings", label: "sidebar.settings", Icon: Settings },
  { view: "hub", label: "sidebar.models", Icon: Boxes },
  { view: "runtimes", label: "sidebar.runtimes", Icon: Server },
];

/** The other views, the model servers and the update: icons, named by their tooltips. */
function Footer() {
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const { t } = useT();
  return (
    <div className="flex h-11 shrink-0 items-center gap-0.5 px-2">
      <nav className="flex shrink-0 gap-0.5">
        {VIEWS.map(({ view: target, label, Icon }) => (
          <IconButton
            key={target}
            title={t(label)}
            aria-label={t(label)}
            aria-current={view === target ? "page" : undefined}
            className={view === target ? "bg-elev" : undefined}
            onClick={() => setView(target)}
          >
            <Icon size={15} className={view === target ? "text-accent" : undefined} />
          </IconButton>
        ))}
      </nav>
      <ServerStatus />
      <UpdateIndicator />
    </div>
  );
}

function ServerStatus() {
  const endpoints = useApp((s) => s.endpoints);
  const discovering = useApp((s) => s.discovering);
  const discover = useApp((s) => s.discover);
  const { t, tn } = useT();
  const online = endpoints.filter((e) => e.online);
  const models = online.reduce((n, e) => n + e.models.length, 0);

  return (
    <div className="flex min-w-0 flex-1 items-center gap-1.5 pl-1.5 text-[11px] text-muted">
      <span className={cx("size-1.5 shrink-0 rounded-full", online.length ? "bg-emerald-400" : "bg-faint")} />
      <span
        title={
          online.length
            ? online.map((e) => `${e.endpoint.name} · ${tn("chat.models", e.models.length)}`).join("\n")
            : t("sidebar.noServersHint")
        }
        className="min-w-0 truncate"
      >
        {online.length ? tn("chat.models", models) : t(discovering ? "sidebar.discovering" : "sidebar.noServers")}
      </span>
      <IconButton className="size-6" title={t("sidebar.scan")} aria-label={t("sidebar.scan")} onClick={() => void discover()}>
        <RefreshCw size={12} className={discovering ? "animate-spin" : undefined} />
      </IconButton>
    </div>
  );
}

/** A new version of Djinio is out: shows its card again after "Later", or puts it away. */
function UpdateIndicator() {
  const version = useUpdates((s) => s.available?.version);
  const installing = useUpdates((s) => s.installing !== null);
  const shown = useUpdates(cardVisible);
  const { t } = useT();
  if (!version) return null;
  const title = t("updates.available", { version });
  return (
    <IconButton
      title={title}
      aria-label={title}
      aria-expanded={shown}
      onClick={() => {
        if (installing) return; // its progress stays in sight
        if (shown) useUpdates.getState().dismiss();
        else useUpdates.setState({ dismissed: null });
      }}
    >
      <CircleArrowUp size={16} className="text-accent" />
    </IconButton>
  );
}
