import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, Download, ExternalLink, KeyRound, Lock, RefreshCw, TriangleAlert, WifiOff, X } from "lucide-react";
import { type ReactNode, useState } from "react";
import { modelSubject, ollamaName, runningFor, useEngines } from "../lib/engines";
import { activeParams, bytes, contextLabel, params, shortDate, since } from "../lib/format";
import { useHub } from "../lib/hub";
import { useSettings } from "../lib/settings";
import { useApp } from "../lib/store";
import type { Fit, GgufMeta, HubModel, LocalModels, RuntimeStatus, Target, Variant } from "../lib/types";
import { Button, EmptyState, FitBadge, Pill, Segmented, Spinner, fitExplanation } from "./controls";
import { TaskProgress } from "./Tasks";
import { IconButton, cx } from "./ui";

/** Detail of one repository: what it is, its variants and which ones run here. */
export function ModelDrawer() {
  const openId = useHub((s) => s.openId);
  const detail = useHub((s) => s.detail);
  const loading = useHub((s) => s.detailLoading);
  const error = useHub((s) => s.detailError);
  const context = useHub((s) => s.context);
  const open = useHub((s) => s.open);
  const loadDetail = useHub((s) => s.loadDetail);
  const setView = useApp((s) => s.setView);
  const hit = useHub((s) => s.hits.find((h) => h.model.id === s.openId));
  if (!openId) return null;

  const summary = detail?.detail.summary ?? hit?.model;
  const name = summary?.name ?? openId.split("/").pop();
  const author = summary?.author ?? openId.split("/")[0];

  return (
    <>
      <div className="absolute inset-0 z-10 bg-black/40" onClick={() => open(null)} />
      <aside className="absolute inset-y-0 right-0 z-20 flex w-[min(560px,100%)] flex-col border-l border-line bg-bg shadow-2xl shadow-black/60">
        <header className="flex h-12 shrink-0 items-center gap-2 border-b border-line px-4">
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13.5px] font-medium">{name}</div>
            <div className="truncate text-[11px] text-faint">{author}</div>
          </div>
          {loading && detail && <Spinner size={13} />}
          <IconButton title="Ouvrir sur Hugging Face" onClick={() => void openUrl(`https://huggingface.co/${openId}`)}>
            <ExternalLink size={14} />
          </IconButton>
          <IconButton title="Fermer (Échap)" onClick={() => open(null)}>
            <X size={15} />
          </IconButton>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto">
          {detail ? (
            <DetailBody model={detail} context={context} />
          ) : error ? (
            <EmptyState
              icon={<WifiOff size={24} />}
              title="Impossible de lire ce modèle"
              action={
                <div className="flex gap-2">
                  {/jeton hugging face|accès restreint/i.test(error) && (
                    <Button icon={<KeyRound size={13} />} onClick={() => setView("settings")}>
                      Paramètres
                    </Button>
                  )}
                  <Button icon={<RefreshCw size={13} />} onClick={() => void loadDetail()} busy={loading}>
                    Réessayer
                  </Button>
                </div>
              }
            >
              {error}
            </EmptyState>
          ) : (
            <div className="flex items-center justify-center gap-2 py-16 text-muted">
              <Spinner /> Lecture des fichiers du dépôt…
            </div>
          )}
        </div>
      </aside>
    </>
  );
}

