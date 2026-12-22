import { Brain, Check, ChevronDown, ChevronRight, Copy, FileDown, FileText, LoaderCircle, RefreshCw } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { asSent, fromThread } from "../lib/draft";
import { duration } from "../lib/format";
import { isPdf, savePdf } from "../lib/pdf";
import { makesPictures } from "../lib/picture";
import { useApp } from "../lib/store";
import type { Message, Thread } from "../lib/types";
import { waitingAt } from "./AgentDecision";
import { JoinedDocuments } from "./Attach";
import { EndedMark } from "./Background";
import { CompactionMark } from "./Compaction";
import { Button } from "./controls";
import { Markdown } from "./Markdown";
import { PlanActions } from "./ModeMenu";
import { JoinedPictures, Pictures } from "./Pictures";
import { cx } from "./ui";
import { WebNotice, WebSteps } from "./WebSteps";

export function MessageList({ thread }: { thread: Thread }) {
  const scroller = useRef<HTMLDivElement>(null);
  const stickToBottom = useRef(true);
  const shownThread = useRef<string | null>(null);
  const last = thread.messages.at(-1);
  // While `/compact` runs, the last answer is over: only one without a duration is being written.
  const running = thread.status === "working" && last?.durationMs === undefined;
  const compactions = thread.compactions ?? [];
  // What its sub-agents ask shows in the answer: `2,-1` when the first one waits at its third step.
  const asked = useApp((s) =>
    last?.steps
      ?.flatMap((step) => step.agents ?? [])
      .map((agent) => waitingAt(s, agent.threadId))
      .join(),
  );

  // Follow the answer as it streams, unless the user scrolled up to read.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (shownThread.current !== thread.id) {
      shownThread.current = thread.id;
      stickToBottom.current = true;
    }
    if (stickToBottom.current) el.scrollTop = el.scrollHeight;
  }, [
    thread.id,
    thread.messages.length,
    last?.content,
    last?.reasoning,
    last?.steps,
    last?.notice,
    last?.drawing,
    last?.pictures?.length,
    last?.durationMs,
    asked,
    running, // the pictures to come take their place, or leave it
    compactions.length,
  ]);

  // The message box takes some of its room when it grows: the end stays in view.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const observer = new ResizeObserver(() => {
      if (stickToBottom.current) el.scrollTop = el.scrollHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  function onScroll() {
    const el = scroller.current!;
    stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
  }

  return (
    <div ref={scroller} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto flex max-w-3xl flex-col gap-7 px-6 pt-4 pb-8">
        {thread.messages.map((m, i) => (
          <Fragment key={m.id}>
            {m.ended ? (
              <EndedMark ended={m.ended} />
            ) : m.role === "user" ? (
              <UserMessage threadId={thread.id} message={m} />
            ) : (
              <AssistantMessage
                threadId={thread.id}
                message={m}
                request={thread.messages[i - 1]}
                running={running && m.id === last?.id}
                compacting={!!thread.compacting && m.id === last?.id}
                atTheEnd={m.id === last?.id && !thread.parent}
              />
            )}
            {compactions
              .filter((c) => c.through === m.id)
              .map((c) => (
                <CompactionMark key={c.id} compaction={c} />
              ))}
          </Fragment>
        ))}
      </div>
    </div>
  );
}

/** A message with more than this (code or logs pasted in) starts folded. */
const LONG_MESSAGE = { lines: 14, chars: 1200 };

