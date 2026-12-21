import { create } from "zustand";
import type { Key, Lang, Translator } from "../i18n";
import { catalog } from "../i18n/catalog";
import { useApp } from "./store";

/** The categories of the Settings page, in the order of its menu. */
export const CATEGORIES = ["general", "conversations", "models", "web", "projects", "about"] as const;
export type Category = (typeof CATEGORIES)[number];

export type SectionId =
  | "language"
  | "theme"
  | "updates"
  | "answers"
  | "commands"
  | "voice"
  | "storage"
  | "huggingFace"
  | "webSearch"
  | "versions"
  | "worktrees"
  | "about";

interface Section {
  id: SectionId;
  category: Category;
  title: Key;
  /** What the section says: searched in the language of the interface. */
  texts: Key[];
  /** Other words people look for, in the three languages at once. */
  words: string;
}

/** Every section, in the order of its category. */
export const SECTIONS: readonly Section[] = [
  {
    id: "language",
    category: "general",
    title: "settings.languageTitle",
    texts: ["settings.languageHint"],
    words: "english french spanish anglais français espagnol inglés francés español translation traduction traducción",
  },
  {
    id: "theme",
    category: "general",
    title: "theme.title",
    texts: ["theme.intro", "theme.night", "theme.nightHint", "theme.day", "theme.dayHint", "theme.genie", "theme.genieHint", "theme.desert", "theme.desertHint"],
    words:
      "dark light night day color colour appearance look mode sombre clair nuit jour couleur apparence oscuro claro noche día apariencia modo",
  },
  {
    id: "updates",
    category: "general",
    title: "updates.title",
    texts: ["updates.intro", "updates.checkNow", "updates.autoCheck", "updates.autoCheckHint", "updates.privacy"],
    words: "version release upgrade update mettre à jour mise à niveau nouvelle actualizar nueva versión",
  },
  {
    id: "answers",
    category: "conversations",
    title: "settings.answersTitle",
    texts: [
      "settings.answersIntro",
      "settings.useWeb",
      "settings.useWebHint",
      "settings.useFiles",
      "settings.useFilesHint",
      "mode.title",
      "mode.manual",
      "mode.manualHint",
      "mode.acceptEdits",
      "mode.acceptEditsHint",
      "mode.plan",
      "mode.planHint",
      "mode.auto",
      "mode.autoHint",
      "mode.effort",
      "mode.effortHint",
      "mode.agents",
      "mode.agentsHint",
      "settings.compactHint",
    ],
    words:
      "compact compaction compacter compactar context contexte contexto summary résumé resumen memory mémoire memoria think thinking reasoning réfléchir raisonnement pensar razonamiento permission approve autorisation approuver permiso aprobar conversation conversación chat message mensaje default défaut defecto web files fichiers archivos agents sub-agent sous-agent subagente parallel parallèle paralelo",
  },
  {
    id: "commands",
    category: "conversations",
    title: "commands.title",
    texts: ["commands.intro", "commands.always", "commands.none"],
    words:
      "command run terminal shell console script permission allow always approve commande lancer exécuter autorisation autoriser toujours approuver comando ejecutar permiso permitir siempre aprobar",
  },
  {
    id: "voice",
    category: "conversations",
    title: "voice.title",
    texts: ["voice.intro", "voice.quality", "voice.language", "voice.languageHint", "voice.microphone", "voice.words", "voice.wordsHint", "voice.privacy"],
    words:
      "voice dictation microphone mic whisper speech speak talk transcribe audio sound vocabulary voix dictée dicter micro parole parler transcription son vocabulaire voz dictado dictar micrófono hablar habla transcribir sonido vocabulario",
  },
  {
    id: "storage",
    category: "models",
    title: "storage.title",
    texts: ["storage.intro", "storage.folder", "storage.drives", "storage.otherFolder", "storage.unfinishedTitle", "storage.unfinishedHint"],
    words:
      "model modèle modelo disk drive space folder move location disque espace place dossier déplacer emplacement disco unidad espacio carpeta mover ubicación download téléchargement descarga",
  },
  {
    id: "huggingFace",
    category: "models",
    title: "settings.hfTitle",
    texts: ["settings.hfIntro", "settings.accessToken", "settings.readOnly", "settings.acceptTerms"],
    words:
      "hf huggingface account login sign in key password gated model compte connexion clé mot de passe trousseau modèle cuenta iniciar sesión clave contraseña llavero modelo",
  },
  {
    id: "webSearch",
    category: "web",
    title: "web.title",
    texts: ["web.intro", "web.sourceLabel", "web.builtInHint", "web.searxngHint", "web.addressLabel", "web.privacySearch", "web.privacyPages"],
    words: "internet online engine metasearch searxng duckduckgo google moteur métamoteur en ligne buscador motor metabuscador en línea",
  },
  {
    id: "versions",
    category: "web",
    title: "versions.title",
    texts: ["versions.intro", "versions.autoUpdate", "versions.autoUpdateHint", "versions.enabled", "versions.enabledHint"],
    words: "endoflife eol lts release date support framework library language langage bibliothèque lenguaje biblioteca fecha table tableau tabla",
  },
  {
    id: "worktrees",
    category: "projects",
    title: "worktree.settingsTitle",
    texts: ["worktree.settingsIntro", "worktree.autoLabel", "worktree.autoHint", "worktree.where", "worktree.mergeSafe"],
    words: "git branch merge project repository branche fusionner projet dépôt rama fusionar proyecto repositorio",
  },
  {
    id: "about",
    category: "about",
    title: "settings.aboutTitle",
    texts: ["settings.aboutIntro", "settings.createdBy", "settings.privacyPolicy", "settings.sourceCode", "settings.reportProblem", "settings.license"],
    words:
      "liljoker06 author creator auteur créateur autor creador version license gpl github source bug issue help privacy data licence aide confidentialité vie privée données licencia ayuda privacidad datos",
  },
];

