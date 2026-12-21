//! The versions tool: `software_versions`, read from the table the project's
//! pipeline publishes every day (installed from Settings). It works offline, so it
//! is offered whenever the table is installed, whatever the 🌐 Web button says.
//! Its step names the product and links to its endoflife.date page.

use std::fmt::Write as _;

use djinio_core::{Source, ToolStep, local_now};
use djinio_inference::{ToolCall, ToolSpec};
use djinio_knowledge::{Cycle, ProductVersions, Status};
use serde::Deserialize;

use super::{Toolbox, invalid_arguments, parse};

pub const SOFTWARE_VERSIONS: &str = "software_versions";

/// Rows always shown, ended cycles included, before older ended ones are left out.
const MIN_ROWS: usize = 6;
const MAX_ROWS: usize = 30;
/// Close names offered for a product the table doesn't know.
const SUGGESTIONS: usize = 8;

pub fn specs() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: SOFTWARE_VERSIONS.into(),
        description: "Look up the release cycles of a software product (language, framework, \
                      database, operating system, tool…) in an offline table from endoflife.date: \
                      latest version of each cycle, release dates, LTS, and whether active support \
                      and security support (end of life) are over as of today. Use it before \
                      stating any version number, release date or support date."
            .into(),
        parameters: serde_json::json!({
            "type": "object",
            "properties": {
                "product": {
                    "type": "string",
                    "description": "The product's name or endoflife.date id, such as \"python\", \"nodejs\", \"postgresql\", \"ubuntu\" or \"react\"."
                }
            },
            "required": ["product"]
        }),
    }]
}

#[derive(Deserialize)]
struct Args {
    product: String,
}

pub fn handles(name: &str) -> bool {
    name == SOFTWARE_VERSIONS
}

/// What the step shows while the call runs: the product asked for.
pub fn input(call: &ToolCall) -> Option<String> {
    parse::<Args>(&call.arguments).ok().map(|a| a.product)
}

pub async fn run(toolbox: &Toolbox<'_>, call: &ToolCall, step: &mut ToolStep) -> Result<String, String> {
    let args: Args = parse(&call.arguments)?;
    let product = args.product.trim();
    if product.is_empty() {
        return Err(invalid_arguments(&call.arguments));
    }
    let knowledge = toolbox.knowledge;
    let today = local_now().date_naive();
    let found = knowledge.versions(product, today).map_err(|error| error.to_string())?;
    let table = knowledge.installed().map(|i| i.version).unwrap_or_default();
    let Some(versions) = found else {
        let close = knowledge.suggestions(product, SUGGESTIONS).map_err(|error| error.to_string())?;
        return Ok(unknown(product, &close));
    };
    let url = versions.url.clone().unwrap_or_else(|| format!("https://endoflife.date/{}", versions.id));
    step.sources = vec![Source { title: versions.name.clone(), url }];
    Ok(format_versions(&versions, &table, toolbox.page_chars))
}

fn unknown(product: &str, close: &[djinio_knowledge::ProductRef]) -> String {
    let mut text = format!("\"{product}\" is not in the software versions table.");
    if close.is_empty() {
        text.push_str(" No product has a close name: say you couldn't check it here.");
    } else {
        let names: Vec<String> = close.iter().map(|p| format!("{} (\"{}\")", p.name, p.id)).collect();
        let _ = write!(text, " Close names: {}. Call {SOFTWARE_VERSIONS} again with one of them if it is the one meant.", names.join(", "));
    }
    text
}

/// A compact table for the model: one row per cycle, newest first.
fn format_versions(versions: &ProductVersions, table: &str, budget: usize) -> String {
    let today = versions.today;
    let mut head = format!(
        "{} (endoflife.date id \"{}\"): release cycles, newest first, with their status on {today}.\n\
         cycle | latest | latest release date | first released | LTS | active support | security support (end of life)\n",
        versions.name, versions.id,
    );
    if versions.cycles.is_empty() {
        head = format!("{} (endoflife.date id \"{}\"): no release cycles are listed.\n", versions.name, versions.id);
    }
    let shown = rows_shown(&versions.cycles);
    let mut rows: Vec<String> = versions.cycles[..shown].iter().map(row).collect();
    let url = versions.url.clone().unwrap_or_else(|| format!("https://endoflife.date/{}", versions.id));
    let source = format!(
        "Source: endoflife.date ({url}), table of {table}. Releases after {table} are not in it."
    );
    // A small context keeps the newest cycles.
    let mut hidden = versions.cycles.len() - shown;
    while rows.len() > 3 && head.len() + rows.iter().map(|r| r.len() + 1).sum::<usize>() + source.len() + 80 > budget {
        rows.pop();
        hidden += 1;
    }
    let mut text = head;
    for row in &rows {
        text.push_str(row);
        text.push('\n');
    }
    if hidden > 0 {
        let _ = writeln!(text, "(+{hidden} older cycles not shown)");
    }
    text.push_str(&source);
    text
}

