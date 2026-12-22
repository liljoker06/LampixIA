import { open } from "@tauri-apps/plugin-dialog";
import { create } from "zustand";
import { type Translator, i18n } from "../i18n";
import { api, onThreadEvent } from "./api";
import { errorText } from "./format";
import { familyOf, rootOf } from "./lineage";
import type {
  AllowedCommand,
  Decision,
  DrawingProgress,
  EndpointStatus,
  JoinedDocument,
  JoinedPicture,
  Message,
  Mode,
  ModelRef,
  Picture,
  PictureOptions,
  Project,
  SendResult,
  Thread,
  ThreadEvent,
  ThreadSummary,
  ToolStep,
} from "./types";
import { useCompact } from "./compact";
import { useFiles } from "./files";
import { useMode } from "./mode";
import { makesPictures, pictureOptions } from "./picture";
import { useWeb } from "./web";
import { startInWorktree } from "./worktrees";

export interface Toast {
  id: number;
  text: string;
  kind: "error" | "success";
  /** What the user may do about it: the first one is the obvious one. */
  actions: ToastAction[];
}

export interface ToastAction {
  label: string;
  run: () => void;
}

/** Main area: the chat, the model hub, the runtimes manager or the settings. */
export type View = "threads" | "hub" | "runtimes" | "settings";

export interface AppState {
  ready: boolean;
  view: View;
  projects: Project[];
  threads: ThreadSummary[];
  /** Threads with their messages, loaded when opened. */
  details: Record<string, Thread>;
  /** The picture each answer is making, by message id: apart from the messages, it changes at every step. */
  drawings: Record<string, DrawingProgress>;
  endpoints: EndpointStatus[];
  discovering: boolean;
  model: ModelRef | null;
  /** The open thread; `null` shows the new-thread view. */
  selectedId: string | null;
  draftProjectId: string | null;
  /** The user is writing a message. */
  drafting: boolean;
  showPanel: boolean;
  search: string;
  toasts: Toast[];

  init(): Promise<void>;
  discover(): Promise<void>;
  setModel(model: ModelRef): void;
  select(threadId: string): Promise<void>;
  /** Reads a thread without opening it: its progress is then followed (the agents map). */
  peek(threadId: string): Promise<void>;
  newDraft(projectId?: string | null): void;
  pickProject(): Promise<void>;
  removeProject(projectId: string): Promise<void>;
  /**
   * `attachments`: the pictures the user joined; `documents`: the PDFs.
   * `picture`: what to ask of an image model, when it isn't the choice made in the message box.
   */
  send(
    content: string,
    attachments?: JoinedPicture[],
    picture?: PictureOptions,
    documents?: JoinedDocument[],
  ): Promise<boolean>;
  /** Tells a thread's model that its commands in the background ended: it answers, when it can. */
  report(threadId: string): Promise<void>;
  stop(): Promise<void>;
  /** Compacts the open conversation; `focus`: what the summary must keep above all. */
  compact(focus: string | null): Promise<void>;
  /** The user's answer to a change or a command that waits; throws when it doesn't wait any more. */
  decide(threadId: string, step: ToolStep, decision: Decision): Promise<void>;
  /** A command allowed in a project asks again from now on. */
  forgetCommand(projectId: string, command: AllowedCommand): Promise<void>;
  /** Its sub-agents go with it. `removeWorktree`: its worktree too (else its folder and branch stay). */
  deleteThread(threadId: string, removeWorktree?: boolean): Promise<void>;
  setView(view: View): void;
  togglePanel(): void;
  setSearch(search: string): void;
  notify(error: unknown): void;
  /** A success toast (a task finished); one with an action stays longer. */
  inform(text: string, actions?: ToastAction[]): void;
  dismiss(id: number): void;
}

let started = false;
let toastId = 0;

/** Title that older versions saved on new threads; new ones start with "". */
const LEGACY_UNTITLED = "Nouveau fil";

/** A thread's title as shown: an untitled thread reads "New thread" in the UI language. */
export function threadTitle(title: string, t: Translator["t"]): string {
  return title === "" || title === LEGACY_UNTITLED ? t("chat.untitled") : title;
}

