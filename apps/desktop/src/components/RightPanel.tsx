import { ask } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  Clock,
  FileDiff,
  Folder,
  FolderGit2,
  FolderOpen,
  GitBranch,
  GitCommitHorizontal,
  RefreshCw,
  SquareArrowOutUpRight,
  X,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { useAgents } from "../lib/agents";
import { api } from "../lib/api";
import { duration, longDate } from "../lib/format";
import { rootOf } from "../lib/lineage";
import { useApp } from "../lib/store";
import type { Project, RepoInfo, Thread, ThreadStatus } from "../lib/types";
import { AgentsMap, PanelTabs } from "./AgentsMap";
import { BackgroundSection } from "./Background";
import { Expand, ModelIcon, Row, Section } from "./panel";
import { IconButton, StatusIcon, useNow } from "./ui";
import { Counts, WorktreeSection, WorktreeSetup } from "./Worktree";

/** The card at the right of a thread: the thread itself, or every agent at work. */
export function RightPanel() {
  const tab = useAgents((s) => s.tab);
  return (
    <aside className="thread-panel w-[264px] overflow-y-auto pt-1 pr-3 pb-3 pl-1.5">
      <div className="divide-y divide-line rounded-xl border border-line bg-panel text-[12.5px] shadow-md shadow-shade">
        <PanelTabs />
        {tab === "agents" ? <AgentsMap /> : <ThreadSide />}
      </div>
    </aside>
  );
}

/** The open thread: its project, its branch and changes, its answers. */
function ThreadSide() {
  const selectedId = useApp((s) => s.selectedId);
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  // Where the thread works: a sub-agent has no place of its own, it works in the one of the
  // user's thread that started it.
  const rootId = useApp((s) => rootOf(s.threads, s.selectedId)?.id);
  const place = useApp((s) => (rootId ? s.details[rootId] : undefined));
  const peek = useApp((s) => s.peek);
  const draftProjectId = useApp((s) => s.draftProjectId);
  const projects = useApp((s) => s.projects);
  const { t } = useT();

  // The open thread itself is read when it opens.
  useEffect(() => {
    if (rootId && rootId !== selectedId) void peek(rootId);
  }, [rootId, selectedId, peek]);

  const projectId = selectedId ? thread?.projectId : draftProjectId;
  const project = projects.find((p) => p.id === projectId);
  const { repo, loading, refresh } = useRepo(project?.id, thread?.status);
  const worktree = place?.worktree;

  return (
    <>
      <Section>
        {project ? (
          <>
            <ProjectRows key={project.id} project={project} thread={place} />
            {thread && !thread.parent && !worktree && repo?.isRepo && <WorktreeSetup thread={thread} />}
          </>
        ) : (
          <Row icon={<Folder size={14} />}>
            <span className="text-muted">{t("panel.noProject")}</span>
          </Row>
        )}
      </Section>

      {project && place && worktree ? (
        <WorktreeSection
          key={place.id}
          thread={place}
          worktree={worktree}
          checkout={repo}
          onRepoChanged={() => void refresh()}
        />
      ) : (
        project && repo && <CheckoutSection repo={repo} loading={loading} refresh={refresh} />
      )}

      {rootId && <BackgroundSection threadId={rootId} />}
      {thread && <RunsSection thread={thread} />}
      <ContextSection />
    </>
  );
}

/** What git says of the project's folder, read again when an answer ends: files may have changed. */
function useRepo(projectId: string | undefined, status: ThreadStatus | undefined) {
  const notify = useApp((s) => s.notify);
  const [read, setRead] = useState<{ projectId: string; repo: RepoInfo } | null>(null);
  const [loading, setLoading] = useState(false);
  const latest = useRef(0);

  const refresh = useCallback(async () => {
    const mine = ++latest.current; // an older answer arriving late is dropped
    if (!projectId) return setLoading(false);
    setLoading(true);
    try {
      const repo = await api.repoInfo(projectId);
      if (mine === latest.current) setRead({ projectId, repo });
    } catch (error) {
      if (mine === latest.current) notify(error);
    } finally {
      if (mine === latest.current) setLoading(false);
    }
  }, [projectId, notify]);

  useEffect(() => {
    void refresh();
  }, [refresh, status]);

  return { repo: read && read.projectId === projectId ? read.repo : null, loading, refresh };
}

