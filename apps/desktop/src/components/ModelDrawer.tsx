import { openUrl } from "@tauri-apps/plugin-opener";
import {
  BookOpenText,
  Check,
  Download,
  ExternalLink,
  Eye,
  Image,
  KeyRound,
  Lock,
  RefreshCw,
  Server,
  Sparkles,
  TriangleAlert,
  WifiOff,
  X,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import { type Key, type Translator, useT } from "../i18n";
import { modelSubject, ollamaName, runningFor, useEngines } from "../lib/engines";
import { activeParams, bytes, contextLabel, integer, params, shortDate, since } from "../lib/format";
import { useHub } from "../lib/hub";
import { useSettings } from "../lib/settings";
import { openSettings } from "../lib/settingsNav";
import { useApp } from "../lib/store";
import type { Fit, GgufMeta, HubModel, ImageNeeds, ImagePart, LocalModels, RuntimeStatus, Target, Variant } from "../lib/types";
import { CatalogBadges, UseTags } from "./CatalogBadges";
import { Button, EmptyState, FitBadge, Pill, Segmented, Slotted, Spinner, fitExplanation } from "./controls";
import { FavoriteButton } from "./Favorites";
import { MakerLogo } from "./panel";
import { TaskProgress } from "./Tasks";
import { IconButton, cx } from "./ui";

/**
 * Whether a detail error is about access (a gated repository or a refused token),
 * so a way to Settings helps. Matches the backend's wording in every language.
 */
const ACCESS_ERROR =
  /hugging face token|token de hugging face|jeton hugging face|gated|accès restreint|acceso restringido/i;

/** Detail of one repository: what it is, its variants and which ones run here. */
export function ModelDrawer() {
  const { t } = useT();
  const openId = useHub((s) => s.openId);
  const detail = useHub((s) => s.detail);
  const loading = useHub((s) => s.detailLoading);
  const error = useHub((s) => s.detailError);
  const context = useHub((s) => s.context);
  const open = useHub((s) => s.open);
  const loadDetail = useHub((s) => s.loadDetail);
  const hit = useHub((s) => s.hits.find((h) => h.model.id === s.openId));
  const pick = useHub((s) => s.catalog?.models.find((m) => m.model.id === s.openId));
  if (!openId) return null;

  const summary = detail?.detail.summary ?? hit?.model ?? pick?.model;
  const name = summary?.name ?? openId.split("/").pop();
  const author = summary?.author ?? openId.split("/")[0];

  return (
    <>
      <div className="absolute inset-0 z-10 bg-black/40" onClick={() => open(null)} />
      <aside className="absolute inset-y-0 right-0 z-20 flex w-[min(560px,100%)] flex-col border-l border-line bg-bg shadow-2xl shadow-shade">
        <header className="flex h-14 shrink-0 items-center gap-2.5 border-b border-line px-4">
          {summary && <MakerLogo model={summary} />}
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13.5px] font-medium">{name}</div>
            <div className="truncate text-[11px] text-faint">{author}</div>
          </div>
          {loading && detail && <Spinner size={13} />}
          {summary && <FavoriteButton model={summary} />}
          <IconButton title={t("model.openOnHf")} onClick={() => void openUrl(`https://huggingface.co/${openId}`)}>
            <ExternalLink size={14} />
          </IconButton>
          <IconButton title={t("model.closeEsc")} onClick={() => open(null)}>
            <X size={15} />
          </IconButton>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto">
          {detail ? (
            <DetailBody model={detail} context={context} />
          ) : error ? (
            <EmptyState
              icon={<WifiOff size={24} />}
              title={t("model.loadError")}
              action={
                <div className="flex gap-2">
                  {ACCESS_ERROR.test(error) && (
                    <Button icon={<KeyRound size={13} />} onClick={() => openSettings("huggingFace")}>
                      {t("model.settings")}
                    </Button>
                  )}
                  <Button icon={<RefreshCw size={13} />} onClick={() => void loadDetail()} busy={loading}>
                    {t("common.retry")}
                  </Button>
                </div>
              }
            >
              {error}
            </EmptyState>
          ) : (
            <div className="flex items-center justify-center gap-2 py-16 text-muted">
              <Spinner /> {t("model.readingFiles")}
            </div>
          )}
        </div>
      </aside>
    </>
  );
}

