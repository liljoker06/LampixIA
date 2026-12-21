import {
  Boxes,
  FolderGit2,
  Globe,
  Info,
  type LucideIcon,
  MessagesSquare,
  Search,
  SearchX,
  SlidersHorizontal,
  X,
} from "lucide-react";
import { type ComponentType, useEffect, useMemo, useRef, useState } from "react";
import { useT } from "../i18n";
import {
  CATEGORIES,
  CATEGORY_NAMES,
  type Category,
  SECTIONS,
  type SectionId,
  searchSettings,
  useSettingsNav,
} from "../lib/settingsNav";
import {
  AboutSection,
  AnswersSection,
  HuggingFaceSection,
  LanguageSection,
  UpdatesSection,
  WebSection,
} from "./SettingsSections";
import { CommandsSection } from "./CommandsSettings";
import { StorageSection } from "./StorageSettings";
import { ThemeSettings } from "./ThemeSettings";
import { IconButton, cx } from "./ui";
import { VersionsSection } from "./VersionsSettings";
import { VoiceSection } from "./VoiceSettings";
import { WorktreeSettingsSection } from "./Worktree";

const ICONS: Record<Category, LucideIcon> = {
  general: SlidersHorizontal,
  conversations: MessagesSquare,
  models: Boxes,
  web: Globe,
  projects: FolderGit2,
  about: Info,
};

const COMPONENTS: Record<SectionId, ComponentType> = {
  language: LanguageSection,
  theme: ThemeSettings,
  updates: UpdatesSection,
  answers: AnswersSection,
  commands: CommandsSection,
  voice: VoiceSection,
  storage: StorageSection,
  huggingFace: HuggingFaceSection,
  webSearch: WebSection,
  versions: VersionsSection,
  worktrees: WorktreeSettingsSection,
  about: AboutSection,
};

/** How long typing rests before the results change: each section shown reads its settings. */
const PAUSE = 150;
const SHORTCUT = /mac/i.test(navigator.userAgent) ? "⌘F" : "Ctrl+F";

/**
 * Settings, by category, with one search over all of them. Only the sections on screen are
 * mounted: each one reads what it shows, from the disk or the network.
 */
export function SettingsView() {
  const { t } = useT();
  const category = useSettingsNav((s) => s.category);
  const first = useSettingsNav((s) => s.first);
  const openCategory = useSettingsNav((s) => s.open);
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const matches = useMemo(() => searchSettings(query, t), [query, t]);

  const clear = () => {
    setText("");
    setQuery("");
  };

  useEffect(() => {
    const timer = setTimeout(() => setQuery(text), PAUSE);
    return () => clearTimeout(timer);
  }, [text]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "f") return;
      e.preventDefault(); // Not the search of the web view.
      input.current?.select();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    content.current?.scrollTo(0, 0);
  }, [category, query]);

  const shown = SECTIONS.filter((s) => s.category === category).map((s) => s.id);
  // Another screen sent the user to this one: at the top, so that they see it.
  if (first && shown.includes(first)) shown.sort((a, b) => Number(b === first) - Number(a === first));

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center justify-between gap-4 px-5">
        <span className="font-medium">{t("settings.title")}</span>
        <div
          role="search"
          className="flex h-8 w-72 min-w-0 items-center gap-2 rounded-md border border-line bg-panel pr-1.5 pl-2.5 text-[12.5px] text-muted focus-within:border-line-strong"
        >
          <Search size={13} className="shrink-0" />
          <input
            ref={input}
            type="text"
            value={text}
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => e.key === "Escape" && clear()}
            placeholder={t("settings.search")}
            aria-label={t("settings.search")}
            spellCheck={false}
            className="min-w-0 flex-1 bg-transparent text-text outline-none placeholder:text-faint"
          />
          {text ? (
            <IconButton
              title={t("settings.clearSearch")}
              className="size-5"
              onClick={() => {
                clear();
                input.current?.focus();
              }}
            >
              <X size={12} />
            </IconButton>
          ) : (
            <kbd className="font-sans text-[11px] text-faint">{SHORTCUT}</kbd>
          )}
        </div>
      </header>

      <div className="flex min-h-0 flex-1">
        <nav aria-label={t("settings.title")} className="w-48 shrink-0 space-y-0.5 overflow-y-auto pb-6 pl-3">
          {CATEGORIES.map((id) => {
            const Icon = ICONS[id];
            const active = !matches && id === category;
            const empty = matches && !matches.some((m) => m.category === id);
            return (
              <button
                key={id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => {
                  clear();
                  openCategory(id);
                }}
                className={cx(
                  "flex min-h-8 w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-left text-[13px] leading-tight transition-colors",
                  active ? "bg-elev text-text" : "text-muted hover:bg-hover/70 hover:text-text",
                  empty && "opacity-50",
                )}
              >
                <Icon size={15} className={cx("shrink-0", active && "text-accent")} />
                {t(CATEGORY_NAMES[id])}
              </button>
            );
          })}
        </nav>

        <div ref={content} className="min-w-0 flex-1 overflow-y-auto px-5 pb-6">
          <div className="mx-auto max-w-2xl">
            {!matches && <Sections ids={shown} />}
            {matches && matches.length > 0 && (
              <div className="space-y-7">
                {matches.map((match) => (
                  <div key={match.category}>
                    <p className="mb-2 text-[12px] text-muted">{t(CATEGORY_NAMES[match.category])}</p>
                    <Sections ids={match.sections} />
                  </div>
                ))}
              </div>
            )}
            {matches?.length === 0 && (
              <div role="status" className="flex flex-col items-center gap-1.5 pt-20 text-center">
                <SearchX size={22} className="mb-1 text-faint" />
                <p className="max-w-full break-words text-text">{t("settings.nothingFound", { query: query.trim() })}</p>
                <p className="text-[12px] text-muted">{t("settings.nothingFoundHint")}</p>
              </div>
            )}
          </div>
        </div>
      </div>
    </main>
  );
}

function Sections({ ids }: { ids: SectionId[] }) {
  return (
    <div className="space-y-6">
      {ids.map((id) => {
        const Section = COMPONENTS[id];
        return <Section key={id} />;
      })}
    </div>
  );
}
