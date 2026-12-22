import { Download, Heart, Lock, RefreshCw, Search, SearchX, Sparkles, ThumbsUp, WifiOff } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef } from "react";
import { type Key, useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { useFavorites } from "../lib/favorites";
import { activeParams, bytes, contextLabel, count, params, since } from "../lib/format";
import { CONTEXTS, type HubMode, showsRecommended, useHub } from "../lib/hub";
import type { CatalogHit, HubHit, HubKind, ModelSummary, SortBy } from "../lib/types";
import {
  Button,
  EmptyState,
  FitBadge,
  Pill,
  Segmented,
  Select,
  Spinner,
  contextOptions,
  deviceHelp,
  deviceOptions,
} from "./controls";
import { CatalogBadges, UseTags, labelOfUse, sortUses } from "./CatalogBadges";
import { FavoriteButton } from "./Favorites";
import { HardwareChip } from "./Hardware";
import { ModelDrawer } from "./ModelDrawer";
import { MakerLogo } from "./panel";
import { cx, useNow } from "./ui";

const SORTS: { value: SortBy; label: Key }[] = [
  { value: "trending", label: "hub.sortTrending" },
  { value: "downloads", label: "hub.sortDownloads" },
  { value: "recent", label: "hub.sortRecent" },
  { value: "likes", label: "hub.sortLikes" },
];

/**
 * Whether a search error is an answer from Hugging Face ("Hugging Face returned 503: …")
 * rather than no answer at all, which means the network works. The backend writes the
 * status right after a short verb in every language ("a répondu", "respondió").
 */
const answered = (error: string) => /Hugging Face(?:\s+[^\s\d:]+){1,3}\s+\d{3}\b/.test(error);

/**
 * The model hub: the project's recommendations first (from its daily catalog), or live search
 * on Hugging Face, with what runs on this machine. Image models are always searched live.
 */
export function HubView() {
  const { t } = useT();
  const favorites = useHub((s) => s.favorites);
  const showFavorites = useHub((s) => s.showFavorites);
  const liked = useFavorites((s) => s.models.length);
  const pictures = useHub((s) => s.kind === "image" && !s.favorites);
  const setKind = useHub((s) => s.setKind);
  const text = useHub((s) => s.text);
  const sort = useHub((s) => s.sort);
  const context = useHub((s) => s.context);
  const device = useHub((s) => s.device);
  const setText = useHub((s) => s.setText);
  const setSort = useHub((s) => s.setSort);
  const setContext = useHub((s) => s.setContext);
  const setDevice = useHub((s) => s.setDevice);
  const search = useHub((s) => s.search);
  const openId = useHub((s) => s.openId);
  const open = useHub((s) => s.open);
  const mode = useHub((s) => s.mode);
  const setMode = useHub((s) => s.setMode);
  const recommended = useHub((s) => !s.favorites && showsRecommended(s));
  const catalogKnown = useHub((s) => s.catalogState !== "unavailable");

  useEffect(() => {
    // Every time the hub opens: a newer catalog may have been published since.
    void useHub.getState().loadCatalog();
    const hub = useHub.getState();
    if (hub.favorites) hub.showFavorites();
    else if (!showsRecommended(hub) && !hub.searched) void search();
    // Installed marks and the Ollama target depend on these.
    void useEngines.getState().refreshLocal();
    void useEngines.getState().refreshRuntimes();
  }, [search]);

  useEffect(() => {
    if (!openId) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && open(null);
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [openId, open]);

  return (
    <main className="relative flex min-w-0 flex-1 flex-col">
      <header className="view-header flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">{t("hub.title")}</span>
        <span className="truncate text-[12px] text-faint">{t("hub.subtitle")}</span>
        <div className="ml-auto">
          <HardwareChip />
        </div>
      </header>

      <div className="shrink-0 space-y-2 px-5 pb-3">
        <div className="flex flex-wrap items-center gap-2">
          <Segmented<HubKind | "favorites">
            label={t("hub.kind")}
            value={favorites ? "favorites" : pictures ? "image" : "text"}
            options={[
              { value: "text", label: t("hub.kindText"), title: t("hub.kindTextHint") },
              { value: "image", label: t("hub.kindImage"), title: t("hub.kindImageHint") },
              {
                value: "favorites",
                label: liked > 0 ? `${t("hub.favorites")} · ${liked}` : t("hub.favorites"),
                title: t("hub.favoritesHint"),
              },
            ]}
            onChange={(kind) => (kind === "favorites" ? showFavorites() : setKind(kind))}
          />
          <label className="flex h-8 min-w-60 flex-1 items-center gap-2 rounded-lg border border-line bg-panel px-2.5 text-muted focus-within:border-faint">
            <Search size={14} className="shrink-0" />
            <input
              value={text}
              onChange={(e) => setText(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && !recommended && !favorites && void search()}
              placeholder={t(
                pictures
                  ? "hub.searchPicturesPlaceholder"
                  : recommended || favorites
                    ? "hub.filterPlaceholder"
                    : "hub.searchPlaceholder",
              )}
              className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-faint"
            />
          </label>
          {catalogKnown && !pictures && !favorites && (
            <Segmented<HubMode>
              label={t("hub.show")}
              value={mode}
              options={[
                { value: "recommended", label: t("hub.recommended") },
                { value: "live", label: t("hub.allOfHf") },
              ]}
              onChange={setMode}
            />
          )}
          {!recommended && !favorites && (
            <Segmented
              label={t("hub.sortBy")}
              value={sort}
              options={SORTS.map((o) => ({ value: o.value, label: t(o.label) }))}
              onChange={setSort}
            />
          )}
          {!pictures && (
            <Select label={t("controls.contextSize")} value={context} options={contextOptions(t, CONTEXTS)} onChange={setContext} />
          )}
          <Segmented label={t("controls.hardware")} value={device} options={deviceOptions(t)} onChange={setDevice} />
        </div>
        <p className="text-[11.5px] text-faint">
          {deviceHelp(t, device)} {t(pictures ? "hub.picturesNote" : "hub.deviceNote")}
        </p>
      </div>

      {favorites ? <Favorites /> : recommended ? <Recommended /> : <Results />}

      {openId && <ModelDrawer />}
    </main>
  );
}

/** The models the user liked: a list to come back to, with nothing downloaded. */
function Favorites() {
  const { t } = useT();
  const models = useFavorites((s) => s.models);
  const hits = useFavorites((s) => s.hits);
  const text = useHub((s) => s.text);
  const now = useNow(60_000);
  const words = text.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const shown = models
    .filter((model) => words.every((word) => model.id.toLowerCase().includes(word)))
    .map((model) => hits.find((hit) => hit.model.id === model.id) ?? { model, estimatedSize: null, fit: null });

  if (models.length === 0) {
    return (
      <EmptyState icon={<Heart size={26} />} title={t("hub.noFavorites")}>
        {t("hub.noFavoritesHint")}
      </EmptyState>
    );
  }
  if (shown.length === 0) {
    return (
      <EmptyState icon={<SearchX size={26} />} title={t("hub.noResults")}>
        {t("hub.noFavoriteMatch", { text: text.trim() })}
      </EmptyState>
    );
  }
  return (
    <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-5">
      <div className="grid grid-cols-[repeat(auto-fill,minmax(270px,1fr))] gap-3">
        {shown.map((hit) => (
          <ModelCard key={hit.model.id} hit={hit} now={now} />
        ))}
      </div>
    </div>
  );
}

function Results() {
  const { t } = useT();
  const pictures = useHub((s) => s.kind === "image");
  const hits = useHub((s) => s.hits);
  const searching = useHub((s) => s.searching);
  const searched = useHub((s) => s.searched);
  const error = useHub((s) => s.searchError);
  const text = useHub((s) => s.text);
  const search = useHub((s) => s.search);
  const more = useHub((s) => s.next !== null);
  const now = useNow(60_000);

  if (error) {
    const refused = answered(error);
    return (
      <EmptyState
        icon={<WifiOff size={26} />}
        title={t(refused ? "hub.refusedTitle" : "hub.unreachableTitle")}
        action={
          <Button icon={<RefreshCw size={13} />} onClick={() => void search()} busy={searching}>
            {t("common.retry")}
          </Button>
        }
      >
        {t(refused ? "hub.refusedHint" : "hub.unreachableHint")} {t("hub.offlineOk")}
        <span className="mt-2 block text-[11.5px] text-faint">{error}</span>
      </EmptyState>
    );
  }

  if (!searched) {
    return (
      <div className="flex flex-1 items-center justify-center gap-2 text-muted">
        <Spinner /> {t("hub.searching")}
      </div>
    );
  }

  // Nothing yet, but there is more to look through: the end of the list says so.
  if (hits.length === 0 && !more) {
    return (
      <EmptyState icon={<SearchX size={26} />} title={t("hub.noResults")}>
        {text.trim() ? t(pictures ? "hub.noPictureMatch" : "hub.noMatch", { text: text.trim() }) : t("hub.noModels")}
        <LeftOut className="mt-2" />
      </EmptyState>
    );
  }

  return (
    <div className={cx("min-h-0 flex-1 overflow-y-auto px-5 pb-5 transition-opacity", searching && "opacity-60")}>
      <div className="grid grid-cols-[repeat(auto-fill,minmax(270px,1fr))] gap-3">
        {hits.map((hit) => (
          <ModelCard key={hit.model.id} hit={hit} now={now} />
        ))}
      </div>
      <More />
      <LeftOut className="mt-3 text-center" />
    </div>
  );
}

/** Pages with nothing Djinio can run, one after the other, before the user is asked. */
const MAX_BARREN = 3;

/** The end of the results: the next page comes when it gets near, or with the button. */
function More() {
  const { t, tn } = useT();
  const next = useHub((s) => s.next);
  const loading = useHub((s) => s.loadingMore);
  const error = useHub((s) => s.moreError);
  const searching = useHub((s) => s.searching);
  // Pages with nothing to show could follow one another without end.
  const auto = useHub((s) => s.barren < MAX_BARREN && s.moreError === null);
  const shown = useHub((s) => s.hits.length);
  const loadMore = useHub((s) => s.loadMore);
  const end = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!next || !auto || searching || !end.current) return;
    // Watched anew after each page: on a tall window, one may not be enough to fill it.
    const watch = new IntersectionObserver(([entry]) => entry?.isIntersecting && void loadMore(), {
      root: end.current.parentElement,
      rootMargin: "600px",
    });
    watch.observe(end.current);
    return () => watch.disconnect();
  }, [next, auto, searching, loadMore]);

  return (
    <div ref={end} className="mt-5 flex flex-col items-center gap-2 text-[11.5px] text-muted">
      {error && <p className="max-w-lg text-center text-red-300">{error}</p>}
      {next && (
        <Button busy={loading} disabled={loading || searching} onClick={() => void loadMore()}>
          {t(loading ? "hub.loadingMore" : error ? "common.retry" : "hub.loadMore")}
        </Button>
      )}
      <p>{tn(next ? "hub.shownSoFar" : "hub.shownAll", shown)}</p>
    </div>
  );
}

