import { ask } from "@tauri-apps/plugin-dialog";
import { Boxes, Download, Eye, Image, Play, Power, Trash2, Unplug, WandSparkles } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { type Translator, backendLanguage, useI18n, useT } from "../i18n";
import { modelSubject, runningFor, useEngines } from "../lib/engines";
import { bytes, contextLabel, params, percent, since } from "../lib/format";
import { CONTEXTS, useHub } from "../lib/hub";
import { useStorage } from "../lib/storage";
import { useApp } from "../lib/store";
import { libraryCandidate, useTesting, useTrialTask, useTrials } from "../lib/trials";
import type { Device, LocalModel, OllamaModel, ServerInfo, TrialCandidate } from "../lib/types";
import {
  Button,
  DEVICE_LABEL,
  Pill,
  Segmented,
  Select,
  Slotted,
  Spinner,
  contextOptions,
  deviceHelp,
  deviceOptions,
} from "./controls";
import { TaskProgress } from "./Tasks";
import { TestButton, TrialDetails, VerdictButton } from "./Trial";
import { useNow } from "./ui";

/** Models on disk (Djinio library and Ollama) and the one loaded in the built-in server. */
export function InstalledModels() {
  const { t } = useT();
  const local = useEngines((s) => s.local);
  const loading = useEngines((s) => s.localLoading);
  const error = useEngines((s) => s.localError);
  const server = useEngines((s) => s.server);
  const setView = useApp((s) => s.setView);
  const now = useNow(60_000);

  // The models are on a drive that isn't there: not the same as having none.
  const unplugged = useStorage((s) => (s.info && !s.info.connected ? s.info.modelsDir : null));
  useEffect(() => {
    void useStorage.getState().load();
  }, []);

  // The pieces of image models run nothing by themselves: they come last, on their own.
  const models = local?.djinio.filter((m) => m.kind !== "part" && m.kind !== "voice") ?? [];
  const voices = local?.djinio.filter((m) => m.kind === "voice") ?? [];
  const pieces = local?.djinio.filter((m) => m.kind === "part") ?? [];
  const empty = local && !unplugged && models.length === 0 && local.ollama.length === 0;

  // The backend writes its errors in the language of the moment: ask again in the new one.
  const lang = useI18n((s) => s.lang);
  const fetchedIn = useRef(lang);
  useEffect(() => {
    if (fetchedIn.current === lang) return;
    fetchedIn.current = lang;
    void backendLanguage().then(() => useEngines.getState().refreshLocal());
  }, [lang]);

  return (
    <section className="space-y-3">
      <div className="flex items-center gap-2">
        <h2 className="text-[13px] font-medium">{t("local.title")}</h2>
        {loading && <Spinner size={12} />}
        <Button variant="ghost" className="ml-auto" icon={<Boxes size={12} />} onClick={() => setView("hub")}>
          {t("local.findModels")}
        </Button>
      </div>

      {server && <LoadedServer server={server} />}

      {error && !local && <p className="selectable text-[12px] break-words text-red-300/90">{error}</p>}

      {unplugged && (
        <div className="flex items-start gap-2 rounded-xl border border-amber-500/30 bg-amber-500/[0.05] px-4 py-3 text-[12px] leading-relaxed text-amber-300/90">
          <Unplug size={14} className="mt-0.5 shrink-0" />
          <div className="min-w-0">
            <p>{t("storage.disconnected")}</p>
            <p className="selectable break-all font-mono text-[11.5px] text-muted">{unplugged}</p>
          </div>
        </div>
      )}

      {empty && (
        <div className="rounded-xl border border-dashed border-line px-4 py-8 text-center text-[12.5px] text-muted">
          {t("local.empty")}
          <br />
          <Slotted
            text={t("local.emptyHint")}
            slots={{
              link: (
                <button type="button" className="text-accent underline underline-offset-2" onClick={() => setView("hub")}>
                  {t("local.modelsLink")}
                </button>
              ),
            }}
          />
        </div>
      )}

      {models.length > 0 && (
        <Group title={t("local.library")} hint={t("local.libraryHint")}>
          {models.map((model) => (
            <DjinioModelRow key={model.id} model={model} now={now} />
          ))}
        </Group>
      )}

      {local && (local.ollama.length > 0 || !local.ollamaReachable) && (
        <Group title="Ollama" hint={local.ollamaReachable ? undefined : t("local.unreachable")}>
          {!local.ollamaReachable && <p className="px-3 py-3 text-[12px] text-faint">{t("local.ollamaDown")}</p>}
          {local.ollama.map((model) => (
            <OllamaModelRow key={model.name} model={model} now={now} />
          ))}
        </Group>
      )}

      {voices.length > 0 && (
        <Group title={t("voice.title")} hint={t("local.voicesHint")}>
          {voices.map((voice) => (
            <PieceRow key={voice.id} piece={voice} />
          ))}
        </Group>
      )}

      {pieces.length > 0 && (
        <Group title={t("local.pieces")} hint={t("local.piecesHint")}>
          {pieces.map((piece) => (
            <PieceRow key={piece.id} piece={piece} />
          ))}
        </Group>
      )}
    </section>
  );
}

