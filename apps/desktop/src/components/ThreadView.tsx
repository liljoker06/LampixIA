import { Boxes, CircleDashed, CornerDownLeft, CornerLeftUp, Download, FolderPlus, PanelRight, Play } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { type Key, useT } from "../i18n";
import { useArtifacts } from "../lib/artifacts";
import { useDraft } from "../lib/draft";
import { runningFor, useEngines } from "../lib/engines";
import { bytes } from "../lib/format";
import { useHub } from "../lib/hub";
import { idleKey, parentOf, rootOf } from "../lib/lineage";
import { makesPictures } from "../lib/picture";
import { chatWith, engineSubject, starterFor, starterSubject, useStart } from "../lib/start";
import { threadTitle, useApp } from "../lib/store";
import type { LocalModel } from "../lib/types";
import { Composer } from "./Composer";
import { Button } from "./controls";
import { MessageList } from "./Messages";
import { TaskProgress } from "./Tasks";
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

        {hasModels ? <Ideas project={draftProjectId !== null} draws={draws} /> : !discovering && <GetStarted />}
      </div>
    </div>
  );
}

/** A few first messages: a click writes one in the message box, where it can be changed. */
function Ideas({ project, draws }: { project: boolean; draws: boolean }) {
  const { t } = useT();
  const ideas: Key[] = draws
    ? ["chat.ideaPicture1", "chat.ideaPicture2"]
    : project
      ? ["chat.ideaProject1", "chat.ideaProject2"]
      : ["chat.idea1", "chat.idea2", "chat.idea3"];

  function write(text: string) {
    useDraft.getState().setText(text);
    document.querySelector<HTMLTextAreaElement>(".thread-composer textarea")?.focus();
  }

  return (
    <div className="mx-auto mt-8 max-w-md text-left">
      <p className="px-3 text-[11.5px] text-muted">{t("chat.ideas")}</p>
      <ul className="mt-1.5 divide-y divide-line rounded-xl border border-line">
        {ideas.map((idea) => (
          <li key={idea}>
            <button
              type="button"
              onClick={() => write(t(idea))}
              className="flex w-full items-center gap-3 px-3 py-2 text-left text-[12.5px] text-text hover:bg-hover"
            >
              <span className="min-w-0 flex-1">{t(idea)}</span>
              <CornerDownLeft size={12} className="shrink-0 text-faint" />
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}

/**
 * Shown while no model can answer. One button does it all: it brings the runtime and a model that
 * suits this computer, then loads it. A model that is already here only has to be started.
 */
function GetStarted() {
  const setView = useApp((s) => s.setView);
  const llama = useEngines((s) => s.runtimes.find((r) => r.id === "llama-cpp"));
  // Select the list itself: a `?? []` fallback here would be a new array on every call.
  const library = useEngines((s) => s.local?.djinio);
  const tasks = useEngines((s) => s.tasks);
  const loadingId = useEngines((s) => s.loading);
  const preparing = useStart((s) => s.preparing);
  const hardware = useHub((s) => s.hardware);
  // What could not be read counts as missing, rather than leaving the page empty.
  const unread = useEngines((s) => (s.runtimesError ?? s.localError) !== null);
  const unknown = useHub((s) => s.hardwareError !== null);
  const { t } = useT();

  useEffect(() => {
    const engines = useEngines.getState();
    void engines.refreshRuntimes();
    void engines.refreshLocal();
    // Read on this computer: nothing is asked of the network before the click.
    void useHub.getState().loadHardware();
  }, []);

  // A model that writes first, rather than one that is only here to read for an image model.
  const model =
    library?.find((m) => m.kind === "text" && m.usedBy.length === 0) ??
    library?.find((m) => m.image?.family && !m.image.engineMissing && m.image.parts.every((part) => part.installed)) ??
    library?.find((m) => m.kind === "text");
  const draws = model?.kind === "image"; // its own runtime came with it
  const installed = draws || (llama?.installed ?? false);
  const engineTask = runningFor(tasks, engineSubject());
  const starter = preparing ?? (hardware || unknown ? starterFor(hardware ?? { usableGpu: 0, usableRam: 0 }) : null);
  const running = [engineTask, preparing && runningFor(tasks, starterSubject(preparing))].filter((task) => !!task);

  // Nothing before both are read: the offer would change under the mouse.
  if (((!llama || !library) && !unread) || (!model && !starter)) return null;
  const card = "mx-auto mt-8 max-w-md rounded-xl border border-line bg-panel p-4 text-left text-[12.5px] leading-relaxed text-muted";

  if (preparing || engineTask) {
    return (
      <div className={card}>
        <p className="font-medium text-text">{t("chat.startTitle")}</p>
        <p className="mt-0.5">{t("chat.preparing")}</p>
        <div className="mt-3 space-y-3">
          {running.map((task) => (
            <div key={task.id}>
              <p className="truncate text-text">{task.title}</p>
              <TaskProgress task={task} className="mt-0.5" />
            </div>
          ))}
        </div>
      </div>
    );
  }

  if (model) {
    const name = shortName(model);
    const busy = loadingId === model.id;
    return (
      <div className={card}>
        <p className="font-medium text-text">{t("chat.readyTitle", { name })}</p>
        <p className="mt-0.5">
          {busy
            ? t("chat.preparingLoad", { name })
            : installed
              ? t(draws ? "chat.readyPicturesBody" : "chat.readyBody")
              : t("chat.modelNeedsEngine", { name })}
        </p>
        <div className="mt-3 flex flex-wrap gap-2">
          {installed ? (
            <Button
              variant="primary"
              icon={<Play size={12} />}
              busy={busy}
              disabled={loadingId !== null}
              onClick={() => void chatWith(model)}
            >
              {busy ? t("chat.loadingModel") : t("chat.startModel")}
            </Button>
          ) : (
            <Button
              variant="primary"
              icon={<Download size={12} />}
              disabled={!llama?.canInstall}
              onClick={() => void useEngines.getState().install("llama-cpp")}
            >
              {t("chat.installRuntime")}
            </Button>
          )}
          <Button icon={<Boxes size={12} />} onClick={() => setView("hub")}>
            {t("chat.otherModel")}
          </Button>
        </div>
      </div>
    );
  }

  return (
    starter && (
      <div className={card}>
        <p className="font-medium text-text">{t("chat.prepareTitle")}</p>
        <p className="mt-0.5">{t("chat.prepareBody", { name: starter.name })}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            variant="primary"
            icon={<Download size={12} />}
            disabled={!llama?.installed && !llama?.canInstall}
            onClick={() => void useStart.getState().prepare(starter)}
          >
            {t("chat.prepare")}
          </Button>
          <Button icon={<Boxes size={12} />} onClick={() => setView("hub")}>
            {t("chat.otherModel")}
          </Button>
        </div>
        <p className="mt-2 text-[11.5px]">{t("chat.prepareFacts", { size: bytes(starter.size) })}</p>
        <p className="mt-3 border-t border-line pt-3 text-[11.5px] text-faint">{t("chat.otherRuntimes")}</p>
      </div>
    )
  );
}

/** "Qwen3-4B-Instruct-2507 Q4_K_M" from "unsloth/Qwen3-4B-Instruct-2507-GGUF". */
function shortName(model: LocalModel): string {
  const name = model.repo.split("/").pop() ?? model.repo;
  return `${name.replace(/[-_.]gguf$/i, "")} ${model.quant}`;
}