/** What the search found and doesn't show, and why. */
function LeftOut({ className }: { className?: string }) {
  const { tn } = useT();
  const pictures = useHub((s) => s.kind === "image");
  const hidden = useHub((s) => s.hidden);
  const adult = useHub((s) => s.adult);
  if (hidden === 0 && adult === 0) return null;
  return (
    <div className={cx("text-[11.5px] text-faint", className)}>
      {hidden > 0 && <p>{tn(pictures ? "hub.hiddenPictures" : "hub.hidden", hidden)}</p>}
      {adult > 0 && <p>{tn("hub.adult", adult)}</p>}
    </div>
  );
}

/** A model's card: it opens its page, and the heart over it keeps it among the favorites. */
function Card({ model, children }: { model: ModelSummary; children: ReactNode }) {
  const open = useHub((s) => s.open);
  const selected = useHub((s) => s.openId === model.id);
  return (
    <div className="relative flex min-w-0">
      <button
        type="button"
        onClick={() => open(model.id)}
        className={cx(
          "flex min-w-0 flex-1 flex-col rounded-xl border bg-panel p-3.5 text-left transition-colors",
          selected ? "border-accent/50" : "border-line hover:border-faint/60 hover:bg-elev/50",
        )}
      >
        {children}
      </button>
      {/* A button can't hold another one. */}
      <FavoriteButton model={model} className="absolute top-2 right-2" />
    </div>
  );
}

