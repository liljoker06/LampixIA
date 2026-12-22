//! `read_document`: the pages of a PDF joined to the conversation that the model doesn't have
//! before its eyes, by number or by the words they hold. Offered only when there are some.

use std::fmt::Write as _;

use djinio_core::{FileFacts, ToolStep};
use djinio_i18n::tr;
use djinio_inference::{ToolCall, ToolSpec};
use serde::Deserialize;

use super::{Toolbox, files, parse};
use crate::documents::{Kept, page_text};

pub const READ_DOCUMENT: &str = "read_document";

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: READ_DOCUMENT.into(),
        description: "Read a PDF document the user joined to the conversation: from a page on, or only the lines that \
                      hold some words, with their page. To find something in a long document, look for its words \
                      first, then read the pages found."
            .into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "document": { "type": "string", "description": "The name of the document. Not needed when there is only one." },
                "page": { "type": "integer", "description": "The first page to read. Default: 1." },
                "search": { "type": "string", "description": "A word or a few words to look for, in the document's language, instead of reading." }
            }
        }),
    }]
}

pub fn handles(name: &str) -> bool {
    name == READ_DOCUMENT
}

#[derive(Deserialize)]
struct Args {
    #[serde(default, alias = "name", alias = "file")]
    document: Option<String>,
    #[serde(default, deserialize_with = "files::lenient_number")]
    page: Option<u64>,
    #[serde(default, alias = "query")]
    search: Option<String>,
}

/// What the step shows: the words looked for, or the document.
pub fn input(call: &ToolCall) -> Option<String> {
    let args: Args = parse(&call.arguments).ok()?;
    args.search.filter(|words| !words.trim().is_empty()).or(args.document)
}

pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: Args = parse(&call.arguments)?;
    let document = find(&toolbox.documents, args.document.as_deref())?.clone();
    let budget = toolbox.page_chars;
    let (text, facts) = files::blocking(move || {
        let pages = document.read().ok_or_else(|| gone(&document.name))?;
        match args.search.as_deref().map(str::trim).filter(|words| !words.is_empty()) {
            Some(words) => Ok(search(&document.name, &pages, words, budget)),
            None => {
                let first = args.page.unwrap_or(1).max(1) as usize;
                read(&document.name, &pages, first, usize::MAX, budget, "read_document with page")
            }
        }
    })
    .await?;
    step.files = Some(facts);
    Ok(text)
}

/// The document named, however roughly; the only one, or the latest, when none is.
fn find<'a>(documents: &'a [Kept], name: Option<&str>) -> Result<&'a Kept, String> {
    let first = documents.first().ok_or_else(|| gone(name.unwrap_or_default()))?;
    let Some(name) = name.map(plain).filter(|name| !name.is_empty()) else { return Ok(first) };
    let known = |document: &&Kept| {
        let own = plain(&document.name);
        own.contains(&name) || name.contains(own.trim_end_matches(".pdf"))
    };
    if documents.len() == 1 {
        return Ok(first);
    }
    documents.iter().find(known).ok_or_else(|| {
        let names: Vec<_> = documents.iter().map(|document| format!("\"{}\"", document.name)).collect();
        let names = names.join(", ");
        tr!(
            "No document has this name. Those of this conversation: {names}.",
            "Aucun document n'a ce nom. Ceux de cette conversation : {names}.",
            "Ningún documento tiene ese nombre. Los de esta conversación: {names}.",
        )
    })
}

/// `count` pages from the `first`, as far as the budget goes; `next`: the call that reads on, up
/// to the number of the page.
pub(super) fn read(
    name: &str,
    pages: &[String],
    first: usize,
    count: usize,
    budget: usize,
    next: &str,
) -> Result<(String, FileFacts), String> {
    let total = pages.len();
    if first > total {
        return Err(tr!(
            "\"{name}\" has only {total} pages.",
            "« {name} » n'a que {total} pages.",
            "«{name}» solo tiene {total} páginas.",
        ));
    }
    let mut out = String::new();
    let mut last = first - 1;
    for (index, page) in pages.iter().enumerate().skip(first - 1).take(count) {
        let page = page_text(index + 1, page);
        if out.len() + page.len() > budget {
            if out.is_empty() {
                // One page at least, however long: otherwise the model could never read on.
                out.push_str(cut(&page, budget));
                out.push_str("\n[The end of this page was cut: it is too long.]\n");
                last = index + 1;
            }
            break;
        }
        out.push_str(&page);
        last = index + 1;
    }
    if last < total {
        let _ = write!(out, "\n[Pages {first} to {last} of {total}. To read on, call {next} {}.]", last + 1);
    } else {
        let _ = write!(out, "\n[The end of \"{name}\".]");
    }
    let lines = Some([first as u64, last as u64]);
    Ok((out.trim().to_owned(), FileFacts { count: total as u64, lines, more: first > 1 || last < total, ..FileFacts::default() }))
}

