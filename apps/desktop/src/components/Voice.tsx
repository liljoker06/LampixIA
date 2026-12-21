import { Download, Mic, ShieldCheck, TriangleAlert } from "lucide-react";
import { type RefObject, memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Key, useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { bytes } from "../lib/format";
import type { VoiceModel } from "../lib/types";
import { type Dictation, VOICE_SHORTCUT, VOICE_SUBJECT, glue, isVoiceShortcut, useVoice } from "../lib/voice";
import { Button, Pill, Segmented, Spinner } from "./controls";
import { TaskProgress } from "./Tasks";
import { IconButton, cx } from "./ui";

/** The install of a voice model under way. */
export const useVoiceTask = () =>
  useEngines((s) => s.tasks.find((task) => task.state === "running" && task.subject.startsWith(VOICE_SUBJECT)));

/** The microphone of the message box: it opens and closes it, or offers to install what listens. */
export function VoiceButton({ input }: { input: RefObject<HTMLTextAreaElement | null> }) {
  const { t } = useT();
  const stage = useVoice((s) => s.dictation?.stage);
  const ready = useVoice((s) => s.status?.ready);
  const task = useVoiceTask();
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!useVoice.getState().status) void useVoice.getState().load();
  }, []);
  // Installed: the microphone itself is next.
  useEffect(() => {
    if (ready) setOpen(false);
  }, [ready]);

  async function press() {
    const voice = useVoice.getState();
    if (voice.dictation) return voice.dictation.stage === "finishing" ? voice.cancel() : voice.finish();
    if (!voice.status) await voice.load();
    if (!useVoice.getState().status?.ready) return setOpen((value) => !value);
    const box = input.current;
    const length = box?.value.length ?? 0;
    await voice.begin(box?.selectionStart ?? length, box?.selectionEnd ?? length);
  }

  // The latest `press`, for a listener that stays.
  const latest = useRef(press);
  latest.current = press;
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isVoiceShortcut(event)) return;
      event.preventDefault();
      void latest.current();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Like the other panels of the message box: open until a click elsewhere or Escape.
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const title = stage
    ? t(stage === "finishing" ? "voice.finishing" : "voice.stop", { shortcut: VOICE_SHORTCUT })
    : t(task ? "voice.installing" : "voice.start", { shortcut: VOICE_SHORTCUT });

  return (
    <div ref={root} className="shrink-0">
      <IconButton
        title={title}
        aria-label={title}
        aria-pressed={!!stage}
        aria-expanded={ready ? undefined : open}
        // The message box keeps its cursor.
        onMouseDown={(event) => event.preventDefault()}
        onClick={() => void press()}
        className={cx(stage && stage !== "finishing" && "bg-accent/15 text-accent! hover:bg-accent/25")}
      >
        {stage === "finishing" || (task && !stage) ? <Spinner size={14} /> : stage ? <Bars /> : <Mic size={15} />}
      </IconButton>

      {open && (
        <div
          role="dialog"
          aria-label={t("voice.title")}
          className="absolute bottom-full left-0 z-30 mb-2 max-h-[calc(100vh-5rem)] w-96 max-w-full overflow-y-auto rounded-xl border border-line bg-elev p-3 text-[12px] shadow-2xl shadow-shade"
        >
          <h2 className="text-[13px] font-medium text-text">{t("voice.title")}</h2>
          <p className="mt-1 leading-relaxed text-muted">{t("voice.intro")}</p>
          <VoiceSetup className="mt-3" />
          <VoicePrivacy className="mt-3 border-t border-line pt-2.5" />
        </div>
      )}
    </div>
  );
}

/** How much each bar follows the voice. */
const BARS = [0.55, 1, 0.75, 0.45];

function Bars() {
  const level = useVoice((s) => s.level);
  return (
    <span aria-hidden className="flex h-4 items-center gap-[2.5px]">
      {BARS.map((share, i) => (
        <span
          key={i}
          className="w-[2.5px] rounded-full bg-current transition-[height] duration-100 ease-out"
          style={{ height: 3 + 13 * share * level }}
        />
      ))}
    </span>
  );
}

export function VoicePrivacy({ className }: { className?: string }) {
  const { t } = useT();
  return (
    <p className={cx("flex items-start gap-1.5 text-[11.5px] leading-relaxed text-muted", className)}>
      <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/80" />
      {t("voice.privacy")}
    </p>
  );
}

export const MODEL_NAMES: Record<string, { name: Key; hint: Key }> = {
  base: { name: "voice.light", hint: "voice.lightHint" },
  small: { name: "voice.balanced", hint: "voice.balancedHint" },
  "large-v3-turbo": { name: "voice.accurate", hint: "voice.accurateHint" },
};