function LoadedServer({ server }: { server: ServerInfo }) {
  const { t, tn } = useT();
  const unload = useEngines((s) => s.unload);
  const model = useEngines((s) => s.local?.djinio.find((m) => m.id === server.modelId));
  const [busy, setBusy] = useState(false);

  return (
    <div className="flex items-center gap-3 rounded-xl border border-emerald-500/30 bg-emerald-500/[0.05] px-4 py-3">
      <span className="size-2 shrink-0 rounded-full bg-emerald-400" />
      <div className="min-w-0 flex-1">
        <div className="truncate text-[12.5px] text-text">
          <Slotted
            text={t("local.loadedModel")}
            slots={{
              name: <span className="font-medium">{model ? `${shortRepo(model.repo)} ${model.quant}` : server.alias}</span>,
            }}
          />
        </div>
        <div className="mt-0.5 text-[11.5px] text-muted">
          {[
            DEVICE_LABEL[server.device],
            ...(server.kind === "image"
              ? [t(server.sees ? "local.changesPictures" : "local.makesPictures")]
              : [
                  t("local.context", { size: contextLabel(server.context) }),
                  server.gpuLayers > 0 ? tn("local.gpuLayers", server.gpuLayers) : `${percent(1)} CPU`,
                  ...(server.sees ? [t("local.readsPictures")] : []),
                ]),
            // A string: a port is not a quantity to format.
            t("local.port", { port: String(server.port) }),
          ].join(" · ")}
        </div>
      </div>
      <Button
        icon={<Power size={12} />}
        busy={busy}
        onClick={() => {
          setBusy(true);
          void unload().finally(() => setBusy(false));
        }}
      >
        {t("local.unload")}
      </Button>
    </div>
  );
}

/** Asks, then deletes a model or a piece from the library; the image models left without it are named. */
async function removeFromLibrary(t: Translator["t"], model: LocalModel) {
  const facts = { name: `${shortRepo(model.repo)} ${model.quant}`, size: bytes(sizeOnDisk(model)) };
  const yes = await ask(
    model.usedBy.length > 0
      ? t("local.confirmDeleteUsed", { ...facts, names: model.usedBy.join(", ") })
      : t("local.confirmDelete", facts),
    { title: "Djinio", kind: "warning", okLabel: t("common.delete"), cancelLabel: t("common.cancel") },
  );
  if (yes) await useEngines.getState().deleteModel("djinio", model.id);
}

/** What an image model lacks before it can run, in words; empty when it is complete. */
function lackingWords(t: Translator["t"], image: NonNullable<LocalModel["image"]>): string[] {
  const roles = new Set(image.parts.filter((part) => !part.installed).map((part) => part.role));
  return [
    ...(roles.has("encoder") ? [t("local.lackingEncoder")] : []),
    ...(roles.has("decoder") ? [t("local.lackingDecoder")] : []),
    ...(image.engineMissing ? [t("local.lackingEngine")] : []),
  ];
}