function DetailBody({ model, context }: { model: HubModel; context: number }) {
  const { t } = useT();
  const { summary, variants, meta, projector } = model.detail;
  const runtimes = useEngines((s) => s.runtimes);
  const local = useEngines((s) => s.local);
  const tasks = useEngines((s) => s.tasks);
  const installModel = useEngines((s) => s.installModel);
  const setView = useApp((s) => s.setView);
  const [target, setTarget] = useState<Target>("djinio");

  const ollamaReason = ollamaUnavailable(t, runtimes, local);
  const llama = runtimes.find((r) => r.id === "llama-cpp");
  const installed = {
    djinio: installedQuants(model, "djinio", local),
    ollama: installedQuants(model, "ollama", local),
  };
  // The search leaves out what can't run, but one may still be opened from a link or an older list.
  const pictures = summary.kind === "image";
  const needs = pictures ? model.image : null;
  const runnable = summary.kind === "text" || !!needs;
  const recommended = runnable ? recommendedIndex(variants, model.fits) : -1;
  // Ollama doesn't run image models.
  const effectiveTarget: Target = pictures || (target === "ollama" && ollamaReason) ? "djinio" : target;

  return (
    <div className="space-y-5 p-4">
      {!runnable && (
        <Notice icon={<TriangleAlert size={14} />} tone="warn">
          {t(pictures ? "model.unknownFamily" : summary.kind === "part" ? "model.isPart" : "model.notForChat")}
        </Notice>
      )}
      {runnable && summary.gated && <GatedNotice repoId={summary.id} target={effectiveTarget} />}
      {model.catalog && <CatalogNote info={model.catalog} />}

      <Facts
        items={[
          [
            t("model.params"),
            summary.params !== null
              ? `${params(summary.params)}${summary.activeParams !== null && summary.activeParams < summary.params ? ` · ${t("model.activeMoe", { active: activeParams(summary.activeParams) })}` : ""}`
              : null,
          ],
          [
            t("model.maxContext"),
            summary.contextLength !== null ? t("model.tokens", { size: contextLabel(summary.contextLength) }) : null,
          ],
          [
            t("model.pictures"),
            projector
              ? t("model.readsPictures", { size: bytes(projector.size) })
              : needs
                ? t(needs.edits ? "model.changesPictures" : "model.makesPictures")
                : model.catalog?.capabilities.vision
                  ? t("model.readsPicturesPlain")
                  : null,
          ],
          [t("model.architecture"), summary.architecture],
          [t("model.license"), summary.license],
          [t("model.downloads"), integer(summary.downloads)],
          [t("model.likes"), integer(summary.likes)],
          [
            t("model.updated"),
            summary.lastModified ? `${shortDate(summary.lastModified)} (${since(summary.lastModified)})` : null,
          ],
          [t("model.published"), summary.createdAt ? shortDate(summary.createdAt) : null],
          [t("model.baseModel"), summary.baseModel],
          [t("model.task"), summary.task],
        ]}
      />

      {meta && !pictures && <MetaSection meta={meta} />}
      {needs && <NeedsSection needs={needs} />}

      <section>
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-[12px] font-medium text-text">{t("model.variants")}</h3>
          {!pictures && (
            <>
              <span className="text-[11px] text-faint">{t("model.forContext", { size: contextLabel(context) })}</span>
              <div className="ml-auto">
                <Segmented
                  label={t("model.installIn")}
                  value={effectiveTarget}
                  onChange={setTarget}
                  options={[
                    { value: "djinio", label: t("model.targetDjinio"), title: t("model.targetDjinioHint") },
                    {
                      value: "ollama",
                      label: "Ollama",
                      title: ollamaReason ?? t("model.targetOllamaHint"),
                      disabled: !!ollamaReason,
                    },
                  ]}
                />
              </div>
            </>
          )}
        </div>

        {!pictures && effectiveTarget === "djinio" && llama && !llama.installed && (
          <Notice tone="info" className="mt-2">
            <Slotted
              text={t("model.llamaMissing")}
              slots={{
                link: (
                  <button type="button" className="text-accent underline underline-offset-2" onClick={() => setView("runtimes")}>
                    {t("model.runtimesLink")}
                  </button>
                ),
              }}
            />
          </Notice>
        )}
        {!pictures && ollamaReason && <p className="mt-2 text-[11px] text-faint">{t("model.ollamaReason", { reason: ollamaReason })}</p>}

        {variants.length === 0 ? (
          <p className="mt-3 rounded-lg border border-line px-3 py-4 text-center text-[12px] text-faint">
            {t("model.noGguf")}
          </p>
        ) : (
          <div className="mt-3 overflow-hidden rounded-xl border border-line">
            <div className="grid grid-cols-[minmax(0,1fr)_64px_84px_auto_88px] items-center gap-2 border-b border-line bg-panel px-3 py-1.5 text-[10.5px] text-faint">
              <span>{t("model.quantization")}</span>
              <span className="text-right">{t("model.size")}</span>
              <span className="text-right" title={t(pictures ? "model.memoryPicturesHint" : "model.memoryHint")}>
                {t("model.memory")}
              </span>
              <span>{t("model.onThisMachine")}</span>
              <span />
            </div>
            {variants.map((variant, i) => (
              <VariantRow
                key={variant.quant}
                repoId={summary.id}
                variant={variant}
                fit={model.fits[i] ?? null}
                recommended={i === recommended}
                target={effectiveTarget}
                installedDjinio={installed.djinio.has(variant.quant.toLowerCase())}
                installedOllama={installed.ollama.has(variant.quant.toLowerCase())}
                gated={summary.gated}
                runnable={runnable}
                pictures={pictures}
                extra={needs ? lacking(needs) : effectiveTarget === "djinio" && projector ? projector.size : 0}
                running={
                  runningFor(tasks, modelSubject(summary.id, variant.quant, "djinio")) ??
                  runningFor(tasks, modelSubject(summary.id, variant.quant, "ollama"))
                }
                onInstall={() => void installModel(summary.id, variant.quant, effectiveTarget)}
              />
            ))}
          </div>
        )}
        <p className="mt-2 text-[11px] leading-relaxed text-faint">{t("model.quantHelp")}</p>
      </section>
    </div>
  );
}

