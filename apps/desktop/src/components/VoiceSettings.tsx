import { Mic, RefreshCw } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { useI18n, useT } from "../i18n";
import { api } from "../lib/api";
import { useApp } from "../lib/store";
import type { Microphone, VoiceSettings } from "../lib/types";
import { VOICE_LANGUAGES, VOICE_SHORTCUT, useVoice } from "../lib/voice";
import { type Option, Select, Spinner } from "./controls";
import { TaskProgress } from "./Tasks";
import { IconButton } from "./ui";
import { VoiceModels, VoicePrivacy, VoiceSetup, useVoiceTask } from "./Voice";

/** Voice dictation: what to install, then who listens, in which language, on which microphone. */
export function VoiceSection() {
  const { t } = useT();
  const status = useVoice((s) => s.status);
  useEffect(() => void useVoice.getState().load(), []);

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <Mic size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("voice.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">
            {t("voice.intro")} {t("voice.how", { shortcut: VOICE_SHORTCUT })}
          </p>
        </div>
      </div>
      <div className="space-y-4 px-4 py-4 text-[12px]">
        {status?.ready ? <Choices /> : <VoiceSetup />}
        <VoicePrivacy />
      </div>
    </section>
  );
}

function Choices() {
  const { t } = useT();
  const lang = useI18n((s) => s.lang);
  const status = useVoice((s) => s.status);
  const task = useVoiceTask();
  const [microphones, setMicrophones] = useState<Microphone[] | null>(null);
  /** The words typed; `null` shows the saved ones. */
  const [words, setWords] = useState<string | null>(null);

  const list = () => {
    setMicrophones(null);
    // A computer without sound has none: nothing to say about it here.
    api.voiceMicrophones().then(setMicrophones, () => setMicrophones([]));
  };
  useEffect(list, []);

  const languages = useMemo<Option<string>[]>(() => {
    const names = new Intl.DisplayNames([lang], { type: "language" });
    const all = VOICE_LANGUAGES.map((value) => {
      const name = names.of(value) ?? value;
      return { value, label: name.charAt(0).toLocaleUpperCase(lang) + name.slice(1) };
    }).sort((a, b) => a.label.localeCompare(b.label, lang));
    return [
      { value: "app", label: t("voice.languageApp", { name: names.of(lang) ?? lang }) },
      { value: "auto", label: t("voice.languageAuto") },
      ...all,
    ];
  }, [lang, t]);

  if (!status) return null;
  const { settings } = status;
  const save = (changes: Partial<VoiceSettings>) =>
    useVoice
      .getState()
      .save(changes)
      .catch((error: unknown) => useApp.getState().notify(error));

  const known = microphones?.some((m) => m.id === settings.microphone);
  const inputs: Option<string>[] = [
    { value: "", label: t("voice.microphoneDefault") },
    ...(microphones ?? []).map((m) => ({ value: m.id, label: m.name })),
    // Unplugged: the default one takes its place until it is back.
    ...(settings.microphone && microphones && !known
      ? [{ value: settings.microphone, label: t("voice.microphoneGone") }]
      : []),
  ];

  async function saveWords() {
    if (words === null) return;
    if (words.trim() !== settings.words) await save({ words });
    setWords(null);
  }

  return (
    <>
      <div>
        <h3 className="mb-1.5 text-[12.5px] text-text">{t("voice.quality")}</h3>
        <VoiceModels
          models={status.models}
          value={status.model}
          recommended={status.recommended}
          onCpu={status.onCpu}
          onChange={(model) => void save({ model })}
          onGet={task ? undefined : (model) => void useVoice.getState().setup(model, null)}
        />
        {task && <TaskProgress task={task} className="mt-2" />}
      </div>

      <div>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-[12.5px] text-text">{t("voice.language")}</span>
          <Select
            label={t("voice.language")}
            value={settings.language}
            options={languages}
            onChange={(language) => void save({ language })}
            className="max-w-64"
          />
        </div>
        <p className="mt-1 text-[11.5px] leading-relaxed text-muted">{t("voice.languageHint")}</p>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-[12.5px] text-text">{t("voice.microphone")}</span>
        <span className="flex min-w-0 items-center gap-1">
          {microphones ? (
            <IconButton title={t("voice.microphoneRefresh")} aria-label={t("voice.microphoneRefresh")} onClick={list}>
              <RefreshCw size={12} />
            </IconButton>
          ) : (
            <Spinner size={12} />
          )}
          <Select
            label={t("voice.microphone")}
            value={settings.microphone ?? ""}
            options={inputs}
            onChange={(id) => void save({ microphone: id || null })}
            className="max-w-72 min-w-0"
          />
        </span>
      </div>

      <label className="block">
        <span className="text-[12.5px] text-text">{t("voice.words")}</span>
        <input
          type="text"
          value={words ?? settings.words}
          maxLength={400}
          placeholder={t("voice.wordsExample")}
          onChange={(event) => setWords(event.target.value)}
          onBlur={() => void saveWords()}
          onKeyDown={(event) => event.key === "Enter" && void saveWords()}
          className="mt-1.5 h-8 w-full rounded-md border border-line bg-bg px-2.5 text-[12px] text-text outline-none placeholder:text-faint focus:border-faint"
        />
        <span className="mt-1 block text-[11.5px] leading-relaxed text-muted">{t("voice.wordsHint")}</span>
      </label>
    </>
  );
}
