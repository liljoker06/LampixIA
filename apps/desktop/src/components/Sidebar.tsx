import { ask } from "@tauri-apps/plugin-dialog";
import { Boxes, FolderPlus, MessagesSquare, RefreshCw, Search, Server, Settings, SquarePen, Trash2 } from "lucide-react";
import type { MouseEvent, ReactNode } from "react";
import { type Key, useT } from "../i18n";
import { ago } from "../lib/format";
import { type View, threadTitle, useApp } from "../lib/store";
import { cardVisible, useUpdates } from "../lib/updates";
import { TasksTray } from "./Tasks";
import { UpdateCard } from "./UpdateCard";
import type { Project, ThreadSummary } from "../lib/types";
import { IconButton, ProjectBadge, StatusIcon, cx, useNow } from "./ui";

export function Sidebar() {
  const threads = useApp((s) => s.threads);
  const projects = useApp((s) => s.projects);
  const search = useApp((s) => s.search);
  const setSearch = useApp((s) => s.setSearch);
  const newDraft = useApp((s) => s.newDraft);
  const pickProject = useApp((s) => s.pickProject);
  const now = useNow(30_000);
  const updateCard = useUpdates(cardVisible);
  const { t } = useT();

  const projectById = new Map(projects.map((p) => [p.id, p]));
  const query = search.trim().toLowerCase();
  // Matches the title as shown, so "New thread" finds untitled threads.
  const visible = threads.filter((thread) => {
    if (!query) return true;
    const projectName = thread.projectId ? projectById.get(thread.projectId)?.name : undefined;
    return (
      threadTitle(thread.title, t).toLowerCase().includes(query) ||
      !!projectName?.toLowerCase().includes(query)
    );
  });
  const working = visible.filter((t) => t.status === "working");
  const settled = visible.filter((t) => t.status !== "working");
  const row = (thread: ThreadSummary) => (
    <ThreadRow
      key={thread.id}
      thread={thread}
      project={thread.projectId ? projectById.get(thread.projectId) : undefined}
      now={now}
    />
  );

  return (
    <aside className="flex w-[268px] shrink-0 flex-col border-r border-line bg-panel">
      <div className="flex h-12 shrink-0 items-center gap-2.5 px-4">
        <img src="/logo.svg" alt="" className="size-5" />
        <span className="text-[13.5px] font-semibold tracking-tight">LampixIA</span>
      </div>

      <Nav />

      <div className="flex items-center gap-0.5 px-2.5 pb-2">
        <label className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1.5 text-muted focus-within:bg-hover hover:bg-hover">
          <Search size={14} className="shrink-0" />
          <input
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("sidebar.search")}
            className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-muted"
          />
        </label>
        <IconButton title={t("chat.addProject")} onClick={() => void pickProject()}>
          <FolderPlus size={15} />
        </IconButton>
        <IconButton title={t("sidebar.newThread")} onClick={() => newDraft()}>
          <SquarePen size={15} />
        </IconButton>
      </div>

      <div className="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2 pb-2">
        {settled.map(row)}
        {threads.length === 0 && (
          <p className="px-3 py-6 text-center text-[12px] leading-relaxed text-faint">
            {t("sidebar.empty")}
            <br />
            {t("sidebar.emptyHint")}
          </p>
        )}
        {threads.length > 0 && visible.length === 0 && (
          <p className="px-3 py-6 text-center text-[12px] text-faint">{t("sidebar.noResults")}</p>
        )}
      </div>

      {working.length > 0 && (
        <div className="border-t border-line px-2 py-2">
          <div className="flex items-center justify-between px-2.5 pb-1 text-[11px] text-muted">
            <span>{t("chat.statusWorking")}</span>
            <span>{working.length}</span>
          </div>
          <div className="space-y-0.5">{working.map(row)}</div>
        </div>
      )}

      {updateCard && (
        <div className="px-2 pb-2">
          <UpdateCard />
        </div>
      )}
      <TasksTray />
      <ServerStatus />
    </aside>
  );
}