export const sameModel = (a?: ModelRef | null, b?: ModelRef | null) =>
  !!a && !!b && a.endpointId === b.endpointId && a.model === b.model;

const isAvailable = (endpoints: EndpointStatus[], model: ModelRef) =>
  endpoints.some(
    (e) => e.online && e.endpoint.id === model.endpointId && e.models.includes(model.model),
  );

/** Whether this model writes and can be asked right now. */
export const canAnswer = (s: AppState, model?: ModelRef | null): model is ModelRef =>
  !!model && !makesPictures(model) && isAvailable(s.endpoints, model);

const byRecent = (a: ThreadSummary, b: ThreadSummary) => b.updatedAt - a.updatedAt;

/** Inserts or replaces a summary, ignoring updates older than what we have. */
function upsertSummary(list: ThreadSummary[], next: ThreadSummary): ThreadSummary[] {
  const current = list.find((t) => t.id === next.id);
  if (current && current.updatedAt > next.updatedAt) return list;
  return [next, ...list.filter((t) => t.id !== next.id)].sort(byRecent);
}

function applySummary(thread: Thread, summary: ThreadSummary): Thread {
  if (thread.updatedAt > summary.updatedAt) return thread;
  const { title, status, model, projectId, parent, updatedAt, worktree, compacting } = summary;
  return { ...thread, title, status, model, projectId, parent, updatedAt, worktree, compacting };
}

const summaryOf = ({ messages, compactions: _, ...rest }: Thread): ThreadSummary => ({
  ...rest,
  messageCount: messages.length,
});

function upsertMessage(thread: Thread, message: Message): Thread {
  const index = thread.messages.findIndex((m) => m.id === message.id);
  if (index === -1) return { ...thread, messages: [...thread.messages, message] };
  const messages = thread.messages.slice();
  messages[index] = message;
  return { ...thread, messages };
}

/** Adds the two messages of a send. Events may have outrun the command's reply: an answer
 *  already present is newer than the reply's empty one, and only lacks what events don't say. */
function mergeSent(thread: Thread, sent: SendResult): Thread {
  const { userMessage, assistantMessage } = sent;
  const known = thread.messages.find((m) => m.id === assistantMessage.id);
  const others = thread.messages.filter(
    (m) => m.id !== userMessage.id && m.id !== assistantMessage.id,
  );
  const answer = { ...assistantMessage, ...known, createdAt: assistantMessage.createdAt };
  return applySummary(
    { ...thread, messages: [...others, userMessage, answer] },
    sent.thread,
  );
}

/** The state once two messages were added to a thread, which may not have been read yet. */
function withSent(s: AppState, sent: SendResult): Partial<AppState> {
  const { id } = sent.thread;
  return {
    details: s.details[id] ? { ...s.details, [id]: mergeSent(s.details[id], sent) } : s.details,
    threads: upsertSummary(s.threads, sent.thread),
  };
}

/** Whether two lists of tool steps show the same thing. */
function sameSteps(a: ToolStep[], b: ToolStep[]): boolean {
  if (a.length !== b.length) return false;
  return a.every((step, i) => {
    const other = b[i];
    const sources = step.sources ?? [];
    const otherSources = other.sources ?? [];
    return (
      step.id === other.id &&
      step.tool === other.tool &&
      step.input === other.input &&
      step.status === other.status &&
      step.error === other.error &&
      step.diff === other.diff &&
      step.reason === other.reason &&
      sameFacts(step.files, other.files) &&
      sameRun(step.command, other.command) &&
      sameAgents(step.agents, other.agents) &&
      sources.length === otherSources.length &&
      sources.every((s, j) => s.url === otherSources[j].url && s.title === otherSources[j].title)
    );
  });
}

/** Whether a file tool saw the same thing in two versions of a step. */
function sameFacts(a: ToolStep["files"], b: ToolStep["files"]): boolean {
  if (!a || !b) return a === b;
  const paths = a.paths ?? [];
  const otherPaths = b.paths ?? [];
  return (
    a.count === b.count &&
    a.more === b.more &&
    a.lines?.[0] === b.lines?.[0] &&
    a.lines?.[1] === b.lines?.[1] &&
    paths.length === otherPaths.length &&
    paths.every((path, i) => path === otherPaths[i])
  );
}