function ModelCard({ hit, now }: { hit: HubHit; now: number }) {
  const { t, tn } = useT();
  const here = useEngines((s) => s.local?.djinio.some((m) => m.repo === hit.model.id) ?? false);
  const { model } = hit;

  return (
    <Card model={model}>
      <div className="flex w-full items-start gap-2.5 pr-6">
        <MakerLogo model={model} />
        <div className="min-w-0 flex-1">
          <div className="truncate text-[11px] text-faint">{model.author}</div>
          <div className="mt-0.5 truncate text-[13.5px] font-medium text-text" title={model.id}>
            {model.name}
          </div>
        </div>
        {model.gated && (
          <span title={t("hub.gated")} className="mt-0.5 text-amber-300">
            <Lock size={13} />
          </span>
        )}
      </div>

      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {model.params !== null && (
          <Pill title={t("hub.params")}>
            {params(model.params)}
            {model.activeParams !== null && model.activeParams < model.params && (
              <span className="text-faint">· {activeParams(model.activeParams)}</span>
            )}
          </Pill>
        )}
        {model.contextLength !== null && <Pill title={t("hub.maxContext")}>ctx {contextLabel(model.contextLength)}</Pill>}
        {model.architecture && <Pill title={t("hub.architecture")}>{model.architecture}</Pill>}
        {model.license && (
          <Pill title={t("hub.license")} className="max-w-36">
            <span className="truncate">{model.license}</span>
          </Pill>
        )}
      </div>

      <div className="mt-2.5 flex items-center gap-3 text-[11.5px] text-muted">
        <span className="flex items-center gap-1" title={tn("hub.downloads", model.downloads)}>
          <Download size={12} />
          {count(model.downloads)}
        </span>
        <span className="flex items-center gap-1" title={t("hub.likes")}>
          <ThumbsUp size={12} />
          {count(model.likes)}
        </span>
        {here && <span className="truncate text-emerald-300">{t("hub.here")}</span>}
        <span className="ml-auto shrink-0 text-faint" title={t("hub.lastUpdated")}>
          {since(model.lastModified, now)}
        </span>
      </div>

      <div className="mt-3 flex w-full flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-3">
        <FitBadge fit={hit.fit} />
        {hit.estimatedSize !== null && (
          <span className="ml-auto shrink-0 text-[11px] text-faint" title={t("hub.estimateHint")}>
            ≈ {bytes(hit.estimatedSize)} ({t("common.estimate")})
          </span>
        )}
      </div>
    </Card>
  );
}

