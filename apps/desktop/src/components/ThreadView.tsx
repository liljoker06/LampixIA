import { FolderPlus, PanelRight } from "lucide-react";
import { useT } from "../i18n";
import { threadTitle, useApp } from "../lib/store";
import { Composer } from "./Composer";
import { MessageList } from "./Messages";
import { IconButton, ProjectBadge, cx } from "./ui";

export function ThreadView() {
  const selectedId = useApp((s) => s.selectedId);
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  const summary = useApp((s) => s.threads.find((t) => t.id === s.selectedId));
  const draftProjectId = useApp((s) => s.draftProjectId);
  const projects = useApp((s) => s.projects);
  const showPanel = useApp((s) => s.showPanel);
  const togglePanel = useApp((s) => s.togglePanel);
  const { t } = useT();

  const projectId = selectedId ? (thread?.projectId ?? summary?.projectId) : draftProjectId;
  const project = projects.find((p) => p.id === projectId);
  const savedTitle = thread?.title ?? summary?.title;
  const title = !selectedId
    ? t("chat.newThread")
    : savedTitle !== undefined
      ? threadTitle(savedTitle, t)
      : undefined;

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-2 px-5">
        {project && <ProjectBadge name={project.name} />}
        <span className="shrink-0 text-muted">{project?.name ?? t("chat.noProject")}</span>
        <span className="text-faint">/</span>
        <span className="truncate font-medium">{title}</span>
        <IconButton
          className={cx("ml-auto", showPanel && "text-text")}
          title={showPanel ? t("chat.hidePanel") : t("chat.showPanel")}
          onClick={togglePanel}
        >
          <PanelRight size={15} />
        </IconButton>
      </header>

      {selectedId ? (
        thread ? (
          <MessageList thread={thread} />
        ) : (
          <div className="flex-1" />
        )
      ) : (
        <DraftIntro />
      )}

      <Composer />
    </main>
  );
}

function DraftIntro() {
  const projects = useApp((s) => s.projects);
  const draftProjectId = useApp((s) => s.draftProjectId);
  const newDraft = useApp((s) => s.newDraft);
  const pickProject = useApp((s) => s.pickProject);
  const endpoints = useApp((s) => s.endpoints);
  const discovering = useApp((s) => s.discovering);
  const { t } = useT();
  const hasModels = endpoints.some((e) => e.online && e.models.length > 0);

  const chip = (active: boolean) =>
    cx(
      "flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-[12px] transition-colors",
      active
        ? "border-accent/50 bg-accent/10 text-text"
        : "border-line text-muted hover:bg-hover hover:text-text",
    );

  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center overflow-y-auto px-6">
      <div className="w-full max-w-xl text-center">
        <img src="/logo.svg" alt="" className="mx-auto size-12" />
        <h1 className="mt-4 text-xl font-semibold tracking-tight">{t("chat.newThread")}</h1>
        <p className="mt-1.5 text-muted">{t("chat.intro")}</p>

        <div className="mt-6 flex flex-wrap justify-center gap-2">
          {projects.map((p) => (
            <button
              key={p.id}
              type="button"
              title={p.path}
              className={chip(p.id === draftProjectId)}
              onClick={() => newDraft(p.id)}
            >
              <ProjectBadge name={p.name} />
              {p.name}
            </button>
          ))}
          <button
            type="button"
            className={chip(draftProjectId === null)}
            onClick={() => newDraft(null)}
          >
            {t("chat.noProject")}
          </button>
          <button type="button" className={chip(false)} onClick={() => void pickProject()}>
            <FolderPlus size={13} />
            {t("chat.addProject")}
          </button>
        </div>

        {!hasModels && !discovering && (
          <div className="mx-auto mt-8 max-w-md rounded-xl border border-line bg-panel p-4 text-left text-[12.5px] leading-relaxed text-muted">
            <p className="font-medium text-text">{t("chat.noModelsTitle")}</p>
            <p className="mt-1">{t("chat.noModelsBody")}</p>
            <pre className="selectable mt-2 rounded-lg bg-bg px-3 py-2 font-mono text-[12px] text-text">
              ollama pull &lt;{t("chat.pullPlaceholder")}&gt;{"\n"}ollama serve
            </pre>
            <p className="mt-2">{t("chat.noModelsThen")}</p>
          </div>
        )}
      </div>
    </div>
  );
}