/** Whether a command stands at the same point: it prints as it runs. */
function sameRun(a: ToolStep["command"], b: ToolStep["command"]): boolean {
  if (!a || !b) return a === b;
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]) as Set<keyof typeof a>;
  return [...keys].every((key) => a[key] === b[key]);
}

function sameAgents(a: ToolStep["agents"] = [], b: ToolStep["agents"] = []): boolean {
  return a.length === b.length && a.every(({ threadId, title }, i) => threadId === b[i].threadId && title === b[i].title);
}

const sameCommand = (a: AllowedCommand, b: AllowedCommand) => a.command === b.command && a.folder === b.folder;

/** The projects, with the commands allowed in one of them changed. */
function changeAllowed(
  projects: Project[],
  projectId: string,
  change: (allowed: AllowedCommand[]) => AllowedCommand[],
): Project[] {
  return projects.map((p) => (p.id === projectId ? { ...p, allowedCommands: change(p.allowedCommands ?? []) } : p));
}

/**
 * The steps a progress event carries, as a message keeps them: absent when empty, and the
 * previous array itself when nothing changed, so the timeline doesn't re-render with every token.
 */
function progressSteps(previous: ToolStep[] | undefined, next: ToolStep[] | undefined): ToolStep[] | undefined {
  if (next === undefined) return previous; // a backend without tools
  if (next.length === 0) return undefined;
  return previous && sameSteps(previous, next) ? previous : next;
}

const samePictures = (a: Picture[] = [], b: Picture[] = []) =>
  a.length === b.length && a.every(({ file }, i) => file === b[i].file);

/** The drawings under way, with one of them changed, or over (`null`). */
function withDrawing(drawings: Record<string, DrawingProgress>, messageId: string, progress: DrawingProgress | null) {
  if (progress) return { ...drawings, [messageId]: progress };
  if (!(messageId in drawings)) return drawings;
  const { [messageId]: _, ...others } = drawings;
  return others;
}

function handleEvent(event: ThreadEvent) {
  useApp.setState((s) => {
    switch (event.type) {
      case "updated": {
        const detail = s.details[event.thread.id];
        return {
          threads: upsertSummary(s.threads, event.thread),
          details: detail
            ? { ...s.details, [detail.id]: applySummary(detail, event.thread) }
            : s.details,
        };
      }
      case "progress": {
        const detail = s.details[event.threadId];
        if (!detail) return {};
        const existing = detail.messages.find((m) => m.id === event.messageId);
        const message: Message = {
          ...(existing ?? { id: event.messageId, role: "assistant", createdAt: Date.now() }),
          content: event.content,
          reasoning: event.reasoning,
          steps: progressSteps(existing?.steps, event.steps),
          notice: event.notice ?? undefined,
        };
        return { details: { ...s.details, [detail.id]: upsertMessage(detail, message) } };
      }
      case "drawing": {
        const drawings = withDrawing(s.drawings, event.messageId, event.progress);
        const detail = s.details[event.threadId];
        const existing = detail?.messages.find((m) => m.id === event.messageId);
        if (!detail || (existing && samePictures(existing.pictures, event.pictures))) return { drawings };
        const message: Message = {
          ...(existing ?? { id: event.messageId, role: "assistant", content: "", createdAt: Date.now() }),
          pictures: event.pictures,
        };
        return { drawings, details: { ...s.details, [detail.id]: upsertMessage(detail, message) } };
      }
      case "messageDone": {
        const drawings = withDrawing(s.drawings, event.message.id, null);
        const detail = s.details[event.threadId];
        if (!detail) return { drawings };
        return { drawings, details: { ...s.details, [detail.id]: upsertMessage(detail, event.message) } };
      }
      case "compacted": {
        const detail = s.details[event.threadId];
        if (!detail) return {};
        const others = (detail.compactions ?? []).filter((c) => c.id !== event.compaction.id);
        return {
          details: { ...s.details, [detail.id]: { ...detail, compactions: [...others, event.compaction] } },
        };
      }
    }
  });
  if (event.type !== "updated") return;
  const { id, parent, messageCount, waiting, status } = event.thread;
  if (status !== "working") useMode.getState().setRunning(id, null);
  const known = useApp.getState().details[id]?.messages.length;
  if (parent && known !== undefined && known < messageCount) void readStart(id);
  if (waiting) void catchUp(id);
}

