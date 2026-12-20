import { FolderPlus, PanelRight } from "lucide-react";
import { useApp } from "../lib/store";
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

  const projectId = selectedId ? (thread?.projectId ?? summary?.projectId) : draftProjectId;
  const project = projects.find((p) => p.id === projectId);
  const title = selectedId ? (thread?.title ?? summary?.title) : "Nouveau fil";

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-2 px-5">
        {project && <ProjectBadge name={project.name} />}
        <span className="shrink-0 text-muted">{project?.name ?? "Sans projet"}</span>
        <span className="text-faint">/</span>
        <span className="truncate font-medium">{title}</span>
        <IconButton
          className={cx("ml-auto", showPanel && "text-text")}
          title={showPanel ? "Masquer le panneau" : "Afficher le panneau"}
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
        <h1 className="mt-4 text-xl font-semibold tracking-tight">Nouveau fil</h1>
        <p className="mt-1.5 text-muted">
          Discute avec un modèle open-weight qui tourne sur ta machine. Il reçoit la date du jour
          et le contexte du projet à chaque message.
        </p>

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
            Sans projet
          </button>
          <button type="button" className={chip(false)} onClick={() => void pickProject()}>
            <FolderPlus size={13} />
            Ajouter un projet
          </button>
        </div>

        {!hasModels && !discovering && (
          <div className="mx-auto mt-8 max-w-md rounded-xl border border-line bg-panel p-4 text-left text-[12.5px] leading-relaxed text-muted">
            <p className="font-medium text-text">Aucun modèle détecté</p>
            <p className="mt-1">
              LampixIA cherche Ollama (port 11434), LM Studio (1234), llama.cpp (8080) et vLLM
              (8000) sur ta machine. Avec Ollama par exemple :
            </p>
            <pre className="selectable mt-2 rounded-lg bg-bg px-3 py-2 font-mono text-[12px] text-text">
              ollama pull &lt;modèle&gt;{"\n"}ollama serve
            </pre>
            <p className="mt-2">Puis clique sur ⟳ en bas de la barre latérale.</p>
          </div>
        )}
      </div>
    </div>
  );
}
