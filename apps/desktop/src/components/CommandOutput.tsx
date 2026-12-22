import { useLayoutEffect, useRef } from "react";
import { useT } from "../i18n";
import { Slotted } from "./controls";
import { cx } from "./ui";

// What the cards and lines about a command share, in an answer or in the background.

/** The folder a command runs in, when it is not the project's own. */
export function CommandFolder({ path }: { path: string }) {
  const { t } = useT();
  return (
    <p className="break-words">
      <Slotted text={t("commands.inFolder")} slots={{ folder: <span className="font-mono text-[11px]">{path}</span> }} />
    </p>
  );
}

/** What a command printed, from its end: followed as it grows, unless the user scrolled up to read. */
export function CommandOutput({ output, cut, className }: { output: string; cut?: boolean; className: string }) {
  const { t } = useT();
  const box = useRef<HTMLPreElement>(null);
  const following = useRef(true);
  const text = output.trimEnd();

  useLayoutEffect(() => {
    if (box.current && following.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text]);

  function onScroll() {
    const el = box.current!;
    following.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
  }

  return (
    <div>
      {cut && <p className="mb-1 text-[11px] text-faint">{t("commands.cut")}</p>}
      {/* Reached with the keyboard too, to scroll it. */}
      <pre
        ref={box}
        tabIndex={0}
        role="region"
        aria-label={t("commands.output")}
        onScroll={onScroll}
        className={cx(
          "selectable overflow-y-auto rounded-md border border-line bg-bg/70 px-2.5 py-1.5 font-mono text-[11.5px] leading-[1.5] break-words whitespace-pre-wrap text-muted outline-none focus-visible:border-line-strong",
          className,
        )}
      >
        {text}
      </pre>
    </div>
  );
}
