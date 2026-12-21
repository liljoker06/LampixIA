import { Boxes, Check, CircleDashed, CornerLeftUp, Download, FolderPlus, PanelRight, Play } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { useT } from "../i18n";
import { useArtifacts } from "../lib/artifacts";
import { useEngines } from "../lib/engines";
import { CONTEXTS, useHub } from "../lib/hub";
import { idleKey, parentOf, rootOf } from "../lib/lineage";
import { makesPictures } from "../lib/picture";
import { threadTitle, useApp } from "../lib/store";
import type { LocalModel } from "../lib/types";
import { Composer } from "./Composer";
import { Button, progressText } from "./controls";
import { MessageList } from "./Messages";
import { IconButton, ProjectBadge, cx } from "./ui";
import { BranchBadge } from "./Worktree";

/** The open thread, or a new one; `panel` floats at its right, under the header. */
export function ThreadView({ panel }: { panel?: ReactNode }) {
  const selectedId = useApp((s) => s.selectedId);
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  const summary = useApp((s) => s.threads.find((t) => t.id === s.selectedId));
  const parent = useApp((s) => parentOf(s.threads, s.selectedId));
  // A sub-agent with nothing to show yet.
  const idle = useApp((s) => {
    const open = s.threads.find((t) => t.id === s.selectedId);
    return open ? idleKey(s.threads, open) : null;
  });
  // A sub-agent works where the thread at the top works.
  const worktree = useApp((s) => rootOf(s.threads, s.selectedId)?.worktree);
  const select = useApp((s) => s.select);
  const draftProjectId = useApp((s) => s.draftProjectId);
  const projects = useApp((s) => s.projects);
  const showPanel = useApp((s) => s.showPanel);
  const togglePanel = useApp((s) => s.togglePanel);
  // While a code block runs in its place, the button closes it and brings the panel back.
  const showArtifact = useArtifacts((s) => s.shown !== null);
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
      <header className="view-header flex h-12 shrink-0 items-center gap-2 px-5">
        {project && <ProjectBadge name={project.name} />}
        <span className={cx("shrink-0 truncate text-muted", parent ? "max-w-[20%]" : "max-w-[35%]")}>
          {project?.name ?? t("chat.noProject")}
        </span>
        <span className="text-faint">/</span>
        {parent && (
          <>
            <button
              type="button"
              title={t("agents.backTo", { title: threadTitle(parent.title, t) })}
              onClick={() => void select(parent.id)}
              className="flex max-w-[35%] min-w-0 items-center gap-1 text-muted underline-offset-2 hover:text-text hover:underline"
            >
              <CornerLeftUp size={13} className="shrink-0" />
              <span className="truncate">{threadTitle(parent.title, t)}</span>
            </button>
            <span className="text-faint">/</span>
          </>
        )}
        <span className="min-w-0 truncate font-medium">{title}</span>
        {worktree && <BranchBadge branch={worktree.branch} className="max-w-[240px]" />}
        <IconButton
          className={cx("ml-auto", (showPanel || showArtifact) && "text-text")}
          title={showPanel && !showArtifact ? t("chat.hidePanel") : t("chat.showPanel")}
          onClick={() => {
            if (!showArtifact) return togglePanel();
            useArtifacts.getState().close();
            if (!showPanel) togglePanel();
          }}
        >
          <PanelRight size={15} />
        </IconButton>
      </header>

      <div className="thread-area min-h-0 flex-1">
        <div className="flex min-h-0 min-w-0 flex-col">
          {!selectedId ? (
            <DraftIntro />
          ) : idle ? (
            <p className="m-auto flex items-center gap-1.5 text-[12.5px] text-muted">
              <CircleDashed size={14} className="text-faint" />
              {t(idle)}
            </p>
          ) : (
            thread && <MessageList thread={thread} />
          )}
        </div>
        {/* Placed in layout.css: at the left of the panel, or under it in a narrow window. */}
        <div className="thread-composer min-w-0">
          <Composer />
        </div>
        {panel}
      </div>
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
  const draws = useApp((s) => makesPictures(s.model));
  const edits = useEngines((s) => !!s.server?.sees);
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
        <p className="mt-1.5 text-muted">{t(!draws ? "chat.intro" : edits ? "chat.introChanges" : "chat.introPictures")}</p>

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

        {!hasModels && !discovering && <GetStarted />}
      </div>
    </div>
  );
}

/**
 * Shown while no model can answer: two steps anyone can follow without a terminal.
 * 1. install the built-in llama.cpp (the backend picks the right build for the machine);
 * 2. choose a model in the hub, or load the one already downloaded.
 */