/// The lines that hold the words as they are written; else, those that hold most of them.
fn search(name: &str, pages: &[String], words: &str, budget: usize) -> (String, FileFacts) {
    let wanted = plain(words);
    let each: Vec<&str> = wanted.split_whitespace().filter(|word| word.chars().count() > 2).collect();
    let lines = || {
        pages.iter().enumerate().flat_map(|(index, page)| page.lines().map(move |line| (index + 1, line.trim())))
    };
    let mut found: Vec<(usize, &str)> = lines().filter(|(_, line)| plain(line).contains(&wanted)).collect();
    if found.is_empty() && !each.is_empty() {
        let score = |line: &str| {
            let line = plain(line);
            each.iter().filter(|word| line.contains(**word)).count()
        };
        let best = lines().map(|(_, line)| score(line)).max().unwrap_or(0);
        if best > 0 {
            found = lines().filter(|(_, line)| score(line) == best).collect();
        }
    }
    let total = found.len();
    if total == 0 {
        let text = format!(
            "Nothing in \"{name}\" ({} pages) holds \"{words}\". Try another word, or read it by page.",
            pages.len()
        );
        return (text, FileFacts::default());
    }
    let mut out = format!("Lines of \"{name}\" that hold \"{words}\":\n");
    let mut shown = 0;
    for (page, line) in found {
        let line = format!("Page {page}: {}\n", cut(line, 300));
        if shown > 0 && out.len() + line.len() > budget {
            break;
        }
        out.push_str(&line);
        shown += 1;
    }
    if shown < total {
        let _ = write!(out, "[…and {} more. Look for something more precise to see them.]", total - shown);
    } else {
        out.push_str("[Read a page whole with `page`.]");
    }
    (out, FileFacts { count: total as u64, more: shown < total, ..FileFacts::default() })
}

fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Without capitals or accents, which models and scanners often leave out.
fn plain(text: &str) -> String {
    let letters = text.trim().chars().flat_map(char::to_lowercase).map(|char| match char {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        '’' => '\'',
        '\u{a0}' | '\u{202f}' => ' ',
        other => other,
    });
    letters.collect()
}

fn gone(name: &str) -> String {
    tr!(
        "The document \"{name}\" is no longer there.",
        "Le document « {name} » n'est plus là.",
        "El documento «{name}» ya no está.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEXT: &str = "read_document with page";

    fn pages() -> Vec<String> {
        vec!["Contrat de location\nLoyer : 740 €".into(), "Dépôt de garantie : 1 480 €".into(), String::new()]
    }

    #[test]
    fn pages_are_read_within_the_budget() {
        let (all, facts) = read("bail.pdf", &pages(), 1, 9, 10_000, NEXT).unwrap();
        assert!(all.starts_with("--- Page 1 ---\nContrat") && all.contains("(no text on this page)"), "{all}");
        assert!(all.ends_with("[The end of \"bail.pdf\".]"), "{all}");
        assert_eq!((facts.count, facts.lines, facts.more), (3, Some([1, 3]), false));
        let (first, facts) = read("bail.pdf", &pages(), 1, 9, 70, NEXT).unwrap();
        assert!(first.ends_with("[Pages 1 to 1 of 3. To read on, call read_document with page 2.]"), "{first}");
        assert!(facts.more);
        let (cut, _) = read("bail.pdf", &pages(), 1, 9, 20, NEXT).unwrap();
        assert!(cut.contains("was cut"), "a page at least: {cut}");
        assert!(read("bail.pdf", &pages(), 4, 9, 100, NEXT).is_err());
    }

    #[test]
    fn words_are_found_without_their_accents() {
        let (found, facts) = search("bail.pdf", &pages(), "DEPOT de garantie", 10_000);
        assert!(found.contains("Page 2: Dépôt de garantie : 1 480 €"), "{found}");
        assert_eq!(facts.count, 1);
        // Not written this way: the line with most of the words.
        let (found, _) = search("bail.pdf", &pages(), "montant du loyer", 10_000);
        assert!(found.contains("Page 1: Loyer : 740 €"), "{found}");
        assert!(search("bail.pdf", &pages(), "assurance", 10_000).0.starts_with("Nothing in"));
    }

    #[test]
    fn a_document_is_known_by_part_of_its_name() {
        let kept = |name: &str| Kept { name: name.into(), text: "x.txt".into() };
        let two = [kept("Facture été.pdf"), kept("bail.pdf")];
        assert_eq!(find(&two, None).unwrap().name, "Facture été.pdf", "the latest");
        assert_eq!(find(&two, Some("bail")).unwrap().name, "bail.pdf");
        assert_eq!(find(&two, Some("facture ete")).unwrap().name, "Facture été.pdf");
        assert!(find(&two, Some("devis")).unwrap_err().contains("bail.pdf"));
        assert_eq!(find(&two[1..], Some("the document")).unwrap().name, "bail.pdf", "the only one");
        assert!(find(&[], None).is_err());
    }
}