/** What to install first: how well it listens, and what runs it. */
export function VoiceSetup({ className }: { className?: string }) {
  const { t } = useT();
  const status = useVoice((s) => s.status);
  const error = useVoice((s) => s.statusError);
  const setup = useVoice((s) => s.setup);
  const task = useVoiceTask();
  const [variant, setVariant] = useState<string | null>(null);
  const [model, setModel] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  if (!status) {
    return (
      <div className={className}>
        {error ? <p className="selectable break-words text-red-300/90">{error}</p> : <Spinner size={13} />}
      </div>
    );
  }
  if (status.unsupported) {
    return (
      <p className={cx("selectable flex items-start gap-1.5 leading-relaxed text-amber-300/90", className)}>
        <TriangleAlert size={13} className="mt-0.5 shrink-0" />
        {status.unsupported}
      </p>
    );
  }
  if (task) return <TaskProgress task={task} className={className} />;

  const builds = status.engineInstalled ? [] : status.variants;
  const build = builds.find((v) => v.id === variant) ?? builds.find((v) => v.recommended) ?? builds[0];
  const wanted = model ?? build?.model ?? status.recommended;
  const chosen = status.models.find((m) => m.id === wanted) ?? status.models[0];
  const onCpu = build ? build.backend === "cpu" : status.onCpu;
  const size = (build?.size ?? 0) + (chosen.installed ? 0 : chosen.size);

  async function install() {
    setStarting(true);
    await setup(chosen.id, build?.id ?? null);
    setStarting(false);
  }

  return (
    <div className={className}>
      <VoiceModels
        models={status.models}
        value={chosen.id}
        recommended={build?.model ?? status.recommended}
        onCpu={onCpu}
        onChange={setModel}
      />
      {builds.length > 1 && (
        <div className="mt-3 flex items-center justify-between gap-2">
          <span className="text-[12.5px] text-text">{t("voice.runsOn")}</span>
          <Segmented
            label={t("voice.runsOn")}
            value={build.id}
            options={builds.map((v) => ({ value: v.id, label: v.label, title: v.note ?? bytes(v.size) }))}
            onChange={setVariant}
          />
        </div>
      )}
      <div className="mt-3 flex items-center justify-between gap-3">
        <span className="text-[11.5px] text-muted">
          {size > 0 && t("voice.download", { size: bytes(size) })}
        </span>
        <Button variant="primary" icon={<Download size={12} />} busy={starting} onClick={() => void install()}>
          {t("common.install")}
        </Button>
      </div>
    </div>
  );
}

/** The models that listen, one to choose. `onGet`: those not there yet have their own button. */
export function VoiceModels({
  models,
  value,
  recommended,
  onCpu,
  onChange,
  onGet,
}: {
  models: VoiceModel[];
  value: string | null;
  recommended: string;
  onCpu: boolean;
  onChange: (id: string) => void;
  onGet?: (id: string) => void;
}) {
  const { t } = useT();
  return (
    <div role="radiogroup" aria-label={t("voice.quality")} className="space-y-1">
      {models.map((model) => {
        const chosen = model.id === value;
        const names = MODEL_NAMES[model.id];
        const missing = !!onGet && !model.installed;
        return (
          <div
            key={model.id}
            className={cx(
              "flex items-center gap-2 rounded-lg border pr-2 transition-colors",
              chosen ? "border-accent/50 bg-accent/[0.07]" : "border-line hover:bg-hover",
            )}
          >
            <button
              type="button"
              role="radio"
              aria-checked={chosen}
              disabled={missing}
              onClick={() => onChange(model.id)}
              className="min-w-0 flex-1 rounded-lg px-2.5 py-2 text-left outline-none focus-visible:bg-hover"
            >
              <span className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
                <span className="text-[12.5px] text-text">{t(names.name)}</span>
                <span className="text-[11px] text-faint">
                  {model.name} · {bytes(model.size)}
                </span>
                {model.id === recommended && <Pill className="border-accent/40 text-accent">{t("voice.recommended")}</Pill>}
              </span>
              <span className="mt-0.5 block text-[11.5px] leading-relaxed text-muted">
                {t(names.hint)}
                {onCpu && model.id === "large-v3-turbo" && (
                  <span className="text-amber-300/90"> {t("voice.lateOnCpu")}</span>
                )}
              </span>
            </button>
            {missing && (
              <Button icon={<Download size={12} />} onClick={() => onGet(model.id)}>
                {t("voice.get")}
              </Button>
            )}
          </div>
        );
      })}
    </div>
  );
}

const split = (text: string) => text.split(/\s+/).filter(Boolean);

/** The message while it is dictated: it looks like the message box, and each word fades in. */
export function Spoken({ dictation }: { dictation: Dictation }) {
  const { t } = useT();
  const { before, after, settled, live } = dictation;
  const preparing = dictation.stage === "preparing";
  /** The engine takes its time to start: most often, nobody would notice. */
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!preparing) return;
    const timer = setTimeout(() => setSlow(true), 900);
    return () => clearTimeout(timer);
  }, [preparing]);
  const cursor = useRef<HTMLSpanElement>(null);
  const known = useRef<string[]>([]);
  const sure = split(settled);
  const words = [...sure, ...split(live)];
  // Whisper may change its mind on a word: it fades in again, and the others stay.
  const first = words.findIndex((word, i) => word !== known.current[i]);

  useLayoutEffect(() => {
    known.current = words;
    cursor.current?.scrollIntoView({ block: "nearest" });
  });

  const said = words.join(" ");
  const bar = <span ref={cursor} aria-hidden className="voice-cursor" />;
  if (!said && !before && !after) {
    return (
      <div className="text-[13.5px] leading-relaxed text-faint">
        {bar}
        {t(preparing && slow ? "voice.speakAlready" : "voice.speak")}
      </div>
    );
  }
  return (
    <div className="max-h-60 overflow-y-auto text-[13.5px] leading-relaxed break-words whitespace-pre-wrap">
      {before}
      {glue(before, said)}
      {words.map((word, i) => (
        <Word key={`${i} ${word}`} text={i > 0 ? ` ${word}` : word} live={i >= sure.length} rank={i - first} />
      ))}
      {bar}
      {glue(before + said, after)}
      {after}
    </div>
  );
}

/** `rank`: its place among the words that come together, one after the other. */
const Word = memo(function Word({ text, live, rank }: { text: string; live: boolean; rank: number }) {
  // As it was when it came: changed later, the delay would play it again.
  const [delay] = useState(() => Math.max(0, Math.min(rank, 14)) * 35);
  return (
    <span className={cx("voice-word", live && "text-muted")} style={{ animationDelay: `${delay}ms` }}>
      {text}
    </span>
  );
});