/**
 * A sub-agent opened before its turn had no message. Events only bring its answer: the task it
 * was given is read once it starts. What the events said of the answer is newer, and stays.
 */
async function readStart(threadId: string) {
  try {
    const { messages } = await api.getThread(threadId);
    useApp.setState((s) => {
      const detail = s.details[threadId];
      if (!detail) return {};
      const merged = messages.map((m) => {
        const known = detail.messages.find((other) => other.id === m.id);
        return known ? { ...m, ...known, createdAt: m.createdAt } : m;
      });
      return { details: { ...s.details, [threadId]: { ...detail, messages: merged } } };
    });
  } catch {
    // The thread was deleted meanwhile.
  }
}

/**
 * A change or a command waits for the user, and no other event comes until they decide. If the thread was
 * being opened at that moment, what was read just before may have replaced the waiting step:
 * the buttons would never show. Then it is read again.
 */
async function catchUp(threadId: string) {
  const shown = () => {
    const detail = useApp.getState().details[threadId];
    return !detail || detail.messages.at(-1)?.steps?.some((step) => step.status === "waiting");
  };
  await new Promise((resolve) => setTimeout(resolve, 300));
  if (shown()) return;
  try {
    const thread = await api.getThread(threadId);
    if (!shown()) useApp.setState((s) => ({ details: { ...s.details, [threadId]: thread } }));
  } catch {
    // The thread was deleted meanwhile.
  }
}

/** Shift+Tab goes through the modes one by one: only the one it stops at counts, after this, in ms. */
const MODE_SETTLES_MS = 400;
let modeTimer: ReturnType<typeof setTimeout> | undefined;

// A mode chosen while the open thread works holds for the answer in progress and its sub-agents.
useMode.subscribe((now, before) => {
  if (now.choices === before.choices) return;
  const { notify } = useApp.getState();
  const root = workingRoot(useApp.getState());
  if (!root) return;
  useMode.getState().setRunning(root, now.mode);
  clearTimeout(modeTimer);
  modeTimer = setTimeout(() => {
    const mode = useMode.getState().running[root];
    if (mode) api.setMode(root, mode).catch(notify);
  }, MODE_SETTLES_MS);
});

/** The open thread, or the one its sub-agent works for, while an answer is in progress there. */
function workingRoot(s: AppState): string | undefined {
  const root = rootOf(s.threads, s.selectedId);
  return root?.status === "working" ? root.id : undefined;
}

/** The mode that counts right now in `s`: the answer in progress may have its own. */
const modeIn = (mode: { mode: Mode; running: Record<string, Mode> }, root: string | undefined) =>
  (root && mode.running[root]) || mode.mode;

/** The mode to show with the open thread: the one of its answer in progress, or for the next message. */
export function useShownMode(): Mode {
  const root = useApp(workingRoot);
  return useMode((s) => modeIn(s, root));
}

/** Shift+Tab: the mode after the one shown. */
export function nextMode() {
  const mode = useMode.getState();
  mode.nextMode(modeIn(mode, workingRoot(useApp.getState())));
}