/** The categories' names. */
export const CATEGORY_NAMES: Record<Category, Key> = {
  general: "settings.general",
  conversations: "settings.conversations",
  models: "settings.models",
  web: "settings.web",
  projects: "settings.projects",
  about: "settings.about",
};

interface SettingsNavState {
  /** The category shown, kept until the app closes. */
  category: Category;
  /** Shown first in its category: the section another screen sent the user to. */
  first: SectionId | null;
  open(category: Category, first?: SectionId): void;
}

export const useSettingsNav = create<SettingsNavState>()((set) => ({
  category: "general",
  first: null,
  open(category, first) {
    set({ category, first: first ?? null });
  },
}));

/** Opens Settings on one section, from anywhere in the app. */
export function openSettings(id: SectionId) {
  const section = SECTIONS.find((s) => s.id === id);
  if (section) useSettingsNav.getState().open(section.category, id);
  useApp.getState().setView("settings");
}

/** Lower case, without accents or punctuation, with a space before each word. */
function plain(text: string): string {
  const words = text
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}+/gu, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
  return words && ` ${words}`;
}

/** A message in the three languages: people search with the word they know. */
function everyLanguage(key: Key): string {
  const [namespace, name] = key.split(".");
  const table = (catalog as unknown as Record<string, Record<Lang, Record<string, string>>>)[namespace];
  return `${table.en[name]} ${table.fr[name]} ${table.es[name]}`;
}

export interface Match {
  category: Category;
  sections: SectionId[];
}

/**
 * The sections that have every word of `query`, or a word that starts with it, by category.
 * Those with it in their name come first, then in their usual words, then in what they say.
 * `null` when there is nothing to search for.
 */
export function searchSettings(query: string, t: Translator["t"]): Match[] | null {
  const wanted = plain(query).split(" ").filter(Boolean);
  if (wanted.length === 0) return null;
  const has = (text: string) => wanted.every((word) => text.includes(` ${word}`));

  const [named, related, mentioned]: Section[][] = [[], [], []];
  for (const section of SECTIONS) {
    const name = plain(everyLanguage(section.title));
    const words = name + plain(section.words);
    if (has(name)) named.push(section);
    else if (has(words)) related.push(section);
    else if (has(words + plain(section.texts.map((key) => t(key)).join(" ")))) mentioned.push(section);
  }

  const matches: Match[] = [];
  for (const { id, category } of [...named, ...related, ...mentioned]) {
    const group = matches.find((m) => m.category === category);
    if (group) group.sections.push(id);
    else matches.push({ category, sections: [id] });
  }
  return matches;
}