function VariantRow({
  repoId,
  variant,
  fit,
  recommended,
  target,
  installedDjinio,
  installedOllama,
  gated,
  runnable,
  pictures,
  extra,
  running,
  onInstall,
}: {
  repoId: string;
  variant: Variant;
  fit: Fit | null;
  recommended: boolean;
  target: Target;
  installedDjinio: boolean;
  installedOllama: boolean;
  gated: boolean;
  runnable: boolean;
  pictures: boolean;
  /** What the model still has to bring along, in bytes. */
  extra: number;
  running: ReturnType<typeof runningFor>;
  onInstall: () => void;
}) {
  const tr = useT();
  const { t, tn } = tr;
  const installedHere = target === "djinio" ? installedDjinio : installedOllama;
  const parts = variant.files.length;

  return (
    <div className={cx("border-b border-line px-3 py-2 last:border-b-0", recommended && "bg-accent/[0.04]")}>
      <div className="grid grid-cols-[minmax(0,1fr)_64px_84px_auto_88px] items-center gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <span className="truncate font-mono text-[12px] text-text" title={variant.files.map((f) => f.path).join("\n")}>
            {variant.quant}
          </span>
          {recommended && <Pill className="border-accent/40 text-accent">{t("model.recommended")}</Pill>}
          {parts > 1 && <span className="text-[10.5px] text-faint">{tn("model.parts", parts)}</span>}
          {installedDjinio && <InstalledMark label="Djinio" />}
          {installedOllama && <InstalledMark label="Ollama" />}
        </div>
        <span className="text-right text-[12px] text-muted">{bytes(variant.size)}</span>
        <span className="text-right text-[12px] text-muted" title={fit ? fitExplanation(tr, fit) : undefined}>
          {fit ? bytes(fit.needed) : "—"}
        </span>
        <FitBadge fit={fit} />
        <div className="flex justify-end">
          {running ? null : installedHere ? (
            <span className="flex items-center gap-1 text-[11.5px] text-emerald-300">
              <Check size={13} /> {t("model.installed")}
            </span>
          ) : !runnable ? null : (
            <Button
              variant={recommended ? "primary" : "secondary"}
              icon={<Download size={12} />}
              onClick={onInstall}
              title={
                gated
                  ? t("model.installGated")
                  : fit?.verdict === "tooBig"
                    ? t(pictures ? "model.installPicturesTooBig" : "model.installTooBig")
                    : t("model.installTitle", { repo: repoId, quant: variant.quant })
              }
            >
              {t("common.install")}
            </Button>
          )}
        </div>
      </div>
      {running && <TaskProgress task={running} className="mt-2" />}
      {!running && runnable && extra > 0 && !installedHere && (
        <p className="mt-1 text-[10.5px] text-faint">{t("model.totalDownload", { size: bytes(variant.size + extra) })}</p>
      )}
      {!running && runnable && fit?.verdict === "tooBig" && !installedHere && (
        <p className="mt-1 flex items-center gap-1 text-[10.5px] text-red-300/80">
          <TriangleAlert size={11} /> {t(pictures ? "model.wontFitAtAll" : "model.wontFit")}
        </p>
      )}
    </div>
  );
}