/// Every cycle still in security support, and at least a few ended ones.
fn rows_shown(cycles: &[Cycle]) -> usize {
    let alive = cycles.iter().rposition(|c| !c.eol.is_ended()).map_or(0, |i| i + 1);
    alive.max(MIN_ROWS).min(cycles.len()).min(MAX_ROWS)
}

fn row(cycle: &Cycle) -> String {
    let dash = |value: &Option<String>| value.as_deref().filter(|v| !v.trim().is_empty()).unwrap_or("—").to_owned();
    let name = match &cycle.codename {
        Some(codename) => format!("{} ({codename})", cycle.cycle),
        None => cycle.cycle.clone(),
    };
    format!(
        "{name} | {} | {} | {} | {} | {} | {}",
        dash(&cycle.latest),
        dash(&cycle.latest_date),
        dash(&cycle.release_date),
        if cycle.lts { "LTS" } else { "—" },
        status(cycle.support, false),
        status(cycle.eol, true),
    )
}

fn status(status: Status, is_eol: bool) -> String {
    match status {
        Status::Ongoing { until: Some(date) } => format!("supported until {date}"),
        Status::Ongoing { until: None } if is_eol => "supported, no end date planned".into(),
        Status::Ongoing { until: None } => "supported".into(),
        Status::Ended { on: Some(date) } => format!("ended {date}"),
        Status::Ended { on: None } => "ended".into(),
        Status::Unknown => "unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use djinio_knowledge::NaiveDate;

    use super::*;

    fn cycle(name: &str, eol: Status) -> Cycle {
        Cycle {
            cycle: name.into(),
            codename: None,
            release_date: Some("2024-10-07".into()),
            latest: Some(format!("{name}.1")),
            latest_date: None,
            lts: false,
            support: Status::Ended { on: NaiveDate::from_ymd_opt(2026, 10, 1) },
            eol,
        }
    }

    fn product(cycles: Vec<Cycle>) -> ProductVersions {
        ProductVersions {
            id: "python".into(),
            name: "Python".into(),
            category: None,
            url: Some("https://endoflife.date/python".into()),
            today: NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
            cycles,
        }
    }

    #[test]
    fn the_table_reads_as_of_today_and_names_its_source() {
        let mut current = cycle("3.13", Status::Ongoing { until: NaiveDate::from_ymd_opt(2029, 10, 31) });
        current.codename = Some("Bookworm".into());
        current.lts = true;
        let text = format_versions(&product(vec![current, cycle("2.7", Status::Ended { on: None })]), "2026-12-21", 8_000);
        assert!(text.starts_with("Python (endoflife.date id \"python\"): release cycles, newest first, with their status on 2026-12-21."), "{text}");
        assert!(text.contains("\n3.13 (Bookworm) | 3.13.1 | — | 2024-10-07 | LTS | ended 2026-10-01 | supported until 2029-10-31\n"), "{text}");
        assert!(text.contains("\n2.7 | 2.7.1 | — | 2024-10-07 | — | ended 2026-10-01 | ended\n"), "{text}");
        assert!(text.ends_with("Source: endoflife.date (https://endoflife.date/python), table of 2026-12-21. Releases after 2026-12-21 are not in it."), "{text}");
    }

    #[test]
    fn long_histories_keep_the_supported_cycles_and_a_few_ended_ones() {
        let mut cycles: Vec<Cycle> =
            (0..4).map(|i| cycle(&format!("4.{i}"), Status::Ongoing { until: None })).collect();
        cycles.extend((0..20).map(|i| cycle(&format!("3.{i}"), Status::Ended { on: None })));
        let text = format_versions(&product(cycles.clone()), "2026-12-21", 8_000);
        assert!(text.contains("\n3.1 |") && !text.contains("\n3.2 |"), "{text}");
        assert!(text.contains("(+18 older cycles not shown)"), "{text}");
        // A small context keeps the newest rows.
        let small = format_versions(&product(cycles), "2026-12-21", 600);
        assert!(small.contains("\n4.0 |") && !small.contains("\n3.0 |"), "{small}");
        assert!(small.len() <= 800, "{}", small.len());
    }

    #[test]
    fn unknown_products_come_with_close_names() {
        let close = [djinio_knowledge::ProductRef { id: "python".into(), name: "Python".into() }];
        let text = unknown("pyton", &close);
        assert!(text.contains("\"pyton\" is not in the software versions table."), "{text}");
        assert!(text.contains("Close names: Python (\"python\")."), "{text}");
        assert!(unknown("cobol", &[]).contains("say you couldn't check it here"));
    }

    #[test]
    fn steps_show_the_product() {
        let call = ToolCall { id: "c".into(), name: SOFTWARE_VERSIONS.into(), arguments: r#"{"product":"node"}"#.into() };
        assert_eq!(input(&call).as_deref(), Some("node"));
        assert!(handles(SOFTWARE_VERSIONS) && !handles("web_search"));
        assert_eq!(specs()[0].name, SOFTWARE_VERSIONS);
    }
}
