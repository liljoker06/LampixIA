import { useMemo } from "react";
import { cx } from "./ui";

type LineKind = "file" | "meta" | "hunk" | "add" | "del" | "context" | "note";

interface DiffLine {
  kind: LineKind;
  /** Without the leading `+`, `-` or space; a file's path for `file`. */
  text: string;
  old?: number;
  new?: number;
}

const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/** The path a `--- a/x` or `+++ b/x` header names; `null` for `/dev/null`. */
function headerPath(line: string): string | null {
  const path = line.slice(4).replace(/\t.*$/, "");
  if (path === "/dev/null") return null;
  return path.replace(/^[ab]\//, "");
}

/**
 * Splits a unified diff into lines to draw, with their line numbers. Takes git's output
 * (`diff --git` headers) as well as a bare `---`/`+++`/`@@` diff.
 */
export function parseDiff(text: string): DiffLine[] {
  const lines: DiffLine[] = [];
  let oldNo = 0;
  let newNo = 0;
  // Lines the current hunk still has, by its header: past them, `---` is a header again.
  let oldLeft = 0;
  let newLeft = 0;
  let oldPath: string | null = null;
  // Whether the current file's header is drawn: git's comes first, a bare diff's with `+++`.
  let headed = false;
  const raw = text.split("\n");
  if (raw.at(-1) === "") raw.pop();

  for (const line of raw) {
    if (line.startsWith("diff --git ")) {
      oldLeft = newLeft = 0;
      const at = line.lastIndexOf(" b/");
      lines.push({ kind: "file", text: at === -1 ? line.slice(11) : line.slice(at + 3) });
      headed = true;
      continue;
    }
    if (oldLeft > 0 || newLeft > 0) {
      const sign = line[0];
      if (sign === "+") {
        newLeft--;
        lines.push({ kind: "add", text: line.slice(1), new: newNo++ });
        continue;
      }
      if (sign === "-") {
        oldLeft--;
        lines.push({ kind: "del", text: line.slice(1), old: oldNo++ });
        continue;
      }
      if (sign === " " || line === "") {
        oldLeft--;
        newLeft--;
        lines.push({ kind: "context", text: line.slice(1), old: oldNo++, new: newNo++ });
        continue;
      }
    }
    if (line.startsWith("\\")) {
      lines.push({ kind: "note", text: line });
      continue;
    }
    const hunk = HUNK.exec(line);
    if (hunk) {
      oldNo = Number(hunk[1]);
      oldLeft = hunk[2] === undefined ? 1 : Number(hunk[2]);
      newNo = Number(hunk[3]);
      newLeft = hunk[4] === undefined ? 1 : Number(hunk[4]);
      lines.push({ kind: "hunk", text: line });
      headed = false;
      continue;
    }
    oldLeft = newLeft = 0;
    if (line.startsWith("--- ")) {
      oldPath = headerPath(line);
      continue;
    }
    if (line.startsWith("+++ ")) {
      // A bare diff has no `diff --git` line: its `+++` names the file.
      const path = headerPath(line) ?? oldPath;
      if (!headed && path) lines.push({ kind: "file", text: path });
      headed = true;
      continue;
    }
    // `index 1a2b..3c4d` tells nothing a reader needs.
    if (!line.startsWith("index ")) lines.push({ kind: "meta", text: line });
  }
  return lines;
}

const ROW: Record<LineKind, string> = {
  file: "mt-2 first:mt-0 border-y border-line bg-elev px-3 py-1 font-sans text-[12px] font-medium text-text",
  meta: "px-3 text-faint",
  hunk: "bg-hover/50 px-3 text-faint",
  add: "bg-emerald-500/10 text-emerald-200",
  del: "bg-red-500/10 text-red-200",
  context: "text-muted",
  note: "px-3 text-faint italic",
};

const SIGN: Partial<Record<LineKind, string>> = { add: "+", del: "-", context: " " };

/**
 * A unified diff, drawn: added lines green-tinted, removed lines red-tinted, hunk headers
 * faint, with the old and new line numbers. Scrolls by itself; give it a height.
 */
export function UnifiedDiff({ text, className }: { text: string; className?: string }) {
  const lines = useMemo(() => parseDiff(text), [text]);
  return (
    <div className={cx("selectable overflow-auto font-mono text-[11.5px] leading-[1.6] [tab-size:4]", className)}>
      <div className="min-w-max pb-2">
        {lines.map((line, i) =>
          line.kind in SIGN ? (
            <div key={i} className={cx("flex", ROW[line.kind])}>
              <span className="w-11 shrink-0 select-none pr-2 text-right text-faint/70">{line.old ?? ""}</span>
              <span className="w-11 shrink-0 select-none pr-2 text-right text-faint/70">{line.new ?? ""}</span>
              <span className="w-4 shrink-0 select-none text-center opacity-70">{SIGN[line.kind]}</span>
              <span className="whitespace-pre pr-4">{line.text}</span>
            </div>
          ) : (
            <div key={i} className={cx("whitespace-pre", ROW[line.kind])}>
              {line.text}
            </div>
          ),
        )}
      </div>
    </div>
  );
}