function DjinioModelRow({ model, now }: { model: LocalModel; now: number }) {
  const { t } = useT();
  const server = useEngines((s) => s.server);
  const loadingId = useEngines((s) => s.loading);
  const llama = useEngines((s) => s.runtimes.find((r) => r.id === "llama-cpp"));
  const load = useEngines((s) => s.load);
  const task = useEngines((s) => runningFor(s.tasks, modelSubject(model.repo, model.quant, "djinio")));
  const hubDevice = useHub((s) => s.device);
  const hubContext = useHub((s) => s.context);
  const testing = useTesting();
  const trial = useTrials((s) => s.trials.find((t) => t.modelId === model.id));
  const underTest = !!useTrialTask(libraryCandidate(model));
  const [details, setDetails] = useShownAfterTest(underTest);
  const [form, setForm] = useState(false);

  const maxContext = model.meta?.contextLength ?? null;
  const fitting = CONTEXTS.filter((c) => maxContext === null || c <= maxContext);
  const contexts = fitting.length > 0 ? fitting : [maxContext ?? 4096];
  const [device, setDevice] = useState<Device>(hubDevice);
  const [context, setContext] = useState(() => (contexts.includes(hubContext) ? hubContext : (contexts.at(-1) ?? 4096)));

  const loaded = server?.modelId === model.id;
  const loading = loadingId === model.id;
  const pictures = model.kind === "image";
  // Nothing to be done about it here, unlike what an image model lacks.
  const unusable =
    pictures && !model.image?.family
      ? t("model.unknownFamily")
      : pictures || model.kind === "text"
        ? null
        : t("model.notForChat");
  const lacks = pictures && !unusable && model.image ? lackingWords(t, model.image) : [];
  // The file it changes pictures with comes along, but isn't needed to run it.
  const { parts = [], eyes = null } = model.image ?? {};
  const missing = [...parts, ...(eyes ? [eyes] : [])].reduce((sum, part) => sum + (part.installed ? 0 : part.size), 0);
  const blocked = unusable ?? (model.kind === "text" && llama && !llama.installed ? t("local.noEngine") : null);

  return (
    <div className="px-3 py-2.5">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[12.5px] text-text" title={model.repo}>
              {shortRepo(model.repo)}
            </span>
            <span className="shrink-0 font-mono text-[11px] text-muted">{model.quant}</span>
            {pictures && (
              <Pill title={t("runtimes.picturesHint")}>
                <Image size={11} /> {t("local.pictures")}
              </Pill>
            )}
            {model.image?.edits && (!eyes || eyes.installed) && (
              <Pill title={t("attach.changesHint")}>
                <WandSparkles size={11} /> {t("attach.changes")}
              </Pill>
            )}
            {model.projector && (
              <Pill title={t("attach.seesHint")}>
                <Eye size={11} /> {t("attach.sees")}
              </Pill>
            )}
            {loaded && <Pill className="border-emerald-500/30 text-emerald-300">{t("local.loaded")}</Pill>}
            {trial && !underTest && <VerdictButton trial={trial} open={details} onToggle={() => setDetails(!details)} />}
          </div>
          <div className="mt-0.5 truncate text-[11px] text-faint">
            {[
              bytes(sizeOnDisk(model)),
              model.params !== null ? t("local.params", { params: params(model.params) }) : null,
              maxContext !== null ? t("local.maxContext", { size: contextLabel(maxContext) }) : null,
              t("local.installedAgo", { ago: since(model.installedAt, now) }),
            ]
              .filter(Boolean)
              .join(" · ")}
          </div>
          {model.usedBy.length > 0 && (
            <p className="mt-0.5 text-[11px] text-muted">{t("local.alsoReads", { names: model.usedBy.join(", ") })}</p>
          )}
          {unusable && <p className="mt-0.5 text-[11px] text-amber-300/90">{unusable}</p>}
          {lacks.length > 0 && !task && (
            <p className="mt-0.5 text-[11px] text-amber-300/90">{t("local.lacks", { names: lacks.join(", ") })}</p>
          )}
        </div>
        {model.kind === "text" && !underTest && !loading && (
          <TestButton
            candidate={() => libraryCandidate(model)}
            name={shortRepo(model.repo)}
            again={!!trial}
            blocked={blocked ?? (loadingId ? t("common.loading") : null)}
          />
        )}
        {loading ? (
          <span className="flex items-center gap-1.5 text-[11.5px] text-muted">
            <Spinner size={12} /> {t("common.loading")}
          </span>
        ) : lacks.length > 0 ? (
          <Button
            icon={<Download size={12} />}
            disabled={!!task}
            onClick={() => void useEngines.getState().completeModel(model)}
          >
            {missing > 0
              ? t(model.image?.engineMissing ? "local.completeSizeEngine" : "local.completeSize", { size: bytes(missing) })
              : t("local.complete")}
          </Button>
        ) : (
          !loaded &&
          !underTest && (
            <Button
              icon={<Play size={12} />}
              disabled={!!blocked || !!loadingId || testing}
              title={blocked ?? (testing ? t("trial.busy") : null) ?? t(pictures ? "local.loadPicturesHint" : "local.loadHint")}
              onClick={() => setForm((v) => !v)}
            >
              {t("local.load")}
            </Button>
          )
        )}
        <Button
          variant="danger"
          className="w-7 px-0!"
          title={t("local.deleteFromDisk")}
          disabled={loading || underTest}
          onClick={() => void removeFromLibrary(t, model)}
        >
          <Trash2 size={12} />
        </Button>
      </div>

      {task && <TaskProgress task={task} className="mt-2" />}
      <TrialDetails candidate={libraryCandidate(model)} trial={trial} open={details} />

      {form && !loaded && !loading && lacks.length === 0 && (
        <div className="mt-2 rounded-lg border border-line bg-bg p-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <Segmented label={t("controls.hardware")} value={device} options={deviceOptions(t)} onChange={setDevice} />
            {!pictures && (
              <Select
                label={t("controls.contextSize")}
                value={context}
                options={contextOptions(t, contexts)}
                onChange={setContext}
              />
            )}
            <Button
              variant="primary"
              className="ml-auto"
              icon={<Play size={12} />}
              onClick={() => {
                setForm(false);
                void load(model.id, device, context);
              }}
            >
              {server ? t("local.replaceLoaded") : t("local.load")}
            </Button>
          </div>
          <p className="mt-1.5 text-[11px] text-faint">
            {deviceHelp(t, device)} {t("local.loadNote")}
          </p>
        </div>
      )}
    </div>
  );
}