function DetailBody({ model, context }: { model: HubModel; context: number }) {
  const { summary, variants, meta } = model.detail;
  const runtimes = useEngines((s) => s.runtimes);
  const local = useEngines((s) => s.local);
  const tasks = useEngines((s) => s.tasks);
  const installModel = useEngines((s) => s.installModel);
  const setView = useApp((s) => s.setView);
  const [target, setTarget] = useState<Target>("lampix");

  const ollamaReason = ollamaUnavailable(runtimes, local);
  const llama = runtimes.find((r) => r.id === "llama-cpp");
  const installed = {
    lampix: installedQuants(model, "lampix", local),
    ollama: installedQuants(model, "ollama", local),
  };
  const recommended = recommendedIndex(variants, model.fits);
  const effectiveTarget: Target = target === "ollama" && ollamaReason ? "lampix" : target;

  return (
    <div className="space-y-5 p-4">
      {summary.gated && <GatedNotice repoId={summary.id} target={effectiveTarget} />}

      <Facts
        items={[
          [
            "Paramètres",
            summary.params !== null
              ? `${params(summary.params)}${summary.activeParams !== null && summary.activeParams < summary.params ? ` · ${activeParams(summary.activeParams)} actifs (MoE)` : ""}`
              : null,
          ],
          ["Contexte max", summary.contextLength !== null ? `${contextLabel(summary.contextLength)} tokens` : null],
          ["Architecture", summary.architecture],
          ["Licence", summary.license],
          ["Téléchargements", summary.downloads.toLocaleString("fr-FR")],
          ["J'aime", summary.likes.toLocaleString("fr-FR")],
          ["Mis à jour", summary.lastModified ? `${shortDate(summary.lastModified)} (${since(summary.lastModified)})` : null],
          ["Publié", summary.createdAt ? shortDate(summary.createdAt) : null],
          ["Modèle de base", summary.baseModel],
          ["Tâche", summary.task],
        ]}
      />

      {meta && <MetaSection meta={meta} />}

      <section>
        <div className="flex flex-wrap items-center gap-2">
          <h3 className="text-[12px] font-medium text-text">Variantes</h3>
          <span className="text-[11px] text-faint">pour un contexte de {contextLabel(context)}</span>
          <div className="ml-auto">
            <Segmented
              label="Installer dans"
              value={effectiveTarget}
              onChange={setTarget}
              options={[
                { value: "lampix", label: "LampixIA intégré", title: "Bibliothèque de LampixIA, lancée par llama.cpp intégré" },
                {
                  value: "ollama",
                  label: "Ollama",
                  title: ollamaReason ?? "Téléchargé par Ollama (ollama pull)",
                  disabled: !!ollamaReason,
                },
              ]}
            />
          </div>
        </div>

        {effectiveTarget === "lampix" && llama && !llama.installed && (
          <Notice tone="info" className="mt-2">
            llama.cpp n'est pas encore installé : le modèle sera téléchargé, et tu pourras installer le moteur dans{" "}
            <button type="button" className="text-accent underline underline-offset-2" onClick={() => setView("runtimes")}>
              Moteurs
            </button>{" "}
            pour le lancer.
          </Notice>
        )}
        {ollamaReason && <p className="mt-2 text-[11px] text-faint">Ollama : {ollamaReason}</p>}

        {variants.length === 0 ? (
          <p className="mt-3 rounded-lg border border-line px-3 py-4 text-center text-[12px] text-faint">
            Aucun fichier GGUF utilisable dans ce dépôt.
          </p>
        ) : (
          <div className="mt-3 overflow-hidden rounded-xl border border-line">
            <div className="grid grid-cols-[minmax(0,1fr)_64px_84px_auto_88px] items-center gap-2 border-b border-line bg-panel px-3 py-1.5 text-[10.5px] text-faint">
              <span>Quantification</span>
              <span className="text-right">Taille</span>
              <span className="text-right" title="Poids + cache KV + marge">
                Mémoire
              </span>
              <span>Sur cette machine</span>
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
                installedLampix={installed.lampix.has(variant.quant.toLowerCase())}
                installedOllama={installed.ollama.has(variant.quant.toLowerCase())}
                gated={summary.gated}
                running={
                  runningFor(tasks, modelSubject(summary.id, variant.quant, "lampix")) ??
                  runningFor(tasks, modelSubject(summary.id, variant.quant, "ollama"))
                }
                onInstall={() => void installModel(summary.id, variant.quant, effectiveTarget)}
              />
            ))}
          </div>
        )}
        <p className="mt-2 text-[11px] leading-relaxed text-faint">
          Plus la quantification est basse (Q2, Q3), plus le modèle est léger mais moins précis. Q4_K_M est en
          général le bon compromis ; Q8 et F16 sont proches de l'original.
        </p>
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
  installedLampix,
  installedOllama,
  gated,
  running,
  onInstall,
}: {
  repoId: string;
  variant: Variant;
  fit: Fit | null;
  recommended: boolean;
  target: Target;
  installedLampix: boolean;
  installedOllama: boolean;
  gated: boolean;
  running: ReturnType<typeof runningFor>;
  onInstall: () => void;
}) {
  const installedHere = target === "lampix" ? installedLampix : installedOllama;
  const parts = variant.files.length;

  return (
    <div className={cx("border-b border-line px-3 py-2 last:border-b-0", recommended && "bg-accent/[0.04]")}>
      <div className="grid grid-cols-[minmax(0,1fr)_64px_84px_auto_88px] items-center gap-2">
        <div className="flex min-w-0 flex-wrap items-center gap-1.5">
          <span className="truncate font-mono text-[12px] text-text" title={variant.files.map((f) => f.path).join("\n")}>
            {variant.quant}
          </span>
          {recommended && <Pill className="border-accent/40 text-accent">Conseillé</Pill>}
          {parts > 1 && <span className="text-[10.5px] text-faint">{parts} parties</span>}
          {installedLampix && <InstalledMark label="LampixIA" />}
          {installedOllama && <InstalledMark label="Ollama" />}
        </div>
        <span className="text-right text-[12px] text-muted">{bytes(variant.size)}</span>
        <span className="text-right text-[12px] text-muted" title={fit ? fitExplanation(fit) : undefined}>
          {fit ? bytes(fit.needed) : "—"}
        </span>
        <FitBadge fit={fit} />
        <div className="flex justify-end">
          {running ? null : installedHere ? (
            <span className="flex items-center gap-1 text-[11.5px] text-emerald-300">
              <Check size={13} /> Installé
            </span>
          ) : (
            <Button
              variant={recommended ? "primary" : "secondary"}
              icon={<Download size={12} />}
              onClick={onInstall}
              title={
                gated
                  ? "Accès restreint : il faut un jeton Hugging Face et avoir accepté les conditions du modèle"
                  : fit?.verdict === "tooBig"
                    ? "Trop gros pour cette machine avec ces réglages : réduis le contexte ou choisis une variante plus légère"
                    : `Télécharger ${repoId} ${variant.quant}`
              }
            >
              Installer
            </Button>
          )}
        </div>
      </div>
      {running && <TaskProgress task={running} className="mt-2" />}
      {!running && fit?.verdict === "tooBig" && !installedHere && (
        <p className="mt-1 flex items-center gap-1 text-[10.5px] text-red-300/80">
          <TriangleAlert size={11} /> Ne tiendra pas en mémoire avec ce contexte.
        </p>
      )}
    </div>
  );
}