/** The project, with its folder one click away, then the editor. */
function ProjectRows({ project, thread }: { project: Project; thread?: Thread }) {
  const removeProject = useApp((s) => s.removeProject);
  const notify = useApp((s) => s.notify);
  const [choosing, setChoosing] = useState(false);
  const { t } = useT();
  const worktree = thread?.worktree;

  const openProject = () => api.openInEditor(project.id).catch(notify);
  const openWorktree = () => thread && api.worktreeOpenInEditor(thread.id).catch(notify);

  async function remove() {
    const confirmed = await ask(t("panel.removeConfirm", { name: project.name }), {
      title: "Djinio",
      kind: "warning",
      okLabel: t("panel.remove"),
      cancelLabel: t("common.cancel"),
    });
    if (confirmed) await removeProject(project.id);
  }

  return (
    <>
      <Row
        icon={<Folder size={14} />}
        title={project.path}
        action={
          <>
            <IconButton
              className="size-6 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
              title={t("panel.removeProject")}
              onClick={() => void remove()}
            >
              <X size={13} />
            </IconButton>
            <IconButton
              className="size-6"
              title={t("panel.showFolder")}
              onClick={() => revealItemInDir(project.path).catch(notify)}
            >
              <FolderOpen size={13} />
            </IconButton>
          </>
        }
      >
        <span className="truncate font-medium">{project.name}</span>
      </Row>
      {/* Where the thread works: its worktree when it has one, and the project one click further. */}
      <Row
        icon={<SquareArrowOutUpRight size={14} />}
        title={worktree?.path ?? project.path}
        onClick={() => void (worktree ? openWorktree() : openProject())}
        action={
          worktree && (
            <Expand open={choosing} title={t("panel.chooseFolder")} onClick={() => setChoosing((open) => !open)} />
          )
        }
      >
        {t("panel.openInEditor")}
      </Row>
      {worktree && choosing && (
        <div className="pl-4">
          <Row icon={<FolderGit2 size={13} />} title={worktree.path} onClick={() => void openWorktree()}>
            {t("worktree.title")}
          </Row>
          <Row icon={<Folder size={13} />} title={project.path} onClick={() => void openProject()}>
            {t("panel.projectFolder")}
          </Row>
        </div>
      )}
    </>
  );
}

/** The branch and the changes of the project's folder, for a thread that works in it. */
function CheckoutSection({
  repo,
  loading,
  refresh,
}: {
  repo: RepoInfo;
  loading: boolean;
  refresh: () => Promise<void>;
}) {
  const { t, tn } = useT();
  return (
    <Section>
      <Row
        icon={<GitBranch size={14} />}
        action={
          <IconButton className="size-6" title={t("common.refresh")} onClick={() => void refresh()}>
            <RefreshCw size={12} className={loading ? "animate-spin" : undefined} />
          </IconButton>
        }
      >
        {repo.isRepo ? (
          <span className="truncate">{repo.branch ?? "—"}</span>
        ) : (
          <span className="truncate text-muted">{t("panel.notRepo")}</span>
        )}
      </Row>
      {repo.isRepo && (
        <>
          {/* Djinio never commits in the user's own folder. */}
          <Row icon={<GitCommitHorizontal size={14} />} title={t("panel.commitNeedsWorktree")} disabled onClick={() => {}}>
            {t("worktree.commit")}
          </Row>
          <Row icon={<FileDiff size={14} />}>
            {t("panel.changes")}
            <Counts added={repo.added} removed={repo.removed} />
          </Row>
          {(repo.files > 0 || repo.untracked > 0) && (
            <p className="px-2 pb-1 text-[11px] text-muted">
              {tn("panel.filesChanged", repo.files)}
              {repo.untracked > 0 && ` · ${tn("panel.untracked", repo.untracked)}`}
            </p>
          )}
        </>
      )}
    </Section>
  );
}

/** The answers of the thread, the latest first: which model wrote each, and in how long. */
function RunsSection({ thread }: { thread: Thread }) {
  const now = useNow(1000);
  const { t, tn } = useT();

  const answers = thread.messages.filter((m) => m.role === "assistant");
  const last = answers.at(-1);
  const running = thread.status === "working" ? 1 : 0; // one answer at a time in a thread

  return (
    <Section
      title={`${t("panel.lineage")} · ${running ? tn("panel.running", running) : tn("panel.answers", answers.length)}`}
    >
      {answers.length === 0 && <p className="px-2 py-1 text-[12px] text-muted">{t("panel.noAnswers")}</p>}
      <div className="max-h-[40vh] overflow-y-auto">
        {answers
          .slice()
          .reverse()
          .map((m) => {
            const live = running > 0 && m.id === last?.id;
            const cut: ThreadStatus | null = live
              ? null
              : m.error
                ? "error"
                : m.content || m.pictures?.length
                  ? null
                  : "stopped";
            const time = live ? Math.floor(Math.max(0, now - m.createdAt) / 1000) * 1000 : m.durationMs;
            const model = m.model?.model ?? t("panel.model");
            return (
              <Row key={m.id} icon={<ModelIcon model={model} status={live ? "working" : undefined} />}>
                <span className="min-w-0 truncate">{model}</span>
                <span className="ml-auto flex shrink-0 items-center gap-1.5 text-[11px] text-muted tabular-nums">
                  {cut && <StatusIcon status={cut} size={12} />}
                  {time !== undefined && duration(Math.max(0, time))}
                </span>
              </Row>
            );
          })}
      </div>
    </Section>
  );
}

/** What the model is told about "now" (see djinio-core/src/context.rs). */
function ContextSection() {
  const now = useNow(30_000);
  const { t } = useT();
  return (
    <p title={t("panel.context")} className="flex items-start gap-1.5 px-3 py-2 text-[10.5px] leading-4 text-muted">
      <Clock size={12} className="mt-0.5 shrink-0" aria-label={t("panel.context")} />
      <span className="first-letter:uppercase">{longDate(now)}</span>
    </p>
  );
}