/** Everything it works with, what it changes pictures with included. */
const piecesOf = (needs: ImageNeeds) => (needs.eyes ? [...needs.parts, needs.eyes] : needs.parts);

const PIECES: Record<ImagePart["role"], { icon: ReactNode; title: Key; hint: Key }> = {
  encoder: { icon: <BookOpenText size={14} />, title: "model.encoder", hint: "model.encoderHint" },
  decoder: { icon: <Image size={14} />, title: "model.decoder", hint: "model.decoderHint" },
  eyes: { icon: <Eye size={14} />, title: "model.eyes", hint: "model.eyesHint" },
};

/** What an image model would download besides its own file, in bytes. */
function lacking(needs: ImageNeeds): number {
  const parts = piecesOf(needs).reduce((sum, part) => sum + (part.installed ? 0 : part.size), 0);
  return parts + (needs.engine.installed ? 0 : (needs.engine.size ?? 0));
}

/** The pieces an image model works with, what each one is for, and whether it is already here. */
function NeedsSection({ needs }: { needs: ImageNeeds }) {
  const { t } = useT();
  return (
    <section>
      <h3 className="text-[12px] font-medium text-text">{t("model.needs")}</h3>
      <p className="mt-0.5 text-[11px] leading-relaxed text-faint">{t("model.needsHint")}</p>
      <ul className="mt-2 divide-y divide-line rounded-xl border border-line bg-panel">
        {piecesOf(needs).map((part) => (
          <Need
            key={part.role}
            icon={PIECES[part.role].icon}
            title={t(PIECES[part.role].title)}
            hint={t(PIECES[part.role].hint)}
            name={part.name}
            size={part.size}
            installed={part.installed}
          />
        ))}
        {!needs.engine.installed && (
          <Need
            icon={<Server size={14} />}
            title={t("model.engine")}
            hint={t("model.engineHint")}
            name={needs.engine.name}
            size={needs.engine.size}
            installed={false}
          />
        )}
      </ul>
    </section>
  );
}

function Need({
  icon,
  title,
  hint,
  name,
  size,
  installed,
}: {
  icon: ReactNode;
  title: string;
  hint: string;
  name: string;
  size: number | null;
  installed: boolean;
}) {
  const { t } = useT();
  return (
    <li className="flex items-start gap-2.5 px-3 py-2">
      <span className="mt-0.5 shrink-0 text-muted">{icon}</span>
      <div className="min-w-0 flex-1">
        <p className="text-[12.5px] text-text">{title}</p>
        <p className="text-[11px] leading-relaxed text-faint">{hint}</p>
        <p className="selectable truncate text-[11px] text-muted">{name}</p>
      </div>
      {installed ? (
        <span className="flex shrink-0 items-center gap-1 text-[11.5px] text-emerald-300">
          <Check size={13} /> {t("model.alreadyHere")}
        </span>
      ) : (
        <span className="shrink-0 text-right text-[11.5px] text-muted">
          {size !== null && bytes(size)}
          <span className="block text-[10.5px] text-faint">{t("model.toDownload")}</span>
        </span>
      )}
    </li>
  );
}