function GetStarted() {
  const setView = useApp((s) => s.setView);
  const llama = useEngines((s) => s.runtimes.find((r) => r.id === "llama-cpp"));
  // Select the list itself: a `?? []` fallback here would be a new array on every call.
  const library = useEngines((s) => s.local?.djinio);
  const task = useEngines((s) =>
    s.tasks.find((t) => t.subject === "runtime:llama-cpp" && t.state === "running"),
  );
  const loadingId = useEngines((s) => s.loading);
  const { t } = useT();

  useEffect(() => {
    const engines = useEngines.getState();
    void engines.refreshRuntimes();
    void engines.refreshLocal();
  }, []);

  // A model that writes first, rather than one that is only here to read for an image model.
  const model =
    library?.find((m) => m.kind === "text" && m.usedBy.length === 0) ??
    library?.find((m) => m.image?.family && !m.image.engineMissing && m.image.parts.every((part) => part.installed)) ??
    library?.find((m) => m.kind === "text");
  const draws = model?.kind === "image"; // its own runtime came with it
  const installed = draws || (llama?.installed ?? false);
  const installing = task !== undefined;
  const status = task?.progress
    ? [task.progress.message, progressText(task.progress)].filter(Boolean).join(" · ")
    : null;

  return (
    <div className="mx-auto mt-8 max-w-md rounded-xl border border-line bg-panel p-4 text-left text-[12.5px] leading-relaxed text-muted">
      <p className="font-medium text-text">{t("chat.startTitle")}</p>
      <p className="mt-0.5">{t("chat.startBody")}</p>

      <ol className="mt-3 space-y-3">
        <Step number={1} done={installed} title={installed ? t("chat.runtimeReady") : t("chat.runtimeStep")}>
          {!installed && (
            <>
              <p>{t("chat.runtimeHint")}</p>
              <Button
                variant="primary"
                className="mt-2"
                icon={<Download size={12} />}
                busy={installing}
                disabled={installing || !llama?.canInstall}
                onClick={() => void useEngines.getState().install("llama-cpp")}
              >
                {installing ? t("chat.installingRuntime") : t("chat.installRuntime")}
              </Button>
              {status && <p className="mt-1.5 truncate text-[11.5px] text-faint">{status}</p>}
            </>
          )}
        </Step>

        <Step number={2} done={false} title={model ? t("chat.loadStep") : t("chat.modelStep")}>
          <p>
            {model
              ? t(draws ? "chat.loadPicturesHint" : "chat.loadHint", { name: shortName(model) })
              : t("chat.modelHint")}
          </p>
          {model ? (
            <LoadButton model={model} disabled={!installed || loadingId !== null} busy={loadingId === model.id} />
          ) : (
            <Button
              variant={installed ? "primary" : "secondary"}
              className="mt-2"
              icon={<Boxes size={12} />}
              onClick={() => setView("hub")}
            >
              {t("chat.browseModels")}
            </Button>
          )}
        </Step>
      </ol>

      <p className="mt-4 border-t border-line pt-3 text-[11.5px] text-faint">{t("chat.otherRuntimes")}</p>
    </div>
  );
}

function Step({ number, done, title, children }: { number: number; done: boolean; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3">
      <span
        className={cx(
          "mt-0.5 flex size-5 shrink-0 items-center justify-center rounded-full border text-[11px] font-medium",
          done ? "border-emerald-400/40 bg-emerald-400/10 text-emerald-300" : "border-line text-text",
        )}
      >
        {done ? <Check size={11} /> : number}
      </span>
      <div className="min-w-0 flex-1">
        <p className={cx("font-medium", done ? "text-muted" : "text-text")}>{title}</p>
        {children}
      </div>
    </li>
  );
}

/** Loads the downloaded model with the hub's device and a context the model supports. */
function LoadButton({ model, disabled, busy }: { model: LocalModel; disabled: boolean; busy: boolean }) {
  const device = useHub((s) => s.device);
  const preferred = useHub((s) => s.context);
  const { t } = useT();
  const max = model.meta?.contextLength ?? null;
  const fitting = CONTEXTS.filter((c) => max === null || c <= max);
  const context = fitting.includes(preferred) ? preferred : (fitting.at(-1) ?? 4096);
  return (
    <Button
      variant="primary"
      className="mt-2"
      icon={<Play size={12} />}
      busy={busy}
      disabled={disabled}
      onClick={() => void useEngines.getState().load(model.id, device, context)}
    >
      {busy ? t("chat.loadingModel") : t("chat.loadModel")}
    </Button>
  );
}

/** "Qwen3-4B-Instruct-2507 Q4_K_M" from "unsloth/Qwen3-4B-Instruct-2507-GGUF". */
function shortName(model: LocalModel): string {
  const name = model.repo.split("/").pop() ?? model.repo;
  return `${name.replace(/[-_.]gguf$/i, "")} ${model.quant}`;
}
