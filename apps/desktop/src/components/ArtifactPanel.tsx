import { convertFileSrc } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  AppWindow,
  Check,
  Copy,
  FolderDown,
  Image,
  LoaderCircle,
  RotateCw,
  ShieldCheck,
  SquareArrowOutUpRight,
  X,
} from "lucide-react";
import { type FormEvent, useEffect, useMemo, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import {
  type ArtifactSource,
  type ArtifactTab,
  type ArtifactVersion,
  pageTitle,
  suggestedName,
  threadArtifacts,
  useArtifacts,
  versionOf,
} from "../lib/artifacts";
import { errorText } from "../lib/format";
import { useApp } from "../lib/store";
import type { Project } from "../lib/types";
import { Button, type Option, Segmented, Select } from "./controls";
import { IconButton, cx } from "./ui";

const NO_VERSIONS: ArtifactVersion[] = [];

/** While the model writes a block, the preview catches up once it pauses this long. */
const WRITING_DELAY_MS = 700;

/**
 * The side panel where a code block runs (an "artifact"). It takes the place of the
 * right panel while open. The page is served by the backend on its own scheme and shown
 * in a sandboxed frame: no access to the app, its commands or the user's files.
 */
export function ArtifactPanel() {
  const shown = useArtifacts((s) => s.shown);
  return shown ? <Panel shown={shown} /> : null;
}

function Panel({ shown }: { shown: ArtifactSource }) {
  const tab = useArtifacts((s) => s.tab);
  const thread = useApp((s) => (s.selectedId ? s.details[s.selectedId] : undefined));
  const projects = useApp((s) => s.projects);
  const notify = useApp((s) => s.notify);
  const { t } = useT();
  const [reloads, setReloads] = useState(0);
  const [copied, setCopied] = useState(false);
  const [saving, setSaving] = useState(false);

  const messages = thread?.messages;
  const versions = useMemo(() => (messages ? threadArtifacts(messages) : NO_VERSIONS), [messages]);
  const index = versionOf(versions, shown.code, shown.at);
  const current: ArtifactSource = index >= 0 ? versions[index] : shown;
  // A block cut short (the answer was stopped) is shown as it is.
  const writing = index >= 0 && !versions[index].complete && thread?.status === "working";
  const project = projects.find((p) => p.id === thread?.projectId);

  const { kind, code } = current;
  const doc = useArtifactDocument(current.kind, current.code, writing);
  const title = pageTitle(code) ?? (kind === "svg" ? t("artifacts.image") : t("artifacts.app"));

  const versionOptions: Option<number>[] = versions.map((_, i) => ({
    value: i,
    label: t("artifacts.versionOption", { n: i + 1 }),
  }));
  if (index === -1) versionOptions.unshift({ value: -1, label: t("artifacts.versionElsewhere") });

  const tabs: Option<ArtifactTab>[] = [
    { value: "preview", label: t("artifacts.tabPreview") },
    { value: "code", label: t("artifacts.tabCode") },
  ];

  async function copy() {
    await navigator.clipboard.writeText(code);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <aside className="flex w-[45%] min-w-[420px] shrink-0 flex-col py-3 pr-3">
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-line bg-panel">
        <header className="flex h-11 shrink-0 items-center gap-2 border-b border-line pr-1.5 pl-3.5">
          <span className="shrink-0 text-muted">
            {kind === "svg" ? <Image size={14} /> : <AppWindow size={14} />}
          </span>
          <span className="min-w-0 truncate text-[13px] font-medium" title={title}>
            {title}
          </span>
          <span className="shrink-0 font-mono text-[11px] text-faint">{current.lang}</span>
          {versions.length > 1 && (
            <Select
              value={index}
              options={versionOptions}
              label={t("artifacts.version")}
              className="shrink-0"
              onChange={(i) => {
                const version = versions[i];
                if (version) useArtifacts.getState().select({ ...version, at: i });
              }}
            />
          )}
          {writing && (
            <span className="flex shrink-0 items-center gap-1 text-[11.5px] text-accent">
              <LoaderCircle size={12} className="animate-spin" />
              {t("artifacts.writing")}
            </span>
          )}
          <IconButton
            className="ml-auto"
            title={t("common.close")}
            onClick={() => useArtifacts.getState().close()}
          >
            <X size={15} />
          </IconButton>
        </header>

        <div className="flex h-10 shrink-0 items-center gap-1.5 border-b border-line pr-1.5 pl-2">
          <Segmented
            value={tab}
            options={tabs}
            label={t("artifacts.view")}
            onChange={(value) => useArtifacts.getState().setTab(value)}
          />
          <span title={t("artifacts.isolated")} className="ml-1 text-emerald-400/70">
            <ShieldCheck size={14} />
          </span>
          <div className="ml-auto flex items-center">
            <IconButton
              title={t("artifacts.reload")}
              disabled={tab !== "preview" || !doc.url}
              onClick={() => setReloads((n) => n + 1)}
            >
              <RotateCw size={14} />
            </IconButton>
            <IconButton title={copied ? t("common.copied") : t("artifacts.copyCode")} onClick={() => void copy()}>
              {copied ? <Check size={14} /> : <Copy size={14} />}
            </IconButton>
            <IconButton
              title={t("artifacts.openInBrowser")}
              onClick={() => void api.artifactOpenExternal(kind, code).catch(notify)}
            >
              <SquareArrowOutUpRight size={14} />
            </IconButton>
            {project && (
              <IconButton
                title={t("artifacts.saveToProject")}
                className={cx(saving && "bg-hover text-text")}
                onClick={() => setSaving((v) => !v)}
              >
                <FolderDown size={14} />
              </IconButton>
            )}
          </div>
        </div>

        {saving && project && (
          <SaveRow project={project} source={current} onDone={() => setSaving(false)} />
        )}

        <div className="relative min-h-0 flex-1">
          {/* Kept mounted on the Code tab, so the app keeps its state. */}
          <div className={cx("absolute inset-0", tab !== "preview" && "invisible")}>
            {doc.url ? (
              <iframe
                key={`${doc.url}#${reloads}`}
                src={doc.url}
                title={title}
                sandbox="allow-scripts allow-forms allow-modals"
                referrerPolicy="no-referrer"
                className="size-full border-0 bg-white"
              />
            ) : doc.error ? (
              <p className="selectable p-4 text-[12px] text-red-300">
                {t("artifacts.loadError", { error: doc.error })}
              </p>
            ) : (
              <div className="flex size-full items-center justify-center text-faint">
                <LoaderCircle size={16} className="animate-spin" />
              </div>
            )}
          </div>
          {tab === "code" && (
            <pre className="selectable absolute inset-0 overflow-auto bg-[#0e0e10] px-4 py-3 font-mono text-[12.5px] leading-[1.55] text-text">
              <code>{code}</code>
            </pre>
          )}
        </div>
      </div>
    </aside>
  );
}

/**
 * Hands the page to the backend and returns the URL it is served at. While the model
 * is still writing the block, it waits for a pause instead of reloading at every word.
 */
function useArtifactDocument(kind: ArtifactSource["kind"], code: string, writing: boolean) {
  const [doc, setDoc] = useState<{ url: string | null; error: string | null }>({ url: null, error: null });

  useEffect(() => {
    let cancelled = false;
    const timer = setTimeout(
      () => {
        api
          .artifactPut(kind, code)
          .then((id) => !cancelled && setDoc({ url: convertFileSrc(id, "artifact"), error: null }))
          .catch((error: unknown) => !cancelled && setDoc({ url: null, error: errorText(error) }));
      },
      writing ? WRITING_DELAY_MS : 0,
    );
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [kind, code, writing]);

  return doc;
}

/** The file name to save under, directly in the project folder. */
function SaveRow({
  project,
  source,
  onDone,
}: {
  project: Project;
  source: ArtifactSource;
  onDone: () => void;
}) {
  const notify = useApp((s) => s.notify);
  const inform = useApp((s) => s.inform);
  const { t } = useT();
  const [name, setName] = useState(() => suggestedName(source));
  const [busy, setBusy] = useState(false);

  async function save(event: FormEvent) {
    event.preventDefault();
    const file = name.trim();
    setBusy(true);
    try {
      let result = await api.artifactSave(project.id, file, source.kind, source.code, false);
      if (result.status === "exists") {
        const replace = await ask(t("artifacts.overwriteConfirm", { name: file, project: project.name }), {
          title: "LampixIA",
          kind: "warning",
          okLabel: t("artifacts.overwrite"),
          cancelLabel: t("common.cancel"),
        });
        if (!replace) return;
        result = await api.artifactSave(project.id, file, source.kind, source.code, true);
      }
      if (result.status === "saved") {
        inform(t("artifacts.saved", { name: file, project: project.name }));
        onDone();
      }
    } catch (error) {
      notify(error);
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={(e) => void save(e)} className="flex shrink-0 flex-col gap-1.5 border-b border-line px-3 py-2.5">
      <div className="flex items-center gap-1.5">
        <input
          autoFocus
          value={name}
          aria-label={t("artifacts.fileName")}
          placeholder={t("artifacts.fileName")}
          spellCheck={false}
          onChange={(e) => setName(e.target.value)}
          onKeyDown={(e) => e.key === "Escape" && onDone()}
          className="h-7 min-w-0 flex-1 rounded-md border border-line bg-bg px-2 font-mono text-[12px] text-text outline-none focus:border-faint"
        />
        <Button type="submit" variant="primary" busy={busy} disabled={!name.trim()}>
          {t("common.save")}
        </Button>
        <Button variant="ghost" onClick={onDone}>
          {t("common.cancel")}
        </Button>
      </div>
      <p className="truncate text-[11px] text-faint" title={project.path}>
        {t("artifacts.saveHint", { project: project.name })}
      </p>
    </form>
  );
}
