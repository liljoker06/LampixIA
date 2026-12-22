import { save } from "@tauri-apps/plugin-dialog";
import { i18n } from "../i18n";
import { api } from "./api";
import { nameFrom } from "./picture";

export const isPdf = (path: string) => path.toLowerCase().endsWith(".pdf");

/** The document in an answer: models often put it in a code block, between a few words to the user. */
export function documentIn(answer: string): string {
  const block = /^```(?:markdown|md)[ \t]*\n([\s\S]*)\n```[ \t]*$/im.exec(answer)?.[1];
  const single = answer.match(/^```(?:markdown|md)[ \t]*$/gim)?.length === 1;
  if (block && single && block.length > answer.length / 2) return block;

  // Or between two lines: "Here is your letter:", the letter, "Click the button to save the PDF."
  const parts = answer.trim().split(/\n+[ \t]*(?:---+|\*\*\*+)[ \t]*\n+/);
  const aside = (part: string) => part.length < 400 && !/\n\s*\n|^\s*#/.test(part);
  if (parts.length > 1 && aside(parts[0]) && (/:\s*$/.test(parts[0]) || /\bpdf\b/i.test(parts[0]))) parts.shift();
  const last = parts.at(-1) ?? "";
  if (parts.length > 1 && aside(last) && /\bpdf\b/i.test(last)) parts.pop();
  return parts.join("\n\n---\n\n");
}

/** The first title of a text, or its first words, without the marks of Markdown. */
function titleOf(markdown: string): string {
  const lines = markdown.split("\n").filter((line) => line.trim() && !line.trim().startsWith("```"));
  const first = lines.find((line) => /^#{1,3}\s/.test(line)) ?? lines[0] ?? "";
  return first
    .replace(/^[#>\s*+-]+/, "")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[*_`]/g, "")
    .trim();
}

/** Asks where, then saves an answer there as a PDF; `false` when the user gave up. */
export async function savePdf(answer: string): Promise<boolean> {
  const { t } = i18n();
  const markdown = documentIn(answer);
  const title = nameFrom(titleOf(markdown)) ?? t("pdf.fileName");
  const path = await save({
    title: t("pdf.saveAs"),
    defaultPath: `${title}.pdf`,
    filters: [{ name: "PDF", extensions: ["pdf"] }],
  });
  if (!path) return false;
  await api.pdfSave(markdown, title, path);
  return true;
}