export const useApp = create<AppState>((set, get) => ({
  ready: false,
  view: "threads",
  projects: [],
  threads: [],
  details: {},
  drawings: {},
  endpoints: [],
  discovering: false,
  model: null,
  selectedId: null,
  draftProjectId: null,
  drafting: false,
  showPanel: true,
  search: "",
  toasts: [],

  async init() {
    if (started) return; // StrictMode runs effects twice in dev
    started = true;
    try {
      await onThreadEvent(handleEvent); // before the snapshot, so nothing is missed
      const snapshot = await api.snapshot();
      set({
        projects: snapshot.projects,
        threads: snapshot.threads,
        model: snapshot.lastModel,
        draftProjectId: snapshot.threads.find((t) => !t.parent)?.projectId ?? snapshot.projects[0]?.id ?? null,
      });
    } catch (error) {
      get().notify(error);
    }
    set({ ready: true });
    void get().discover();
  },

  async discover() {
    set({ discovering: true });
    try {
      const endpoints = await api.discoverModels();
      const current = get().model;
      const first = endpoints
        .filter((e) => e.online)
        .flatMap((e) => e.models.map((model) => ({ endpointId: e.endpoint.id, model })))[0];
      const keep = current && isAvailable(endpoints, current);
      set({ endpoints, model: keep ? current : (first ?? current) });
    } catch (error) {
      get().notify(error);
    } finally {
      set({ discovering: false });
    }
  },

  setModel(model) {
    set({ model });
  },

  async peek(threadId) {
    if (get().details[threadId]) return;
    try {
      const thread = await api.getThread(threadId);
      set((s) => (s.details[threadId] ? {} : { details: { ...s.details, [threadId]: thread } }));
    } catch {
      // Deleted meanwhile: it leaves the list too.
    }
  },

  async select(threadId) {
    set({ selectedId: threadId, view: "threads" });
    try {
      const thread = await api.getThread(threadId);
      set((s) => ({
        details: { ...s.details, [threadId]: thread },
        model: thread.model && isAvailable(s.endpoints, thread.model) ? thread.model : s.model,
      }));
    } catch (error) {
      get().notify(error);
    }
  },

  newDraft(projectId) {
    set((s) => {
      const current = s.threads.find((t) => t.id === s.selectedId);
      return {
        selectedId: null,
        view: "threads",
        draftProjectId:
          projectId !== undefined ? projectId : (current?.projectId ?? s.draftProjectId),
      };
    });
  },

  async pickProject() {
    try {
      const path = await open({ directory: true, title: i18n().t("chat.pickProjectFolder") });
      if (typeof path !== "string") return;
      const project = await api.addProject(path);
      set((s) => ({
        projects: s.projects.some((p) => p.id === project.id)
          ? s.projects
          : [...s.projects, project],
        selectedId: null,
        view: "threads",
        draftProjectId: project.id,
      }));
    } catch (error) {
      get().notify(error);
    }
  },

  async removeProject(projectId) {
    try {
      await api.removeProject(projectId);
      set((s) => ({
        projects: s.projects.filter((p) => p.id !== projectId),
        threads: s.threads.map((t) => (t.projectId === projectId ? { ...t, projectId: null } : t)),
        details: Object.fromEntries(
          Object.entries(s.details).map(([id, t]) => [
            id,
            t.projectId === projectId ? { ...t, projectId: null } : t,
          ]),
        ),
        draftProjectId: s.draftProjectId === projectId ? null : s.draftProjectId,
      }));
    } catch (error) {
      get().notify(error);
    }
  },

  async send(content, attachments = [], asked, documents = []) {
    const { model, selectedId, draftProjectId } = get();
    if (!model) {
      get().notify(i18n().t("chat.noModelChosen"));
      return false;
    }
    const picture = makesPictures(model) ? (asked ?? pictureOptions(attachments[0])) : null;
    let threadId = selectedId;
    try {
      if (!threadId) {
        const thread = await api.createThread(draftProjectId, model);
        threadId = thread.id;
        set((s) => ({
          details: { ...s.details, [thread.id]: thread },
          threads: upsertSummary(s.threads, summaryOf(thread)),
          selectedId: thread.id,
        }));
        // "New threads in a git project start in a worktree" (Settings). If that fails, the
        // message isn't sent where the user didn't expect: sending again works in the project.
        // Pictures touch none of the project's files.
        if (draftProjectId && !picture) {
          try {
            await startInWorktree(thread.id, draftProjectId, content);
          } catch (error) {
            get().notify(i18n().t("worktree.autoFailed", { error: errorText(error) }));
            return false;
          }
        }
      }
      // The 🌐 and Files toggles of the message box: whether the model may use the web, and the
      // project's files, for this answer (the backend ignores Files for a thread without a project).
      // The mode says what it may do there.
      const mode = useMode.getState().mode;
      if (!picture) useMode.getState().setRunning(threadId, mode);
      const sent = await api.sendMessage(
        threadId,
        content,
        model,
        {
          web: useWeb.getState().enabled,
          files: useFiles.getState().enabled,
          agents: useMode.getState().agents,
          mode,
          effort: useMode.getState().effort,
          autoCompact: useCompact.getState().auto,
          picture,
          attachments,
          documents,
        },
      );
      set((s) => withSent(s, sent));
      return true;
    } catch (error) {
      if (threadId) useMode.getState().setRunning(threadId, null);
      get().notify(error);
      return false;
    }
  },

  async report(threadId) {
    const { threads } = get();
    const model = threads.find((t) => t.id === threadId)?.model;
    if (!canAnswer(get(), model)) return;
    const { mode, agents, effort, setRunning } = useMode.getState();
    setRunning(threadId, mode);
    try {
      const options = { web: useWeb.getState().enabled, agents, mode, effort, autoCompact: useCompact.getState().auto };
      const sent = await api.backgroundReport(threadId, model, options);
      if (sent) return set((s) => withSent(s, sent));
    } catch {
      // The model will hear of it with the user's next message.
    }
    // It didn't start: the mode is the next message's again.
    if (get().threads.find((t) => t.id === threadId)?.status !== "working") setRunning(threadId, null);
  },

  async stop() {
    const threadId = get().selectedId;
    if (!threadId) return;
    try {
      await api.stopThread(threadId);
    } catch (error) {
      get().notify(error);
    }
  },

  async compact(focus) {
    const { model, selectedId } = get();
    if (!selectedId || !model) {
      get().notify(i18n().t(model ? "compact.needsThread" : "chat.noModelChosen"));
      return;
    }
    if (makesPictures(model)) {
      get().notify(i18n().t("compact.needsWriter"));
      return;
    }
    try {
      await api.compactThread(selectedId, model, focus);
    } catch (error) {
      get().notify(error);
    }
  },

  async decide(threadId, step, decision) {
    await api.toolDecide(threadId, step.id, decision);
    const projectId = get().threads.find((t) => t.id === threadId)?.projectId;
    if (decision !== "always" || !projectId) return;
    const allowed: AllowedCommand = { command: step.input, folder: step.command?.folder };
    set((s) => ({
      projects: changeAllowed(s.projects, projectId, (known) =>
        known.some((c) => sameCommand(c, allowed)) ? known : [...known, allowed],
      ),
    }));
  },

  async forgetCommand(projectId, command) {
    try {
      await api.forgetCommand(projectId, command);
      set((s) => ({
        projects: changeAllowed(s.projects, projectId, (known) => known.filter((c) => !sameCommand(c, command))),
      }));
    } catch (error) {
      get().notify(error);
    }
  },

  async deleteThread(threadId, removeWorktree = false) {
    try {
      await api.deleteThread(threadId, removeWorktree);
      set((s) => {
        const family = familyOf(s.threads, threadId);
        return {
          details: Object.fromEntries(Object.entries(s.details).filter(([id]) => !family.has(id))),
          threads: s.threads.filter((t) => !family.has(t.id)),
          selectedId: s.selectedId && family.has(s.selectedId) ? null : s.selectedId,
        };
      });
    } catch (error) {
      get().notify(error);
    }
  },

  setView(view) {
    set({ view });
  },

  togglePanel() {
    set((s) => ({ showPanel: !s.showPanel }));
  },

  setSearch(search) {
    set({ search });
  },

  notify(error) {
    const toast: Toast = { id: ++toastId, text: errorText(error), kind: "error", actions: [] };
    set((s) => ({ toasts: [...s.toasts, toast] }));
    setTimeout(() => get().dismiss(toast.id), 7000);
  },

  inform(text, actions = []) {
    const toast: Toast = { id: ++toastId, text, kind: "success", actions };
    set((s) => ({ toasts: [...s.toasts, toast] }));
    setTimeout(() => get().dismiss(toast.id), actions.length > 0 ? 30_000 : 4000);
  },

  dismiss(id) {
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
  },
}));
