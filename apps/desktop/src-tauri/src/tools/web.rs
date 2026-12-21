//! The web tools: `web_search` and `fetch_url`. Their steps list the pages found
//! or read.

use std::fmt::Write as _;

use djinio_core::{Source, ToolStep};
use djinio_inference::{ToolCall, ToolSpec};
use djinio_web::{FetchOptions, SearchOptions};
use serde::Deserialize;

use super::{Toolbox, invalid_arguments, parse};

pub const WEB_SEARCH: &str = "web_search";
pub const FETCH_URL: &str = "fetch_url";

/// Results given to the model for one search.
const MAX_RESULTS: usize = 8;

/// Pages keep their links (so the model can follow them) from this size on.
const LINKS_FROM_CHARS: usize = 12_000;

/// The tools offered to the model when the web is on.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: WEB_SEARCH.into(),
            description: "Search the web. Returns the title, address and an extract of the best \
                          results. Use it for recent events, current versions, documentation, \
                          prices, or any fact you are not sure of."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "What to search for, as you would type it in a search engine." }
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: FETCH_URL.into(),
            description: "Read a web page (http or https) and return its main text. Use it on \
                          the addresses found by web_search to get the details before answering."
                .into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "The full address of the page, starting with http:// or https://." }
                },
                "required": ["url"]
            }),
        },
    ]
}

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
}

#[derive(Deserialize)]
struct FetchArgs {
    url: String,
}

pub fn handles(name: &str) -> bool {
    matches!(name, WEB_SEARCH | FETCH_URL)
}

/// What the step shows while the call runs: the query or the address.
pub fn input(call: &ToolCall) -> Option<String> {
    match call.name.as_str() {
        WEB_SEARCH => parse::<SearchArgs>(&call.arguments).ok().map(|a| a.query),
        FETCH_URL => parse::<FetchArgs>(&call.arguments).ok().map(|a| a.url),
        _ => None,
    }
}

/// Runs a call [`handles`] accepts and lists the pages found or read in the step.
pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    if call.name == WEB_SEARCH { search(toolbox, call, step).await } else { fetch(toolbox, call, step).await }
}

async fn search(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: SearchArgs = parse(&call.arguments)?;
    let query = args.query.trim();
    if query.is_empty() {
        return Err(invalid_arguments(&call.arguments));
    }
    let options = SearchOptions {
        max_results: MAX_RESULTS,
        language: Some(djinio_i18n::lang().code().to_owned()),
        source: toolbox.source.clone(),
    };
    let found = toolbox.web.search(query, &options).await.map_err(|error| error.to_string())?;
    step.sources = found.results.iter().map(|r| Source { title: r.title.clone(), url: r.url.clone() }).collect();
    Ok(format_results(query, &found.results))
}

async fn fetch(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: FetchArgs = parse(&call.arguments)?;
    let url = args.url.trim();
    if url.is_empty() {
        return Err(invalid_arguments(&call.arguments));
    }
    let page = toolbox
        .web
        .fetch(
            url,
            // Links take a third to a half of a page's text: a small context keeps the words.
            &FetchOptions { max_chars: toolbox.page_chars, links: toolbox.page_chars >= LINKS_FROM_CHARS },
        )
        .await
        .map_err(|error| error.to_string())?;
    step.sources = vec![Source { title: page.title.clone().unwrap_or_else(|| page.url.clone()), url: page.url.clone() }];
    Ok(format_page(&page))
}

fn format_results(query: &str, results: &[djinio_web::SearchResult]) -> String {
    if results.is_empty() {
        return format!("No results for \"{query}\". Try other words.");
    }
    let mut text = format!("Results for \"{query}\":\n");
    for (rank, result) in results.iter().enumerate() {
        let _ = write!(text, "\n[{}] {}\n{}\n", rank + 1, result.title, result.url);
        if !result.snippet.trim().is_empty() {
            let _ = writeln!(text, "{}", result.snippet.trim());
        }
    }
    text
}

fn format_page(page: &djinio_web::Page) -> String {
    let mut text = String::new();
    if let Some(title) = &page.title {
        let _ = writeln!(text, "Title: {title}");
    }
    let _ = writeln!(text, "Address: {}\n", page.url);
    text.push_str(page.text.trim());
    if page.truncated {
        text.push_str("\n\n[The page is longer: only its beginning is shown.]");
    }
    text
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_describe_both_tools() {
        let names: Vec<_> = specs().into_iter().map(|spec| spec.name).collect();
        assert_eq!(names, [WEB_SEARCH, FETCH_URL]);
    }

    #[test]
    fn results_are_numbered_for_the_model() {
        let results = vec![djinio_web::SearchResult {
            title: "Rust 1.92".into(),
            url: "https://blog.rust-lang.org/".into(),
            snippet: "Released today.".into(),
            engines: vec!["mojeek".into()],
        }];
        let text = format_results("rust release", &results);
        assert!(text.contains("[1] Rust 1.92\nhttps://blog.rust-lang.org/\nReleased today."), "{text}");
        assert!(format_results("nothing", &[]).starts_with("No results"));
    }
}