/** What the project's catalog says about the model: why it is recommended and what it can do. */
function CatalogNote({ info }: { info: NonNullable<HubModel["catalog"]> }) {
  const { t } = useT();
  return (
    <div className="rounded-lg border border-line bg-panel px-3 py-2.5">
      <p className="flex items-center gap-1.5 text-[11.5px] text-faint">
        <Sparkles size={12} className="shrink-0 text-accent" />
        {t("hub.fromCatalog")}
        {info.family && <span>· {info.family}</span>}
      </p>
      {info.note && <p className="mt-1 text-[12.5px] leading-relaxed text-text">{info.note}</p>}
      <CatalogBadges info={info} className="mt-2" />
      <UseTags uses={info.uses} className="mt-1.5" />
    </div>
  );
}

/** What a gated repository needs before its files can be downloaded. */
function GatedNotice({ repoId, target }: { repoId: string; target: Target }) {
  const { t } = useT();
  const hf = useSettings((s) => s.hf);
  const modelPage = `https://huggingface.co/${repoId}`;
  const link = (label: string, url: string) => (
    <button
      type="button"
      onClick={() => void openUrl(url)}
      className="inline-flex items-center gap-0.5 text-accent underline underline-offset-2"
    >
      {label} <ExternalLink size={10} />
    </button>
  );

  return (
    <Notice icon={<Lock size={14} />} tone="warn">
      {hf?.set ? (
        <p>
          <Slotted
            text={t("model.gatedWithToken", { account: hf.user ? ` (${hf.user})` : "" })}
            slots={{ link: link(t("model.modelPage"), modelPage) }}
          />
        </p>
      ) : (
        <>
          <p>
            <Slotted text={t("model.gatedNoToken")} slots={{ link: link(t("model.modelPage"), modelPage) }} />
          </p>
          <div className="mt-2">
            <Button icon={<KeyRound size={12} />} onClick={() => openSettings("huggingFace")}>
              {t("model.addToken")}
            </Button>
          </div>
        </>
      )}
      {target === "ollama" && (
        <p className="mt-2 text-amber-100/70">
          <Slotted
            text={t("model.gatedOllama", { target: t("model.targetDjinio") })}
            slots={{
              key: <code className="font-mono text-[11px]">~/.ollama/id_ed25519.pub</code>,
              link: link("huggingface.co/settings/keys", "https://huggingface.co/settings/keys"),
            }}
          />
        </p>
      )}
    </Notice>
  );
}

function InstalledMark({ label }: { label: string }) {
  const { t } = useT();
  return (
    <span
      className="inline-flex items-center gap-0.5 rounded bg-emerald-500/10 px-1.5 text-[10px] text-emerald-300"
      title={t("model.installedIn", { target: label })}
    >
      <Check size={10} />
      {label}
    </span>
  );
}

function MetaSection({ meta }: { meta: GgufMeta }) {
  const { t } = useT();
  const layers =
    meta.blockCount !== null
      ? `${meta.blockCount}${meta.attentionLayers !== null && meta.attentionLayers < meta.blockCount ? ` · ${t("model.attentionLayers", { layers: meta.attentionLayers })}` : ""}`
      : null;
  const heads =
    meta.headCount !== null
      ? `${meta.headCount}${meta.headCountKv !== null && meta.headCountKv !== meta.headCount ? ` · ${meta.headCountKv} KV` : ""}`
      : null;
  const experts =
    meta.expertCount !== null && meta.expertCount > 0
      ? t("model.expertsActive", { used: meta.expertUsedCount ?? "?", total: meta.expertCount })
      : null;

  return (
    <section>
      <h3 className="text-[12px] font-medium text-text">{t("model.specs")}</h3>
      <p className="mt-0.5 text-[11px] text-faint">{t("model.specsHint")}</p>
      <Facts
        className="mt-2"
        items={[
          [t("model.architecture"), meta.architecture],
          [t("model.layers"), layers],
          [
            t("model.trainedContext"),
            meta.contextLength !== null ? t("model.tokens", { size: contextLabel(meta.contextLength) }) : null,
          ],
          [t("model.heads"), heads],
          [t("model.experts"), experts],
          [t("model.dimension"), meta.embeddingLength !== null ? integer(meta.embeddingLength) : null],
        ]}
      />
    </section>
  );
}

