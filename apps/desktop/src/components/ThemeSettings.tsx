import { Check, Palette } from "lucide-react";
import { useT } from "../i18n";
import { THEMES, type Theme, useTheme } from "../lib/theme";
import { cx } from "./ui";

/** The Theme section of Settings: each choice shows a small window in its own colours. */
export function ThemeSettings() {
  const { t } = useT();
  const theme = useTheme((s) => s.theme);
  const setTheme = useTheme((s) => s.setTheme);

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <Palette size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("theme.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("theme.intro")}</p>
        </div>
      </div>
      <div role="radiogroup" aria-label={t("theme.title")} className="grid grid-cols-2 gap-3 px-4 py-3.5 sm:grid-cols-4">
        {THEMES.map((id) => (
          <button
            key={id}
            type="button"
            role="radio"
            aria-checked={theme === id}
            onClick={() => setTheme(id)}
            className={cx(
              "flex flex-col justify-start rounded-lg border p-1.5 text-left transition-colors",
              theme === id ? "border-accent bg-accent/10" : "border-line hover:bg-hover",
            )}
          >
            <Preview theme={id} />
            <span className="mt-2 flex items-center gap-1.5 px-1 text-[12.5px]">
              {t(`theme.${id}`)}
              {theme === id && <Check size={13} className="text-accent" />}
            </span>
            <span className="block px-1 pb-0.5 text-[11px] text-faint">{t(`theme.${id}Hint`)}</span>
          </button>
        ))}
      </div>
    </section>
  );
}

/** `data-theme` gives this corner of the page the colours of another theme. */
function Preview({ theme }: { theme: Theme }) {
  return (
    <span data-theme={theme} aria-hidden="true" className="flex h-16 overflow-hidden rounded-md border border-line bg-bg">
      <span className="flex w-1/3 flex-col gap-1 border-r border-line bg-panel p-1.5">
        <span className="h-1 w-4/5 rounded-full bg-accent" />
        <span className="h-1 w-full rounded-full bg-line" />
        <span className="h-1 w-3/5 rounded-full bg-line" />
      </span>
      <span className="flex flex-1 flex-col gap-1 p-1.5">
        <span className="ml-auto h-2 w-3/5 rounded bg-elev" />
        <span className="h-1 w-full rounded-full bg-text/70" />
        <span className="h-1 w-4/5 rounded-full bg-muted/60" />
        <span className="mt-auto h-2.5 w-full rounded border border-line bg-panel" />
      </span>
    </span>
  );
}
