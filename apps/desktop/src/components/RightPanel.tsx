import { ask } from "@tauri-apps/plugin-dialog";
import {
  Clock,
  FileDiff,
  Folder,
  GitBranch,
  RefreshCw,
  SquareArrowOutUpRight,
  X,
} from "lucide-react";
import { type ReactNode, useCallback, useEffect, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { duration, longDate } from "../lib/format";
import { useApp } from "../lib/store";
import type { RepoInfo, ThreadStatus } from "../lib/types";
import { IconButton, StatusIcon, useNow } from "./ui";

export function RightPanel() {
  const selectedId = useApp((s) => s.selectedId);
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  const draftProjectId = useApp((s) => s.draftProjectId);
  const projects = useApp((s) => s.projects);
  const removeProject = useApp((s) => s.removeProject);
  const notify = useApp((s) => s.notify);
  const { t } = useT();

  const projectId = selectedId ? thread?.projectId : draftProjectId;
  const project = projects.find((p) => p.id === projectId);

  async function remove() {
    if (!project) return;
    const confirmed = await ask(t("panel.removeConfirm", { name: project.name }), {
      title: "LampixIA",
      kind: "warning",
      okLabel: t("panel.remove"),
      cancelLabel: t("common.cancel"),
    });
    if (confirmed) await removeProject(project.id);
  }

  return (
    <aside className="w-[290px] shrink-0 overflow-y-auto py-3 pr-3">
      <div className="divide-y divide-line rounded-xl border border-line bg-panel text-[12.5px]">
        <Section>
          {project ? (
            <>
              <Row icon={<Folder size={14} />} title={project.path}>
                <span className="truncate">{project.name}</span>
                <IconButton
                  className="ml-auto size-6"
                  title={t("panel.removeProject")}
                  onClick={() => void remove()}
                >
                  <X size={13} />
                </IconButton>
              </Row>
              <Row
                icon={<SquareArrowOutUpRight size={14} />}
                onClick={() => api.openInEditor(project.id).catch(notify)}
              >
                {t("panel.openInEditor")}
              </Row>
            </>
          ) : (
            <Row icon={<Folder size={14} />}>
              <span className="text-faint">{t("panel.noProject")}</span>
            </Row>
          )}
        </Section>

        {project && <GitSection projectId={project.id} status={thread?.status} />}

        <ContextSection />

        {thread && <RunsSection />}
      </div>
    </aside>
  );
}

function GitSection({ projectId, status }: { projectId: string; status?: ThreadStatus }) {
  const notify = useApp((s) => s.notify);
  const [repo, setRepo] = useState<RepoInfo | null>(null);
  const [loading, setLoading] = useState(false);
  const { t, tn } = useT();

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      setRepo(await api.repoInfo(projectId));
    } catch (error) {
      notify(error);
    } finally {
      setLoading(false);
    }
  }, [projectId, notify]);

  // Also refreshed when a run ends: the user may have changed files meanwhile.
  useEffect(() => {
    void refresh();
  }, [refresh, status]);

  return (
    <Section
      title="Git"
      action={
        <IconButton className="size-6" title={t("common.refresh")} onClick={() => void refresh()}>
          <RefreshCw size={12} className={loading ? "animate-spin" : undefined} />
        </IconButton>
      }
    >
      {repo && !repo.isRepo && (
        <Row icon={<GitBranch size={14} />}>
          <span className="text-faint">{t("panel.notRepo")}</span>
        </Row>
      )}
      {repo?.isRepo && (
        <>
          <Row icon={<GitBranch size={14} />}>
            <span className="truncate">{repo.branch}</span>
          </Row>
          <Row icon={<FileDiff size={14} />}>
            {t("panel.changes")}
            <span className="ml-auto font-mono text-[11.5px]">
              <span className="text-emerald-400">+{repo.added}</span>{" "}
              <span className="text-red-400">−{repo.removed}</span>
            </span>
          </Row>
          {(repo.files > 0 || repo.untracked > 0) && (
            <p className="px-2.5 pb-1 text-[11px] text-faint">
              {tn("panel.filesChanged", repo.files)}
              {repo.untracked > 0 && ` · ${tn("panel.untracked", repo.untracked)}`}
            </p>
          )}
        </>
      )}
    </Section>
  );
}

/** Shows what the model is told about "now" (see lampix-core/src/context.rs). */
function ContextSection() {
  const now = useNow(30_000);
  const { t } = useT();
  return (
    <Section title={t("panel.context")}>
      <Row icon={<Clock size={14} />}>
        <span className="first-letter:uppercase">{longDate(now)}</span>
      </Row>
    </Section>
  );
}

function RunsSection() {
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  const now = useNow(1000);
  const { t, tn } = useT();
  if (!thread) return null;

  const answers = thread.messages.filter((m) => m.role === "assistant");
  const last = answers.at(-1);
  const running = thread.status === "working";

  return (
    <Section
      title={`${t("panel.lineage")} · ${running ? t("panel.oneInProgress") : tn("panel.answers", answers.length)}`}
    >
      {answers.length === 0 && (
        <p className="px-2.5 py-1 text-[12px] text-faint">{t("panel.noAnswers")}</p>
      )}
      {answers
        .slice()
        .reverse()
        .map((m) => {
          const live = running && m.id === last?.id;
          const status: ThreadStatus = live
            ? "working"
            : m.error
              ? "error"
              : m.content
                ? "done"
                : "stopped";
          const time = live ? now - m.createdAt : m.durationMs;
          return (
            <Row key={m.id} icon={<StatusIcon status={status} />}>
              <span className="truncate">{m.model?.model ?? t("panel.model")}</span>
              {time !== undefined && (
                <span className="ml-auto shrink-0 text-[11px] text-faint">
                  {duration(Math.max(0, time))}
                </span>
              )}
            </Row>
          );
        })}
    </Section>
  );
}

function Section({
  title,
  action,
  children,
}: {
  title?: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="p-1.5">
      {title && (
        <div className="flex h-7 items-center px-2.5 text-[11px] text-faint">
          {title}
          {action && <span className="ml-auto">{action}</span>}
        </div>
      )}
      {children}
    </section>
  );
}

function Row({
  icon,
  title,
  onClick,
  children,
}: {
  icon: ReactNode;
  title?: string;
  onClick?: () => void;
  children: ReactNode;
}) {
  const className =
    "flex h-8 w-full min-w-0 items-center gap-2.5 rounded-md px-2.5 text-left text-text";
  const content = (
    <>
      <span className="flex w-4 shrink-0 justify-center text-muted">{icon}</span>
      {children}
    </>
  );
  return onClick ? (
    <button type="button" title={title} onClick={onClick} className={`${className} hover:bg-hover`}>
      {content}
    </button>
  ) : (
    <div title={title} className={className}>
      {content}
    </div>
  );
}