function UserMessage({ threadId, message }: { threadId: string; message: Message }) {
  const [open, setOpen] = useState(false);
  const { t } = useT();
  const text = message.content;
  const long = text.length > LONG_MESSAGE.chars || text.split("\n").length > LONG_MESSAGE.lines;
  return (
    <div className="ml-auto flex max-w-[80%] flex-col items-end gap-2">
      {!!message.attachments?.length && <JoinedPictures threadId={threadId} message={message} />}
      {!!message.documents?.length && <JoinedDocuments threadId={threadId} documents={message.documents} />}
      {text && (
        <div className="max-w-full rounded-2xl bg-elev px-4 py-2.5 leading-relaxed">
          <div className={cx("selectable break-words whitespace-pre-wrap", long && !open && "line-clamp-[8]")}>
            {text}
          </div>
          {long && (
            <button
              type="button"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
              className="mt-1.5 flex items-center gap-1 text-[12px] text-muted hover:text-text"
            >
              <ChevronDown size={13} className={cx("transition-transform", open && "rotate-180")} />
              {t(open ? "chat.showLess" : "chat.showMore")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

function AssistantMessage({
  threadId,
  message,
  request,
  running,
  compacting,
  atTheEnd,
}: {
  threadId: string;
  message: Message;
  /** The message it answers: the description, for pictures. */
  /** The user's message it answers. */
  request?: Message;
  running: boolean;
  /** The conversation is being summarised first, to make room for this answer. */
  compacting: boolean;
  /** The end of a conversation with the user: a plan can still be carried out, or pictures made again. */
  atTheEnd: boolean;
}) {
  const [showReasoning, setShowReasoning] = useState(false);
  const { t } = useT();
  const steps = message.steps;
  // While a step runs (or a change or a command waits for the user), its own line shows the activity.
  const stepRunning = running && !!steps?.some((s) => s.status === "running" || s.status === "waiting");
  const drawn = !!message.drawing || !!message.pictures?.length;
  // The pictures to come say for themselves how they are going.
  const waiting = running && !message.content && !stepRunning && !drawn;
  const hasReasoning = !!message.reasoning;

  return (
    <div className="flex flex-col gap-2.5">
      {(waiting || hasReasoning) && (
        <button
          type="button"
          disabled={!hasReasoning}
          onClick={() => setShowReasoning((v) => !v)}
          className="flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-text disabled:hover:text-muted"
        >
          {waiting ? <LoaderCircle size={13} className="animate-spin" /> : <Brain size={13} />}
          <span>
            {waiting
              ? hasReasoning
                ? t("chat.thinking")
                : compacting
                  ? t("compact.running")
                  : t("chat.waiting")
              : t("chat.reasoning")}
          </span>
          {hasReasoning && (
            <ChevronRight
              size={13}
              className={cx("transition-transform", showReasoning && "rotate-90")}
            />
          )}
        </button>
      )}
      {showReasoning && hasReasoning && (
        <div className="selectable border-l border-line pl-3 text-[12px] leading-relaxed whitespace-pre-wrap text-muted">
          {message.reasoning}
        </div>
      )}

      {steps && steps.length > 0 && <WebSteps steps={steps} running={running} />}
      {message.notice && <WebNotice text={message.notice} />}

      {message.content && <Markdown text={message.content} />}
      {!running && <MadePdfs threadId={threadId} message={message} />}
      {drawn && <Pictures threadId={threadId} message={message} prompt={request?.content ?? ""} running={running} />}

      {message.error && (
        <div className="selectable wrap-anywhere rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[12px] text-red-300">
          {message.error}
        </div>
      )}

      {!running && atTheEnd && message.plan && message.content && !message.error && <PlanActions />}
      {!running && atTheEnd && message.drawing && request?.content && (
        <OnceMore threadId={threadId} request={request} asked={message.drawing} />
      )}
      {!running && message.content && !message.error && wantsPdf(request, message) && <SavePdf text={message.content} />}
      {!running && <MessageMeta message={message} />}
    </div>
  );
}

/** The PDFs this answer made in the project, to open them in the user's reader. */
function MadePdfs({ threadId, message }: { threadId: string; message: Message }) {
  const { t } = useT();
  const notify = useApp((s) => s.notify);
  const made = message.steps?.filter((step) => step.tool === "write_file" && step.status === "done" && isPdf(step.input));
  if (!made?.length) return null;
  return (
    <div className="flex flex-wrap gap-2">
      {[...new Set(made.map((step) => step.input))].map((path) => (
        <Button
          key={path}
          icon={<FileText size={12} />}
          title={path}
          onClick={() => void api.pdfOpen(threadId, path).catch(notify)}
        >
          {t("pdf.open", { name: path.split(/[\\/]/).at(-1) ?? path })}
        </Button>
      ))}
    </div>
  );
}

/** The user asked for a PDF, and the model didn't make one in the project. */
const wantsPdf = (request: Message | undefined, answer: Message) =>
  /\bpdf\b/i.test(request?.content ?? "") &&
  !request?.documents?.length &&
  !answer.steps?.some((step) => step.tool === "write_file" && step.status === "done" && isPdf(step.input));

/** Saves an answer as a PDF, and says so for a moment. */
function usePdf(text: string) {
  const [state, setState] = useState<"idle" | "busy" | "saved">("idle");
  async function run() {
    setState("busy");
    try {
      const saved = await savePdf(text);
      setState(saved ? "saved" : "idle");
      if (saved) setTimeout(() => setState("idle"), 2500);
    } catch (error) {
      setState("idle");
      useApp.getState().notify(error);
    }
  }
  return { state, run };
}

function SavePdf({ text }: { text: string }) {
  const { t } = useT();
  const { state, run } = usePdf(text);
  return (
    <Button
      className="self-start"
      icon={state === "saved" ? <Check size={12} /> : <FileDown size={12} />}
      busy={state === "busy"}
      onClick={() => void run()}
    >
      {t(state === "saved" ? "pdf.saved" : "pdf.save")}
    </Button>
  );
}

/** Under the last pictures: the same request again, while an image model is at hand. */
function OnceMore({
  threadId,
  request,
  asked,
}: {
  threadId: string;
  request: Message;
  asked: NonNullable<Message["drawing"]>;
}) {
  const { t } = useT();
  const possible = useApp((s) => makesPictures(s.model));
  const { send, notify } = useApp.getState();
  const [sending, setSending] = useState(false);
  if (!possible) return null;

  async function again() {
    setSending(true);
    try {
      const joined = await Promise.all((request.attachments ?? []).map((picture) => fromThread(threadId, picture)));
      await send(request.content, asSent(joined), asked);
    } catch (error) {
      notify(error);
    } finally {
      setSending(false);
    }
  }

  return (
    <Button
      className="self-start"
      icon={<RefreshCw size={12} />}
      busy={sending}
      title={t("picture.againHint")}
      onClick={() => void again()}
    >
      {t("picture.again")}
    </Button>
  );
}

function MessageMeta({ message }: { message: Message }) {
  const [copied, setCopied] = useState(false);
  const { t } = useT();
  const pdf = usePdf(message.content);
  const stopped = message.durationMs !== undefined && !message.error && !message.content && !message.pictures?.length;

  async function copy() {
    await navigator.clipboard.writeText(message.content);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <div className="flex items-center gap-2 text-[11px] text-faint">
      {message.model && <span>{message.model.model}</span>}
      {message.durationMs !== undefined && <span>· {duration(message.durationMs)}</span>}
      {stopped && <span>· {t("chat.stopped")}</span>}
      {message.content && (
        <button
          type="button"
          title={t("chat.copyAnswer")}
          onClick={() => void copy()}
          className="rounded p-0.5 hover:text-text"
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
        </button>
      )}
      {message.content && !message.error && (
        <button
          type="button"
          title={t("pdf.save")}
          aria-label={t("pdf.save")}
          disabled={pdf.state === "busy"}
          onClick={() => void pdf.run()}
          className="rounded p-0.5 hover:text-text"
        >
          {pdf.state === "saved" ? <Check size={12} /> : <FileDown size={12} />}
        </button>
      )}
    </div>
  );
}