function Facts({ items, className }: { items: [string, string | null][]; className?: string }) {
  const shown = items.filter(([, value]) => value);
  if (shown.length === 0) return null;
  return (
    <dl className={cx("grid grid-cols-2 gap-x-4 gap-y-2 rounded-xl border border-line bg-panel p-3", className)}>
      {shown.map(([label, value]) => (
        <div key={label} className="min-w-0">
          <dt className="text-[10.5px] text-faint">{label}</dt>
          <dd className="selectable truncate text-[12.5px] text-text" title={value ?? undefined}>
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function Notice({
  icon,
  tone,
  className,
  children,
}: {
  icon?: ReactNode;
  tone: "warn" | "info";
  className?: string;
  children: ReactNode;
}) {
  return (
    <div
      className={cx(
        "flex gap-2 rounded-lg border px-3 py-2 text-[12px] leading-relaxed",
        tone === "warn" ? "border-amber-500/30 bg-amber-500/[0.06] text-amber-100/90" : "border-line bg-panel text-muted",
        className,
      )}
    >
      {icon && <span className="mt-0.5 shrink-0 text-amber-300">{icon}</span>}
      <div>{children}</div>
    </div>
  );
}

/** Why Ollama cannot receive a model right now, or `null` when it can. */
function ollamaUnavailable(t: Translator["t"], runtimes: RuntimeStatus[], local: LocalModels | null): string | null {
  const ollama = runtimes.find((r) => r.id === "ollama");
  if (ollama) {
    if (!ollama.supported) return ollama.unsupportedReason ?? t("model.ollamaUnsupported");
    if (!ollama.installed) return t("model.ollamaNotInstalled");
    if (!ollama.running) return t("model.ollamaStopped");
    return null;
  }
  if (local?.ollamaReachable) return null;
  return t("model.ollamaUnknown");
}

/** Installed quants of this repository for a target, lower-cased. The local list is fresher
 *  than the one sent with the detail (it follows deletions), so it wins once loaded. */
function installedQuants(model: HubModel, target: Target, local: LocalModels | null): Set<string> {
  const repo = model.detail.summary.id.toLowerCase();
  if (local && target === "djinio") {
    return new Set(local.djinio.filter((m) => m.repo.toLowerCase() === repo).map((m) => m.quant.toLowerCase()));
  }
  if (local && target === "ollama" && local.ollamaReachable) {
    const prefix = ollamaName(model.detail.summary.id, "").toLowerCase();
    return new Set(
      local.ollama
        .map((m) => m.name.toLowerCase())
        .filter((name) => name.startsWith(prefix))
        .map((name) => name.slice(prefix.length)),
    );
  }
  return new Set(model.installed[target].map((q) => q.toLowerCase()));
}

const PREFERRED = ["q4_k_m", "q4_k_s", "iq4_xs", "q4_0"];

/** The variant to suggest: the largest that fits on the GPU, else a Q4 that runs at all. */
function recommendedIndex(variants: Variant[], fits: Fit[]): number {
  const indexed = variants.map((variant, i) => ({ variant, fit: fits[i], i }));
  const onGpu = indexed.filter((x) => x.fit?.verdict === "gpu");
  if (onGpu.length > 0) {
    // Above Q8 the gain is invisible and the cost doubles: prefer Q8 or below.
    const sensible = onGpu.filter((x) => !/^(f16|bf16|f32)$/i.test(x.variant.quant));
    const pool = sensible.length > 0 ? sensible : onGpu;
    return pool.reduce((best, x) => (x.variant.size > best.variant.size ? x : best)).i;
  }
  const runs = indexed.filter((x) => x.fit?.verdict === "hybrid" || x.fit?.verdict === "cpu");
  if (runs.length === 0) return -1;
  for (const quant of PREFERRED) {
    const match = runs.find((x) => x.variant.quant.toLowerCase().replace(/^ud-/, "") === quant);
    if (match) return match.i;
  }
  return runs.reduce((best, x) => (x.variant.size < best.variant.size ? x : best)).i;
}