/** What a gated repository needs before its files can be downloaded. */
function GatedNotice({ repoId, target }: { repoId: string; target: Target }) {
  const hf = useSettings((s) => s.hf);
  const setView = useApp((s) => s.setView);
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
          Modèle à accès restreint. Ton jeton Hugging Face est enregistré
          {hf.user ? ` (${hf.user})` : ""} : accepte une fois les conditions sur {link("la page du modèle", modelPage)},
          puis installe.
        </p>
      ) : (
        <>
          <p>
            Modèle à accès restreint : son auteur demande d'accepter des conditions sur Hugging Face, et le
            téléchargement passe par ton compte. Ajoute un jeton Hugging Face, puis accepte les conditions sur{" "}
            {link("la page du modèle", modelPage)}.
          </p>
          <div className="mt-2">
            <Button icon={<KeyRound size={12} />} onClick={() => setView("settings")}>
              Ajouter un jeton
            </Button>
          </div>
        </>
      )}
      {target === "ollama" && (
        <p className="mt-2 text-amber-100/70">
          Ollama télécharge avec sa propre identité, pas avec ton jeton : ajoute sa clé publique
          (<code className="font-mono text-[11px]">~/.ollama/id_ed25519.pub</code>) à ton compte sur{" "}
          {link("huggingface.co/settings/keys", "https://huggingface.co/settings/keys")}, ou choisis « LampixIA
          intégré ».
        </p>
      )}
    </Notice>
  );
}

function InstalledMark({ label }: { label: string }) {
  return (
    <span className="inline-flex items-center gap-0.5 rounded bg-emerald-500/10 px-1.5 text-[10px] text-emerald-300" title={`Installé dans ${label}`}>
      <Check size={10} />
      {label}
    </span>
  );
}

function MetaSection({ meta }: { meta: GgufMeta }) {
  const layers =
    meta.blockCount !== null
      ? `${meta.blockCount}${meta.attentionLayers !== null && meta.attentionLayers < meta.blockCount ? ` · dont ${meta.attentionLayers} avec attention (hybride)` : ""}`
      : null;
  const heads =
    meta.headCount !== null
      ? `${meta.headCount}${meta.headCountKv !== null && meta.headCountKv !== meta.headCount ? ` · ${meta.headCountKv} KV` : ""}`
      : null;
  const experts =
    meta.expertCount !== null && meta.expertCount > 0
      ? `${meta.expertUsedCount ?? "?"} actifs sur ${meta.expertCount}`
      : null;

  return (
    <section>
      <h3 className="text-[12px] font-medium text-text">Fiche technique</h3>
      <p className="mt-0.5 text-[11px] text-faint">Lue dans l'en-tête d'un fichier GGUF du dépôt.</p>
      <Facts
        className="mt-2"
        items={[
          ["Architecture", meta.architecture],
          ["Couches", layers],
          ["Contexte entraîné", meta.contextLength !== null ? `${contextLabel(meta.contextLength)} tokens` : null],
          ["Têtes d'attention", heads],
          ["Experts", experts],
          ["Dimension", meta.embeddingLength !== null ? meta.embeddingLength.toLocaleString("fr-FR") : null],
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
function ollamaUnavailable(runtimes: RuntimeStatus[], local: LocalModels | null): string | null {
  const ollama = runtimes.find((r) => r.id === "ollama");
  if (ollama) {
    if (!ollama.supported) return ollama.unsupportedReason ?? "non pris en charge sur ce système.";
    if (!ollama.installed) return "pas installé (voir Moteurs).";
    if (!ollama.running) return "installé mais arrêté : démarre-le dans Moteurs.";
    return null;
  }
  if (local?.ollamaReachable) return null;
  return "statut inconnu (voir Moteurs).";
}

/** Installed quants of this repository for a target, lower-cased. The local list is fresher
 *  than the one sent with the detail (it follows deletions), so it wins once loaded. */
function installedQuants(model: HubModel, target: Target, local: LocalModels | null): Set<string> {
  const repo = model.detail.summary.id.toLowerCase();
  if (local && target === "lampix") {
    return new Set(local.lampix.filter((m) => m.repo.toLowerCase() === repo).map((m) => m.quant.toLowerCase()));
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
