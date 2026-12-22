import {
  ArrowUp,
  CornerLeftUp,
  FolderClosed,
  FolderOpen,
  Globe,
  GlobeOff,
  ImagePlus,
  LoaderCircle,
  Network,
  Paperclip,
  Square,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { compactCommand } from "../lib/compact";
import { asSent, documentsAsSent, useDraft } from "../lib/draft";
import { useFiles } from "../lib/files";
import { duration } from "../lib/format";
import { needingUser, parentOf } from "../lib/lineage";
import { makesPictures } from "../lib/picture";
import { nextMode, threadTitle, useApp } from "../lib/store";
import { useVoice } from "../lib/voice";
import { useWeb } from "../lib/web";
import { AttachButton, DraftPictures, Note, SightNote, blocksPictures, usePictureDrop, useSight } from "./Attach";
import { ContextGauge } from "./Compaction";
import { Button } from "./controls";
import { ModelPicker } from "./ModelPicker";
import { ModeMenu } from "./ModeMenu";
import { PictureMenu } from "./PictureMenu";
import { FilesNote } from "./Trial";
import { cx, useNow } from "./ui";
import { Spoken, VoiceButton } from "./Voice";

export function Composer() {
  const selectedId = useApp((s) => s.selectedId);
  const status = useApp((s) => s.threads.find((t) => t.id === s.selectedId)?.status);
  // The Files toggle only means something for a thread on a project (or a new one about to be).
  // A worktree outlives its project's removal from the app: the model still works there.
  const hasProject = useApp((s) => {
    if (!s.selectedId) return !!s.draftProjectId;
    const thread = s.threads.find((t) => t.id === s.selectedId);
    return !!thread?.projectId || !!thread?.worktree;
  });
  const parentId = useApp((s) => s.threads.find((t) => t.id === s.selectedId)?.parent?.threadId);
  const model = useApp((s) => s.model);
  const send = useApp((s) => s.send);
  const stop = useApp((s) => s.stop);
  const compact = useApp((s) => s.compact);
  const text = useDraft((s) => s.text);
  const setText = useDraft((s) => s.setText);
  const pictures = useDraft((s) => s.pictures);
  const documents = useDraft((s) => s.documents);
  const reading = useDraft((s) => s.reading > 0);
  const broughtBack = useDraft((s) => s.broughtBack);
  const dictation = useVoice((s) => s.dictation);
  const [sending, setSending] = useState(false);
  /** Sent while speaking: as soon as the last words are there. */
  const [sendNext, setSendNext] = useState(false);
  const input = useRef<HTMLTextAreaElement>(null);
  const { t } = useT();

  const running = status === "working";
  const isSubAgent = parentId !== undefined;
  // An image model reads one message: no files, no web, no mode, and no context to fill.
  const draws = makesPictures(model);
  const command = compactCommand(text);
  const sight = useSight(pictures.length > 0);
  // An image model reads no document.
  const unread = draws && documents.length > 0;
  const blocked = unread || (pictures.length > 0 && blocksPictures(sight));
  const something = !!text.trim() || pictures.length + documents.length > 0;
  // An image model has to be told what to change.
  const enough = draws ? !!text.trim() : something;
  const canSend = (enough || !!dictation) && !!model && !running && !sending && (!!command || (!reading && !blocked));
  const dropping = usePictureDrop(!isSubAgent);

  // Grow with the text, up to a limit (measured again when the box comes back after a sub-agent).
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  }, [text, isSubAgent, dictation]);

  useEffect(() => input.current?.focus(), [selectedId, broughtBack]);

  // Elsewhere, the microphone closes: the last words still come.
  useEffect(() => () => useVoice.getState().finish(), [selectedId]);
  const dictating = !!dictation;
  useEffect(() => {
    const { caret } = useVoice.getState();
    const box = input.current;
    // Enter and Escape are for the message, whatever was clicked before the microphone.
    if (dictating) box?.focus();
    if (dictating || caret === null || !box) return;
    useVoice.setState({ caret: null });
    box.focus();
    box.setSelectionRange(caret, caret);
  }, [dictating]);
  useEffect(() => {
    if (dictating || !sendNext) return;
    setSendNext(false);
    if (!useVoice.getState().failed) void submit();
  });

  const drafting = something && !isSubAgent;
  useEffect(() => useApp.setState({ drafting }), [drafting]);

  async function submit() {
    if (dictation) {
      setSendNext(canSend);
      useVoice.getState().finish();
      return;
    }
    if (!canSend) return;
    if (command) {
      setText("");
      void compact(command.focus); // the bar above the box shows it, with Stop
      return;
    }
    const { put } = useDraft.getState();
    put("", [], []);
    setSending(true);
    const sent = await send(text, asSent(pictures), undefined, documentsAsSent(documents));
    setSending(false);
    if (!sent) put(text, pictures, documents);
  }

  // The text being written is kept: it is still there back in the user's own threads.
  if (isSubAgent) {
    return (
      <div className="shrink-0 px-6 pb-5">
        <div className="mx-auto max-w-3xl">
          {running && <RunningBar onStop={() => void stop()} />}
          <SubAgentBanner parentId={parentId} />
        </div>
      </div>
    );
  }

  const placeholder = !model
    ? "chat.placeholderNoModel"
    : !draws
      ? "chat.placeholder"
      : pictures.length > 0
        ? "picture.placeholderChange"
        : "picture.placeholder";

  return (
    <div className="shrink-0 px-6 pb-5">
      <div className="mx-auto max-w-3xl">
        {running && <RunningBar onStop={() => void stop()} />}
        <div
          className={cx(
            "@container relative rounded-2xl border bg-panel px-4 pt-3 pb-2.5 shadow-xl shadow-shade",
            dropping ? "border-accent" : "border-line focus-within:border-line-strong",
          )}
        >
          {dropping && (
            <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center gap-2 rounded-2xl bg-panel/95 text-[13px] text-accent">
              {draws ? <ImagePlus size={16} /> : <Paperclip size={16} />}
              {t(draws ? "attach.dropToChange" : "attach.drop")}
            </div>
          )}
          <DraftPictures />
          {unread ? (
            <Note>{t("attach.unread")}</Note>
          ) : (
            pictures.length > 0 && <SightNote sight={sight} draws={draws} />
          )}
          {hasProject && !draws && <FilesNote />}
          {dictation && <Spoken dictation={dictation} />}
          <textarea
            ref={input}
            rows={1}
            value={text}
            readOnly={dictating}
            onChange={(e) => setText(e.target.value)}
            onPaste={(e) => {
              const files = [...e.clipboardData.files];
              // Text copied from an office app comes with a picture of itself.
              if (files.length === 0 || e.clipboardData.types.includes("text/plain")) return;
              e.preventDefault();
              void useDraft.getState().join(files);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void submit();
              } else if (e.key === "Escape" && dictating) {
                e.preventDefault();
                useVoice.getState().finish();
              } else if (e.key === "Tab" && e.shiftKey && !draws && hasProject && useFiles.getState().enabled) {
                e.preventDefault();
                nextMode();
              }
            }}
            placeholder={t(placeholder)}
            // It keeps the keyboard while the words come above it.
            className={cx(
              "w-full resize-none bg-transparent text-[13.5px] leading-relaxed outline-none placeholder:text-faint",
              dictating ? "pointer-events-none absolute inset-x-0 bottom-0 -z-10 opacity-0" : "block",
            )}
          />
          {/* When the panels leave little room, the hint goes first, then the labels, then the model's name. */}
          <div className="relative mt-2 flex items-center gap-2">
            <span className="-ml-1.5 flex shrink-0 items-center">
              <AttachButton draws={draws} />
              <VoiceButton input={input} />
            </span>
            <span className="hidden min-w-0 flex-1 truncate text-[11px] text-faint @2xl:block">
              {dictation
                ? t(dictation.deaf ? "voice.deaf" : "voice.keyHint")
                : text.startsWith("/") && !draws
                  ? t("compact.slashHint")
                  : t("chat.keyHint")}
            </span>
            <div className="ml-auto flex min-w-0 items-center gap-1.5">
              {draws ? (
                <PictureMenu />
              ) : (
                <>
                  {selectedId && <ContextGauge key={selectedId} threadId={selectedId} />}
                  {hasProject && <FilesToggle />}
                  <WebToggle />
                  <ModeMenu hasProject={hasProject} />
                </>
              )}
              <ModelPicker />
              {running ? (
                <button
                  type="button"
                  title={t("common.stop")}
                  onClick={() => void stop()}
                  className="inline-flex size-8 shrink-0 items-center justify-center rounded-full bg-text text-bg hover:opacity-90"
                >
                  <Square size={12} fill="currentColor" />
                </button>
              ) : (
                <button
                  type="button"
                  title={t("chat.send")}
                  disabled={!canSend}
                  onClick={() => void submit()}
                  className={cx(
                    "inline-flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
                    canSend ? "bg-text text-bg hover:opacity-90" : "bg-elev text-faint",
                  )}
                >
                  {sending ? (
                    <LoaderCircle size={15} className="animate-spin" />
                  ) : (
                    <ArrowUp size={16} />
                  )}
                </button>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/** In place of the message box in a sub-agent's thread: the user talks to the thread that started it. */
function SubAgentBanner({ parentId }: { parentId: string }) {
  const title = useApp((s) => parentOf(s.threads, s.selectedId)?.title ?? "");
  const select = useApp((s) => s.select);
  const { t } = useT();
  return (
    <div className="flex items-center gap-2.5 rounded-xl border border-line bg-panel py-2 pr-2 pl-3.5 text-[12px] leading-relaxed text-muted">
      <Network size={14} className="shrink-0" />
      <p className="min-w-0 flex-1 break-words">{t("agents.readOnly", { title: threadTitle(title, t) })}</p>
      <Button icon={<CornerLeftUp size={13} />} onClick={() => void select(parentId)}>
        {t("agents.openParent")}
      </Button>
    </div>
  );
}

/** 🌐: whether the model may search the web and read pages for the messages sent (remembered). */
function WebToggle() {
  const enabled = useWeb((s) => s.enabled);
  const setEnabled = useWeb((s) => s.setEnabled);
  const { t } = useT();

  return (
    <button
      type="button"
      aria-pressed={enabled}
      title={enabled ? t("web.toggleOn") : t("web.toggleOff")}
      onClick={() => setEnabled(!enabled)}
      className={cx(
        "flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-[12px] transition-colors hover:bg-hover",
        enabled ? "text-accent" : "text-faint hover:text-muted",
      )}
    >
      {enabled ? <Globe size={13} /> : <GlobeOff size={13} />}
      <span className="hidden @lg:inline">{t("web.toggleLabel")}</span>
    </button>
  );
}

/** Files: whether the model may work in the project (files and commands), as the mode allows, for the messages sent (remembered). */
function FilesToggle() {
  const enabled = useFiles((s) => s.enabled);
  const setEnabled = useFiles((s) => s.setEnabled);
  const { t } = useT();

  return (
    <button
      type="button"
      aria-pressed={enabled}
      title={enabled ? t("files.toggleOn") : t("files.toggleOff")}
      onClick={() => setEnabled(!enabled)}
      className={cx(
        "flex shrink-0 items-center gap-1 rounded-md px-2 py-1 text-[12px] transition-colors hover:bg-hover",
        enabled ? "text-accent" : "text-faint hover:text-muted",
      )}
    >
      {enabled ? <FolderOpen size={13} /> : <FolderClosed size={13} />}
      <span className="hidden @lg:inline">{t("files.toggleLabel")}</span>
    </button>
  );
}

function RunningBar({ onStop }: { onStop: () => void }) {
  const compacting = useApp((s) => !!s.threads.find((t) => t.id === s.selectedId)?.compacting);
  const startedAt = useApp((s) => {
    if (!s.selectedId) return undefined;
    const last = s.details[s.selectedId]?.messages.at(-1);
    // `/compact` starts no answer: it began when the thread last changed.
    return last?.durationMs === undefined ? last?.createdAt : s.threads.find((t) => t.id === s.selectedId)?.updatedAt;
  });
  const modelName = useApp((s) => s.threads.find((t) => t.id === s.selectedId)?.model?.model);
  const needsYou = useApp((s) => !!s.threads.find((t) => t.id === s.selectedId)?.waiting);
  const subNeedsYou = useApp((s) => !!s.selectedId && needingUser(s.threads).has(s.selectedId));
  // The pictures asked for, when the answer under way makes some.
  const drawing = useApp((s) => {
    const last = s.selectedId ? s.details[s.selectedId]?.messages.at(-1) : undefined;
    return last?.durationMs === undefined ? last?.drawing : undefined;
  });
  const progress = useApp((s) => {
    const last = s.selectedId ? s.details[s.selectedId]?.messages.at(-1) : undefined;
    return last && s.drawings[last.id];
  });
  const now = useNow(1000);
  const { t } = useT();

  // "Qwen-Image is drawing · picture 2 of 4 · step 7/20"
  const drawingText = [
    modelName && t("picture.drawing", { model: modelName }),
    drawing && drawing.count > 1 && progress && t("picture.ofMany", { number: progress.number, count: drawing.count }),
    progress?.stage === "drawing" &&
      progress.step !== null &&
      progress.steps !== null &&
      t("picture.step", { step: progress.step, steps: progress.steps }),
  ];

  return (
    <div className="mb-2 flex items-center gap-2 px-1 text-[12px] text-muted">
      <LoaderCircle size={13} className="animate-spin text-accent" />
      <span>
        {needsYou ? (
          <span className="text-accent">{t("files.waitingDecision")}</span>
        ) : subNeedsYou ? (
          <span className="text-accent">{t("agents.subNeedsYou")}</span>
        ) : compacting ? (
          t("compact.running")
        ) : drawing && modelName ? (
          drawingText.filter(Boolean).join(" · ")
        ) : modelName ? (
          t("chat.answering", { model: modelName })
        ) : (
          t("chat.modelAnswering")
        )}
        {startedAt !== undefined && ` · ${duration(Math.max(0, now - startedAt))}`}
      </span>
      <button
        type="button"
        onClick={onStop}
        className="ml-auto rounded-md px-2 py-0.5 text-text hover:bg-hover"
      >
        {t("common.stop")}
      </button>
    </div>
  );
}