/** Whether a recommended model matches what the user typed: its name, family, note or uses. */
function matches(hit: CatalogHit, words: string[]): boolean {
  const text = [hit.model.id, hit.family ?? "", hit.note ?? "", ...hit.uses].join(" ").toLowerCase();
  return words.every((word) => text.includes(word));
}

/** The project's recommendations, filtered by use and by the search field, without the network. */
function Recommended() {
  const { t } = useT();
  const catalog = useHub((s) => s.catalog);
  const state = useHub((s) => s.catalogState);
  const text = useHub((s) => s.text);
  const use = useHub((s) => s.use);
  const setUse = useHub((s) => s.setUse);
  const setMode = useHub((s) => s.setMode);

  const uses = useMemo(() => sortUses(catalog?.models.flatMap((m) => m.uses) ?? []), [catalog]);
  const shown = useMemo(() => {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    return (catalog?.models ?? []).filter((hit) => (!use || hit.uses.includes(use)) && matches(hit, words));
  }, [catalog, text, use]);

  if (!catalog) {
    return (
      <div className="flex flex-1 items-center justify-center gap-2 text-muted">
        <Spinner /> {t("hub.catalogLoading")}
      </div>
    );
  }

  return (
    <div className={cx("min-h-0 flex-1 overflow-y-auto px-5 pb-5", state === "loading" && "opacity-60")}>
      <div className="mb-3 flex flex-wrap items-center gap-1.5">
        <Sparkles size={13} className="mr-0.5 text-accent" />
        {[null, ...uses].map((u) => (
          <button
            key={u ?? ""}
            type="button"
            aria-pressed={use === u}
            onClick={() => setUse(u)}
            className={cx(
              "inline-flex h-6 items-center rounded-full border px-2.5 text-[11.5px] transition-colors",
              use === u ? "border-accent/50 bg-accent/10 text-text" : "border-line text-muted hover:text-text",
            )}
          >
            {u === null ? t("hub.allUses") : labelOfUse(t, u)}
          </button>
        ))}
        <span className="ml-auto text-[11.5px] text-faint">{t("hub.recommendedHint")}</span>
      </div>

      {shown.length === 0 ? (
        <EmptyState
          icon={<SearchX size={26} />}
          title={t("hub.noResults")}
          action={
            <Button icon={<Search size={13} />} onClick={() => setMode("live")}>
              {t("hub.searchEverywhere")}
            </Button>
          }
        >
          {text.trim() ? t("hub.noRecommended", { text: text.trim() }) : t("hub.noRecommendedForUse")}
        </EmptyState>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(270px,1fr))] gap-3">
          {shown.map((hit) => (
            <RecommendedCard key={hit.model.id} hit={hit} />
          ))}
        </div>
      )}
    </div>
  );
}