/** A piece of image models: who needs it, or that it can go. Or a model that takes dictation. */
function PieceRow({ piece }: { piece: LocalModel }) {
  const { t } = useT();
  return (
    <div className="flex items-center gap-3 px-3 py-2">
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="truncate text-[12px] text-muted" title={piece.repo}>
            {shortRepo(piece.repo)}
          </span>
          <span className="shrink-0 font-mono text-[11px] text-faint">{piece.quant}</span>
        </div>
        <div className="mt-0.5 text-[11px] text-faint">
          {bytes(sizeOnDisk(piece))}
          {piece.kind === "part" &&
            ` · ${
              piece.usedBy.length > 0
                ? t("local.pieceUsedBy", { names: piece.usedBy.join(", ") })
                : t("local.pieceUnused")
            }`}
        </div>
      </div>
      <Button
        variant="danger"
        className="w-7 px-0!"
        title={t("local.deleteFromDisk")}
        onClick={() => void removeFromLibrary(t, piece)}
      >
        <Trash2 size={12} />
      </Button>
    </div>
  );
}

function OllamaModelRow({ model, now }: { model: OllamaModel; now: number }) {
  const { t } = useT();
  const deleteModel = useEngines((s) => s.deleteModel);
  const candidate: TrialCandidate = { kind: "served", model: { endpointId: "ollama", model: model.name } };
  const trial = useTrials((s) => s.trials.find((t) => t.model.endpointId === "ollama" && t.model.model === model.name));
  const underTest = !!useTrialTask(candidate);
  const [details, setDetails] = useShownAfterTest(underTest);

  async function remove() {
    const yes = await ask(t("local.confirmDeleteOllama", { name: model.name, size: bytes(model.size) }), {
      title: "Djinio",
      kind: "warning",
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
    });
    if (yes) await deleteModel("ollama", model.name);
  }

  return (
    <div className="px-3 py-2.5">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[12.5px] text-text" title={model.name}>
              {model.name}
            </span>
            {trial && !underTest && <VerdictButton trial={trial} open={details} onToggle={() => setDetails(!details)} />}
          </div>
          <div className="mt-0.5 truncate text-[11px] text-faint">
            {[
              bytes(model.size),
              model.parameterSize,
              model.quantization,
              model.modifiedAt ? t("local.modifiedAgo", { ago: since(model.modifiedAt, now) }) : null,
            ]
              .filter(Boolean)
              .join(" · ")}
          </div>
        </div>
        {!underTest && <TestButton candidate={() => candidate} name={model.name} again={!!trial} />}
        <Button
          variant="danger"
          className="w-7 px-0!"
          title={t("local.deleteFromOllama")}
          disabled={underTest}
          onClick={() => void remove()}
        >
          <Trash2 size={12} />
        </Button>
      </div>
      <TrialDetails candidate={candidate} trial={trial} open={details} />
    </div>
  );
}

function Group({ title, hint, children }: { title: string; hint?: string; children: ReactNode }) {
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-panel">
      <div className="flex items-center gap-2 border-b border-line px-3 py-1.5 text-[11px] text-faint">
        <span className="font-medium text-muted">{title}</span>
        {hint && <span>· {hint}</span>}
      </div>
      <div className="divide-y divide-line">{children}</div>
    </div>
  );
}

/** Whether the details of a test are shown: they open by themselves when it ends. */
function useShownAfterTest(underTest: boolean) {
  const [shown, setShown] = useState(false);
  const before = useRef(underTest);
  useEffect(() => {
    if (before.current && !underTest) setShown(true);
    before.current = underTest;
  }, [underTest]);
  return [shown, setShown] as const;
}

/** With the file it looks at pictures with. */
const sizeOnDisk = (model: LocalModel) => model.size + (model.projector?.size ?? 0);

/** "unsloth/Qwen3-8B-GGUF" → "Qwen3-8B-GGUF". */
const shortRepo = (repo: string) => repo.split("/").pop() ?? repo;