const NAV: { view: View; label: Key; icon: ReactNode }[] = [
  { view: "threads", label: "sidebar.threads", icon: <MessagesSquare size={14} /> },
  { view: "hub", label: "sidebar.models", icon: <Boxes size={14} /> },
  { view: "runtimes", label: "sidebar.runtimes", icon: <Server size={14} /> },
  { view: "settings", label: "sidebar.settings", icon: <Settings size={14} /> },
];

function Nav() {
  const view = useApp((s) => s.view);
  const setView = useApp((s) => s.setView);
  const { t } = useT();
  return (
    <nav className="space-y-0.5 px-2 pb-2">
      {NAV.map((item) => (
        <button
          key={item.view}
          type="button"
          aria-current={view === item.view ? "page" : undefined}
          onClick={() => setView(item.view)}
          className={cx(
            "flex h-8 w-full items-center gap-2.5 rounded-md px-2.5 text-left text-[13px] transition-colors",
            view === item.view ? "bg-elev text-text" : "text-muted hover:bg-hover/70 hover:text-text",
          )}
        >
          <span className={view === item.view ? "text-accent" : undefined}>{item.icon}</span>
          {t(item.label)}
        </button>
      ))}
    </nav>
  );
}

function ThreadRow({
  thread,
  project,
  now,
}: {
  thread: ThreadSummary;
  project?: Project;
  now: number;
}) {
  const active = useApp((s) => s.view === "threads" && s.selectedId === thread.id);
  const select = useApp((s) => s.select);
  const deleteThread = useApp((s) => s.deleteThread);
  const { t } = useT();
  const title = threadTitle(thread.title, t);

  async function remove(event: MouseEvent) {
    event.stopPropagation();
    const confirmed = await ask(t("sidebar.deleteConfirm", { title }), {
      title: "LampixIA",
      kind: "warning",
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
    });
    if (confirmed) await deleteThread(thread.id);
  }

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={() => void select(thread.id)}
      onKeyDown={(e) => e.key === "Enter" && void select(thread.id)}
      className={cx(
        "group cursor-default rounded-lg px-2.5 py-2 outline-none focus-visible:ring-1 focus-visible:ring-line",
        active ? "bg-elev" : "hover:bg-hover/70",
      )}
    >
      <div className="flex items-center gap-1.5 text-[11px] text-muted">
        {project && <ProjectBadge name={project.name} />}
        <span className="truncate">{project?.name ?? t("chat.noProject")}</span>
        <span className="ml-auto shrink-0 text-faint">{ago(thread.updatedAt, now)}</span>
      </div>
      <div className="mt-1 truncate text-[13px] text-text">{title}</div>
      <div className="mt-0.5 flex h-4 items-center gap-1.5 text-[11px] text-faint">
        <span className="truncate">{thread.model?.model ?? "—"}</span>
        <span className="ml-auto flex items-center gap-1">
          <button
            type="button"
            title={t("sidebar.deleteThread")}
            onClick={(e) => void remove(e)}
            className="hidden rounded p-0.5 text-faint hover:text-red-400 group-hover:block"
          >
            <Trash2 size={12} />
          </button>
          <StatusIcon status={thread.status} size={12} />
        </span>
      </div>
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
    <div className="flex items-center gap-2 border-t border-line py-2 pr-2 pl-4 text-[11px] text-muted">
      <span
        className={cx("size-1.5 shrink-0 rounded-full", online.length ? "bg-emerald-400" : "bg-faint")}
      />
      <span className="min-w-0 flex-1 truncate">
        {online.length
          ? `${online.map((e) => e.endpoint.name).join(", ")} · ${tn("chat.models", models)}`
          : discovering
            ? t("sidebar.discovering")
            : t("sidebar.noServers")}
      </span>
      <IconButton title={t("sidebar.scan")} onClick={() => void discover()}>
        <RefreshCw size={13} className={discovering ? "animate-spin" : undefined} />
      </IconButton>
    </div>
  );
}
