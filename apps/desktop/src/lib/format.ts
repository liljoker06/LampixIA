import { type Lang, i18n, numberFormat } from "../i18n";

/** Words of the time helpers below, per language. */
const TIME: Record<Lang, { now: string; justNow: string; day: string; ago: (span: string) => string }> = {
  en: { now: "now", justNow: "just now", day: "d", ago: (span) => `${span} ago` },
  fr: { now: "à l'instant", justNow: "à l'instant", day: "j", ago: (span) => `il y a ${span}` },
  es: { now: "ahora", justNow: "ahora mismo", day: "d", ago: (span) => `hace ${span}` },
};

/** Long spans for `since`: month and year words, singular and plural. */
const LONG_SPANS: Record<Lang, { month: [string, string]; year: [string, string] }> = {
  en: { month: ["mo", "mo"], year: ["yr", "yr"] },
  fr: { month: ["mois", "mois"], year: ["an", "ans"] },
  es: { month: ["mes", "meses"], year: ["año", "años"] },
};

function num(n: number, digits = 1): string {
  return numberFormat(i18n().locale, digits).format(n);
}

/** Short relative time for lists: "3 min", "2 h", "4 d". */
export function ago(ms: number, now = Date.now()): string {
  const { lang, locale } = i18n();
  const words = TIME[lang];
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return words.now;
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} ${words.day}`;
  return new Date(ms).toLocaleDateString(locale, { day: "numeric", month: "short" });
}

export function duration(ms: number): string {
  const seconds = ms / 1000;
  if (seconds < 60) return `${num(seconds)} s`;
  return `${Math.floor(seconds / 60)} min ${Math.round(seconds % 60)} s`;
}

/** The date as the model receives it (see `djinio-core/src/context.rs`). */
export function longDate(ms: number): string {
  return new Date(ms).toLocaleString(i18n().locale, {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

const KIB = 1024;
const UNITS: Record<Lang, string[]> = {
  en: ["B", "KB", "MB", "GB", "TB"],
  fr: ["o", "Ko", "Mo", "Go", "To"],
  es: ["B", "KB", "MB", "GB", "TB"],
};

function units(): string[] {
  return UNITS[i18n().lang];
}

/** Unit index for a byte count (binary multiples). */
function unitOf(n: number): number {
  let unit = 0;
  while (n >= KIB * 0.95 && unit < UNITS.en.length - 1) {
    n /= KIB;
    unit += 1;
  }
  return unit;
}

function inUnit(n: number, unit: number): string {
  const value = n / KIB ** unit;
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return num(value, digits);
}

/** "4.2 GB", "512 MB" (in French: "4,2 Go"). */
export function bytes(n: number): string {
  const unit = unitOf(n);
  return `${inUnit(n, unit)} ${units()[unit]}`;
}

/** Progress of a transfer in the total's unit: "1.2 / 4.5 GB". */
export function bytesPair(done: number, total: number): string {
  const unit = unitOf(total);
  return `${inUnit(done, unit)} / ${inUnit(total, unit)} ${units()[unit]}`;
}

/** Billions and millions as in model names, whatever the language: "35 B", "360 M". */
function scaled(n: number): string {
  if (n >= 1e9) return `${num(n / 1e9)} B`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} M`;
  return num(n);
}

/** Parameter count: "35 B", "1.5 B", "360 M". */
export function params(n: number): string {
  return scaled(n);
}

/** Active parameters of a mixture-of-experts model, as in model names: "A3B". */
export function activeParams(n: number): string {
  return `A${scaled(n).replace(" ", "")}`;
}

/** Compact counter: "950", "12.3 k", "1.2 M". */
export function count(n: number): string {
  if (n >= 1e6) return `${num(n / 1e6)} M`;
  if (n >= 1e3) return `${num(n / 1e3)} k`;
  return String(n);
}

/** A whole number with the language's separators: "15,900,000" ("15 900 000" in French). */
export function integer(n: number): string {
  return num(n, 0);
}

/** Context window in tokens: "4k", "128k", "1M". */
export function contextLabel(tokens: number): string {
  if (tokens >= 1024 * 1024) return `${num(tokens / (1024 * 1024))}M`;
  if (tokens >= 1024) return `${Math.round(tokens / 1024)}k`;
  return String(tokens);
}

/** "54%" ("54 %" in French and Spanish). */
export function percent(share: number): string {
  return new Intl.NumberFormat(i18n().locale, { style: "percent", maximumFractionDigits: 0 }).format(share);
}

/** "3 d ago" from an ISO date or a timestamp in ms; "—" when unknown. */
export function since(date: string | number | null | undefined, now = Date.now()): string {
  if (date === null || date === undefined) return "—";
  const ms = typeof date === "number" ? date : Date.parse(date);
  if (Number.isNaN(ms)) return "—";
  const { lang } = i18n();
  const words = TIME[lang];
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return words.justNow;
  if (minutes < 60) return words.ago(`${minutes} min`);
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return words.ago(`${hours} h`);
  const days = Math.floor(hours / 24);
  if (days < 31) return words.ago(`${days} ${words.day}`);
  const spans = LONG_SPANS[lang];
  const months = Math.floor(days / 30.44);
  if (months < 12) return words.ago(`${months} ${spans.month[months > 1 ? 1 : 0]}`);
  const years = Math.floor(days / 365.25);
  return words.ago(`${years} ${spans.year[years > 1 ? 1 : 0]}`);
}

/** "Dec 12, 2026" ("12 déc. 2026") from an ISO date or a timestamp in ms. */
export function shortDate(date: string | number | null | undefined): string {
  if (date === null || date === undefined) return "—";
  const ms = typeof date === "number" ? date : Date.parse(date);
  if (Number.isNaN(ms)) return "—";
  return new Date(ms).toLocaleDateString(i18n().locale, { day: "numeric", month: "short", year: "numeric" });
}

/** "example.org" from a page address; the text itself when it isn't an address. */
export function siteOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./i, "") || url;
  } catch {
    return url;
  }
}

/** CPU name without the marketing noise: "Ryzen 7 9700X". */
export function shortCpu(name: string): string {
  return name
    .replace(/\((R|TM)\)/gi, "")
    .replace(/\b\d+-Core\b/gi, "")
    .replace(/\b(AMD|Intel|Core|CPU|Processor)\b/gi, "")
    .replace(/\bwith .*$/i, "")
    .replace(/@.*$/, "")
    .replace(/\s+/g, " ")
    .trim() || name;
}

/** GPU name without the vendor prefix: "GeForce RTX 5070 Ti". */
export function shortGpu(name: string): string {
  return name.replace(/^(NVIDIA|AMD|Intel\(R\)|Intel)\s+/i, "").trim() || name;
}
