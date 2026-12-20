const number = new Intl.NumberFormat("fr-FR", { maximumFractionDigits: 1 });

/** Short relative time for lists: "3 min", "2 h", "4 j". */
export function ago(ms: number, now = Date.now()): string {
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return "à l'instant";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} j`;
  return new Date(ms).toLocaleDateString("fr-FR", { day: "numeric", month: "short" });
}

export function duration(ms: number): string {
  const seconds = ms / 1000;
  if (seconds < 60) return `${number.format(seconds)} s`;
  return `${Math.floor(seconds / 60)} min ${Math.round(seconds % 60)} s`;
}

/** The date as the model receives it (see `lampix-core/src/context.rs`). */
export function longDate(ms: number): string {
  return new Date(ms).toLocaleString("fr-FR", {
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
const UNITS = ["o", "Ko", "Mo", "Go", "To"];

/** Unit index for a byte count (binary multiples, French units). */
function unitOf(n: number): number {
  let unit = 0;
  while (n >= KIB * 0.95 && unit < UNITS.length - 1) {
    n /= KIB;
    unit += 1;
  }
  return unit;
}

function inUnit(n: number, unit: number): string {
  const value = n / KIB ** unit;
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return value.toLocaleString("fr-FR", { maximumFractionDigits: digits });
}

/** "4,2 Go", "512 Mo". */
export function bytes(n: number): string {
  const unit = unitOf(n);
  return `${inUnit(n, unit)} ${UNITS[unit]}`;
}

/** Progress of a transfer in the total's unit: "1,2 / 4,5 Go". */
export function bytesPair(done: number, total: number): string {
  const unit = unitOf(total);
  return `${inUnit(done, unit)} / ${inUnit(total, unit)} ${UNITS[unit]}`;
}

function scaled(n: number): string {
  if (n >= 1e9) return `${number.format(n / 1e9)} B`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} M`;
  return number.format(n);
}

/** Parameter count: "35 B", "1,5 B", "360 M". */
export function params(n: number): string {
  return scaled(n);
}

/** Active parameters of a mixture-of-experts model, as in model names: "A3B". */
export function activeParams(n: number): string {
  return `A${scaled(n).replace(" ", "")}`;
}

/** Compact counter: "950", "12,3 k", "1,2 M". */
export function count(n: number): string {
  if (n >= 1e6) return `${number.format(n / 1e6)} M`;
  if (n >= 1e3) return `${number.format(n / 1e3)} k`;
  return String(n);
}

/** Context window in tokens: "4k", "128k", "1M". */
export function contextLabel(tokens: number): string {
  if (tokens >= 1024 * 1024) return `${number.format(tokens / (1024 * 1024))}M`;
  if (tokens >= 1024) return `${Math.round(tokens / 1024)}k`;
  return String(tokens);
}

export function percent(share: number): string {
  return `${Math.round(share * 100)} %`;
}

/** "il y a 3 j" from an ISO date or a timestamp in ms; "—" when unknown. */
export function since(date: string | number | null | undefined, now = Date.now()): string {
  if (date === null || date === undefined) return "—";
  const ms = typeof date === "number" ? date : Date.parse(date);
  if (Number.isNaN(ms)) return "—";
  const minutes = Math.floor((now - ms) / 60_000);
  if (minutes < 1) return "à l'instant";
  if (minutes < 60) return `il y a ${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `il y a ${hours} h`;
  const days = Math.floor(hours / 24);
  if (days < 31) return `il y a ${days} j`;
  const months = Math.floor(days / 30.44);
  if (months < 12) return `il y a ${months} mois`;
  const years = Math.floor(days / 365.25);
  return `il y a ${years} an${years > 1 ? "s" : ""}`;
}

/** "12 déc. 2026" from an ISO date or a timestamp in ms. */
export function shortDate(date: string | number | null | undefined): string {
  if (date === null || date === undefined) return "—";
  const ms = typeof date === "number" ? date : Date.parse(date);
  if (Number.isNaN(ms)) return "—";
  return new Date(ms).toLocaleDateString("fr-FR", { day: "numeric", month: "short", year: "numeric" });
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