function RecommendedCard({ hit }: { hit: CatalogHit }) {
  const { t } = useT();
  const { model } = hit;

  return (
    <Card model={model}>
      <div className="flex w-full items-start gap-2.5 pr-6">
        <MakerLogo model={model} />
        <div className="min-w-0 flex-1">
          <div className="truncate text-[11px] text-faint">
            {hit.family ? `${hit.family} · ${model.author}` : model.author}
          </div>
          <div className="mt-0.5 truncate text-[13.5px] font-medium text-text" title={model.id}>
            {model.name}
          </div>
        </div>
        {model.gated && (
          <span title={t("hub.gated")} className="mt-0.5 text-amber-300">
            <Lock size={13} />
          </span>
        )}
      </div>

      {hit.note && <p className="mt-1.5 line-clamp-2 text-[12px] leading-relaxed text-muted">{hit.note}</p>}

      <div className="mt-2.5 flex flex-wrap gap-1.5">
        {model.params !== null && (
          <Pill title={t("hub.params")}>
            {params(model.params)}
            {model.activeParams !== null && model.activeParams < model.params && (
              <span className="text-faint">· {activeParams(model.activeParams)}</span>
            )}
          </Pill>
        )}
        {model.contextLength !== null && <Pill title={t("hub.maxContext")}>ctx {contextLabel(model.contextLength)}</Pill>}
      </div>
      <CatalogBadges info={hit} className="mt-1.5" />
      <UseTags uses={hit.uses} className="mt-2" />

      {/* Cards of a row are as tall as the tallest: the verdicts line up at the bottom. */}
      <div className="flex-1" />
      <div className="mt-3 flex w-full flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-3">
        <FitBadge fit={hit.fit} />
        {hit.size !== null && (
          <span
            className="ml-auto shrink-0 text-[11px] text-faint"
            title={t(hit.estimated ? "hub.estimateHint" : "hub.variantHint")}
          >
            {hit.estimated
              ? `≈ ${bytes(hit.size)} (${t("common.estimate")})`
              : [hit.quant, bytes(hit.size)].filter(Boolean).join(" · ")}
          </span>
        )}
      </div>
    </Card>
  );
}
