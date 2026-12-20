import { useMemo } from "react";
import { create } from "zustand";
import { api } from "../lib/api";
import { catalog } from "./catalog";

/**
 * UI language. English by default; French and Spanish too. The choice lives in
 * Settings and only changes what LampixIA writes: the model answers in the
 * language the user writes in, whatever the UI language.
 */
export type Lang = "en" | "fr" | "es";

export const LANGS: readonly { code: Lang; name: string }[] = [
  { code: "en", name: "English" },
  { code: "fr", name: "Français" },
  { code: "es", name: "Español" },
];

const LOCALES: Record<Lang, string> = { en: "en-US", fr: "fr-FR", es: "es-ES" };
const STORAGE_KEY = "lampix.lang";

type Catalog = typeof catalog;
type Namespace = keyof Catalog & string;
type NamesOf<N extends Namespace> = keyof Catalog[N]["en"] & string;

/** A message key: "namespace.name". */
export type Key = { [N in Namespace]: `${N}.${NamesOf<N>}` }[Namespace];
/** A key with `_one` and `_other` forms, for `tn`. */
export type PluralKey = Key extends infer K ? (K extends `${infer Base}_other` ? Base : never) : never;
export type Params = Record<string, string | number>;

export interface Translator {
  lang: Lang;
  /** BCP 47 locale for `Intl` and `toLocale…String`: "en-US", "fr-FR", "es-ES". */
  locale: string;
  t(key: Key, params?: Params): string;
  /** Plural form of `key` for `count` ("1 model", "2 models"); fills `{count}`. */
  tn(key: PluralKey, count: number, params?: Params): string;
}

function isLang(value: unknown): value is Lang {
  return value === "en" || value === "fr" || value === "es";
}

function savedLang(): Lang {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (isLang(saved)) return saved;
  } catch {
    // Storage unavailable: keep the default.
  }
  return "en";
}

interface I18nState {
  lang: Lang;
  setLang(lang: Lang): void;
}

export const useI18n = create<I18nState>()((set) => ({
  lang: savedLang(),
  setLang(lang) {
    // The backend first, so listeners that refetch its texts get them in the new language.
    applyLang(lang);
    try {
      localStorage.setItem(STORAGE_KEY, lang);
    } catch {
      // Not saved: the choice still holds until the app closes.
    }
    set({ lang });
  },
}));

let synced: Promise<void> = Promise.resolve();

/**
 * Resolves once the backend uses the current language. Await it before fetching
 * texts the backend writes (errors, statuses) after a language change.
 */
export function backendLanguage(): Promise<void> {
  return synced;
}

/** Tells the page and the backend which language is in use. */
function applyLang(lang: Lang) {
  document.documentElement.lang = lang;
  synced = api.setLanguage(lang).catch(() => {
    // An older backend without the command: its messages stay in English.
  });
}

/** Called once at startup, before the first render. */
export function initI18n() {
  applyLang(useI18n.getState().lang);
}

type Table = Record<string, string>;
const tables = catalog as unknown as Record<string, Record<Lang, Table>>;

function lookup(lang: Lang, key: string): string {
  const dot = key.indexOf(".");
  const namespace = tables[key.slice(0, dot)];
  const name = key.slice(dot + 1);
  return namespace?.[lang]?.[name] ?? namespace?.en?.[name] ?? key;
}

const numberFormats = new Map<string, Intl.NumberFormat>();

/** Cached number format for a locale. */
export function numberFormat(locale: string, maximumFractionDigits = 1): Intl.NumberFormat {
  const id = `${locale}/${maximumFractionDigits}`;
  let format = numberFormats.get(id);
  if (!format) {
    format = new Intl.NumberFormat(locale, { maximumFractionDigits });
    numberFormats.set(id, format);
  }
  return format;
}

function fill(text: string, params: Params | undefined, locale: string): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    if (value === undefined) return match;
    return typeof value === "number" ? numberFormat(locale).format(value) : value;
  });
}

const translators = new Map<Lang, Translator>();

function translator(lang: Lang): Translator {
  let found = translators.get(lang);
  if (found) return found;
  const locale = LOCALES[lang];
  const plurals = new Intl.PluralRules(locale);
  const t = (key: Key, params?: Params) => fill(lookup(lang, key), params, locale);
  const tn = (key: PluralKey, count: number, params?: Params) => {
    const form = plurals.select(count) === "one" ? "one" : "other";
    return fill(lookup(lang, `${key}_${form}`), { count, ...params }, locale);
  };
  found = { lang, locale, t, tn };
  translators.set(lang, found);
  return found;
}

/** Translator for the current language, outside React (stores, toasts). */
export function i18n(): Translator {
  return translator(useI18n.getState().lang);
}

/** Translator for components: re-renders them when the language changes. */
export function useT(): Translator {
  const lang = useI18n((s) => s.lang);
  return useMemo(() => translator(lang), [lang]);
}
