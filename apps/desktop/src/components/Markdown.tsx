import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, ChevronDown, Copy, Play } from "lucide-react";
import { type ReactNode, memo, useRef, useState } from "react";
import ReactMarkdown, { type Components, type ExtraProps } from "react-markdown";
import remarkGfm from "remark-gfm";
import { useT } from "../i18n";
import { previewKind, useArtifacts } from "../lib/artifacts";
import { cx } from "./ui";

type HastElement = NonNullable<ExtraProps["node"]>;
type HastChild = HastElement["children"][number];

/** The text of a node, as written. */
function textOf(node: HastChild | HastElement): string {
  if ("value" in node && typeof node.value === "string") return node.value;
  return "children" in node ? node.children.map((c) => textOf(c as HastChild)).join("") : "";
}

/** "html" from `class="language-html"`. */
function languageOf(code: HastElement): string {
  const names: unknown = code.properties?.className;
  const list = Array.isArray(names) ? names.map(String) : String(names ?? "").split(" ");
  return list.find((c) => c.startsWith("language-"))?.slice("language-".length) ?? "";
}

// Links open in the system browser: navigating the app window away would lose it.
const components: Components = {
  a: ({ href, children }) => (
    <a
      href={href}
      title={href}
      onClick={(event) => {
        event.preventDefault();
        if (href && /^https?:\/\//i.test(href)) void openUrl(href);
      }}
    >
      {children}
    </a>
  ),
  pre: ({ node, children }) => <CodeBlock node={node}>{children}</CodeBlock>,
};

/** A longer block starts folded: only its first lines show, and one click shows the rest. */
const LONG_LINES = 18;
/** Height of a folded block: about eight lines. */
const FOLDED_HEIGHT = "13em";

/** A code block with its language, Copy, and Preview when it can run in the side panel. */
function CodeBlock({ node, children }: { node?: HastElement; children: ReactNode }) {
  const [copied, setCopied] = useState(false);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const { t, tn } = useT();
  const code = node?.children.find((c): c is HastElement => c.type === "element" && c.tagName === "code");
  const lang = code ? languageOf(code) : "";
  // The Markdown text has no final newline; the rendered block does.
  const text = code ? textOf(code).replace(/\n$/, "") : "";
  const lines = text.split("\n").length;
  const long = lines > LONG_LINES;
  const folded = long && !open;
  const kind = code ? previewKind(lang, text) : null;
  const shown = useArtifacts((s) => kind !== null && s.shown?.code === text);

  async function copy() {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  function toggle() {
    setOpen(!open);
    // Folded from its last line: the block stays in sight instead of leaving by the top.
    if (open) requestAnimationFrame(() => root.current?.scrollIntoView({ block: "nearest" }));
  }

  return (
    <div ref={root} className="my-[0.65em] overflow-hidden rounded-[10px] border border-line bg-code">
      <div className="flex h-8 items-center gap-1 border-b border-line pr-1.5 pl-3.5 text-[11.5px] text-faint select-none">
        <span className="truncate font-mono">{lang || t("artifacts.plainText")}</span>
        <span className="mr-auto shrink-0">{long && `· ${tn("files.lines", lines)}`}</span>
        {kind && (
          <button
            type="button"
            title={t("artifacts.previewTitle")}
            onClick={() => useArtifacts.getState().open({ kind, lang, code: text })}
            className={cx(
              "flex h-6 items-center gap-1 rounded-md px-2 transition-colors",
              shown ? "bg-accent/15 text-accent" : "text-accent/90 hover:bg-hover hover:text-accent",
            )}
          >
            <Play size={11} />
            {t("artifacts.preview")}
          </button>
        )}
        <button
          type="button"
          title={t("artifacts.copyCode")}
          onClick={() => void copy()}
          className="flex h-6 items-center gap-1 rounded-md px-2 transition-colors hover:bg-hover hover:text-text"
        >
          {copied ? <Check size={11} /> : <Copy size={11} />}
          {copied ? t("common.copied") : t("common.copy")}
        </button>
      </div>
      {/* The block's own frame is the box above; `.md pre` draws one of its own. */}
      <pre
        style={{
          margin: 0,
          border: 0,
          borderRadius: 0,
          background: "transparent",
          ...(folded && {
            maxHeight: FOLDED_HEIGHT,
            overflow: "hidden",
            maskImage: "linear-gradient(to bottom, black 45%, transparent)",
          }),
        }}
      >
        {children}
      </pre>
      {long && (
        <button
          type="button"
          aria-expanded={open}
          onClick={toggle}
          className="flex h-8 w-full items-center justify-center gap-1.5 border-t border-line text-[11.5px] text-muted transition-colors select-none hover:bg-hover hover:text-text"
        >
          <ChevronDown size={13} className={cx("transition-transform", open && "rotate-180")} />
          {open ? t("chat.showLess") : t("chat.showLines", { count: lines })}
        </button>
      )}
    </div>
  );
}

/** Renders model output. Raw HTML in the text is not interpreted. */
export const Markdown = memo(function Markdown({ text }: { text: string }) {
  return (
    <div className="md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {text}
      </ReactMarkdown>
    </div>
  );
});
