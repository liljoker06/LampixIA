import { ArrowUp, Globe, GlobeOff, LoaderCircle, Square } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { duration } from "../lib/format";
import { useApp } from "../lib/store";
import { useWeb } from "../lib/web";
import { ModelPicker } from "./ModelPicker";
import { cx, useNow } from "./ui";

export function Composer() {
  const selectedId = useApp((s) => s.selectedId);
  const status = useApp((s) => s.threads.find((t) => t.id === s.selectedId)?.status);
  const model = useApp((s) => s.model);
  const send = useApp((s) => s.send);
  const stop = useApp((s) => s.stop);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const input = useRef<HTMLTextAreaElement>(null);
  const { t } = useT();

  const running = status === "working";
  const canSend = !!text.trim() && !!model && !running && !sending;

  // Grow with the text, up to a limit.
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  }, [text]);

  useEffect(() => input.current?.focus(), [selectedId]);

  async function submit() {
    if (!canSend) return;
    const content = text;
    setText("");
    setSending(true);
    const sent = await send(content);
    setSending(false);
    if (!sent) setText(content);
  }

  return (
    <div className="shrink-0 px-6 pb-5">
      <div className="mx-auto max-w-3xl">
        {running && <RunningBar onStop={() => void stop()} />}
        <div className="rounded-2xl border border-line bg-panel px-4 pt-3 pb-2.5 shadow-xl shadow-black/30 focus-within:border-[#35353c]">
          <textarea
            ref={input}
            rows={1}
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void submit();
              }
            }}
            placeholder={model ? t("chat.placeholder") : t("chat.placeholderNoModel")}
            className="block w-full resize-none bg-transparent text-[13.5px] leading-relaxed outline-none placeholder:text-faint"
          />
          <div className="mt-2 flex items-center gap-2">
            <span className="text-[11px] text-faint">{t("chat.keyHint")}</span>
            <div className="ml-auto flex items-center gap-1.5">
              <WebToggle />
              <ModelPicker />
              {running ? (
                <button
                  type="button"
                  title={t("common.stop")}
                  onClick={() => void stop()}
                  className="inline-flex size-8 items-center justify-center rounded-full bg-text text-bg hover:opacity-90"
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
                    "inline-flex size-8 items-center justify-center rounded-full transition-colors",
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
        "flex items-center gap-1 rounded-md px-2 py-1 text-[12px] transition-colors hover:bg-hover",
        enabled ? "text-accent" : "text-faint hover:text-muted",
      )}
    >
      {enabled ? <Globe size={13} /> : <GlobeOff size={13} />}
      <span>{t("web.toggleLabel")}</span>
    </button>
  );
}

function RunningBar({ onStop }: { onStop: () => void }) {
  const startedAt = useApp((s) => (s.selectedId ? s.details[s.selectedId]?.messages.at(-1)?.createdAt : undefined));
  const modelName = useApp((s) => s.threads.find((t) => t.id === s.selectedId)?.model?.model);
  const now = useNow(1000);
  const { t } = useT();

  return (
    <div className="mb-2 flex items-center gap-2 px-1 text-[12px] text-muted">
      <LoaderCircle size={13} className="animate-spin text-accent" />
      <span>
        {modelName ? t("chat.answering", { model: modelName }) : t("chat.modelAnswering")}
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
