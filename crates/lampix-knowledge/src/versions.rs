//! The versions file: the release cycles of ~500 software products (from
//! endoflife.date), and the lookup the `software_versions` tool runs on it.

use chrono::NaiveDate;
use lampix_i18n::tr;
use serde::{Deserialize, Deserializer};

use crate::{Error, Result, manifest::check_schema};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionsFile {
    pub schema: u32,
    #[serde(default)]
    pub generated_at: String,
    pub products: Vec<VersionsProduct>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionsProduct {
    /// endoflife.date's id, such as "nodejs".
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// Newest first.
    #[serde(default)]
    pub releases: Vec<Release>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    #[serde(deserialize_with = "text")]
    pub cycle: String,
    #[serde(default)]
    pub codename: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default, deserialize_with = "optional_text")]
    pub latest: Option<String>,
    #[serde(default)]
    pub latest_date: Option<String>,
    #[serde(default, deserialize_with = "flag")]
    pub lts: bool,
    /// End of active support: an ISO date, "yes" (already ended), "no" (not ended) or
    /// unknown. The pipeline writes both fields alike: whether the phase is over.
    #[serde(default, deserialize_with = "date_or_flag")]
    pub support: Option<String>,
    /// End of life: an ISO date, "yes" (already ended), "no" (no end planned) or unknown.
    #[serde(default, deserialize_with = "date_or_flag")]
    pub eol: Option<String>,
}

/// Where a support period stands on a given day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Still running, until this date when one is planned.
    Ongoing { until: Option<NaiveDate> },
    /// Over, since this date when known.
    Ended { on: Option<NaiveDate> },
    Unknown,
}

impl Status {
    /// "yes": the phase is over (endoflife.date's `isEol` / `isEoas`), "no": it goes on.
    fn of(value: Option<&str>, today: NaiveDate) -> Self {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Self::Unknown };
        let yes = match value.to_ascii_lowercase().as_str() {
            "yes" | "true" => Some(true),
            "no" | "false" => Some(false),
            _ => None,
        };
        if let Some(yes) = yes {
            return if yes { Self::Ended { on: None } } else { Self::Ongoing { until: None } };
        }
        match parse_date(value) {
            Some(date) if date <= today => Self::Ended { on: Some(date) },
            Some(date) => Self::Ongoing { until: Some(date) },
            None => Self::Unknown,
        }
    }

    pub fn is_ended(self) -> bool {
        matches!(self, Self::Ended { .. })
    }
}

/// "2024-10-07", or the date part of "2024-10-07T00:00:00Z".
fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

/// One release cycle, as the tool reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cycle {
    pub cycle: String,
    pub codename: Option<String>,
    pub release_date: Option<String>,
    pub latest: Option<String>,
    pub latest_date: Option<String>,
    pub lts: bool,
    /// Active support (bug fixes).
    pub support: Status,
    /// Security fixes end with the end of life.
    pub eol: Status,
}

/// A product's cycles, newest first, with their status on `today`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductVersions {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub url: Option<String>,
    pub today: NaiveDate,
    pub cycles: Vec<Cycle>,
}

impl ProductVersions {
    pub(crate) fn of(product: &VersionsProduct, today: NaiveDate) -> Self {
        let cycles = product
            .releases
            .iter()
            .map(|r| {
                let eol = Status::of(r.eol.as_deref(), today);
                let support = match Status::of(r.support.as_deref(), today) {
                    // No support without security fixes, whatever the support date said.
                    Status::Ongoing { .. } | Status::Unknown if eol.is_ended() => eol,
                    support => support,
                };
                Cycle {
                    cycle: r.cycle.clone(),
                    codename: r.codename.clone().filter(|c| !c.trim().is_empty()),
                    release_date: r.release_date.clone(),
                    latest: r.latest.clone(),
                    latest_date: r.latest_date.clone(),
                    lts: r.lts,
                    support,
                    eol,
                }
            })
            .collect();
        Self {
            id: product.id.clone(),
            name: product.name.clone(),
            category: product.category.clone(),
            url: product.url.clone(),
            today,
            cycles,
        }
    }
}

/// A product named in suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductRef {
    pub id: String,
    pub name: String,
}

/// What models and people type for a product, mapped to endoflife.date's id. Used
/// only when the file's own aliases don't already say it.
const COMMON_NAMES: &[(&str, &str)] = &[
    ("node", "nodejs"),
    ("node.js", "nodejs"),
    ("py", "python"),
    ("python3", "python"),
    ("cpython", "python"),
    ("k8s", "kubernetes"),
    ("postgres", "postgresql"),
    ("pg", "postgresql"),
    ("golang", "go"),
    // Java SE's release cycles (8, 11, 17, 21…) are the Oracle JDK's.
    ("java", "oracle-jdk"),
    ("jdk", "oracle-jdk"),
    ("mongo", "mongodb"),
    ("ror", "rails"),
    ("ruby on rails", "rails"),
    (".net", "dotnet"),
    ("net core", "dotnet"),
    ("vue", "vue"),
    ("vuejs", "vue"),
    ("reactjs", "react"),
    ("ts", "typescript"),
    ("mysql server", "mysql"),
    ("win", "windows"),
    ("osx", "macos"),
    ("mac os", "macos"),
];

/// The products, ready to be looked up.
#[derive(Debug, Clone)]
pub(crate) struct Index {
    products: Vec<VersionsProduct>,
    /// Per product: its id, name and aliases, lower-case.
    names: Vec<Vec<String>>,
}

impl Index {
    pub fn new(file: VersionsFile) -> Self {
        let names = file
            .products
            .iter()
            .map(|p| {
                let mut names: Vec<String> = [&p.id, &p.name].into_iter().chain(&p.aliases).map(|n| lower(n)).collect();
                names.retain(|n| !n.is_empty());
                names
            })
            .collect();
        Self { products: file.products, names }
    }

    pub fn len(&self) -> usize {
        self.products.len()
    }

    /// By id, name or alias in any case; then the common names ("node", "py"…);
    /// then ignoring spaces and punctuation ("Node JS"); then without a version at
    /// the end ("python 3.12").
    pub fn find(&self, wanted: &str) -> Option<&VersionsProduct> {
        let key = lower(wanted);
        if key.is_empty() {
            return None;
        }
        self.find_exact(&key).or_else(|| {
            let bare = strip_version(&key);
            (bare != key && !bare.is_empty()).then(|| self.find_exact(bare)).flatten()
        })
    }

    fn find_exact(&self, key: &str) -> Option<&VersionsProduct> {
        let by_name = |key: &str| self.names.iter().position(|names| names.iter().any(|n| n == key));
        let found = by_name(key)
            .or_else(|| {
                COMMON_NAMES
                    .iter()
                    .find(|(name, _)| *name == key)
                    .and_then(|(_, id)| self.products.iter().position(|p| p.id.eq_ignore_ascii_case(id)))
            })
            .or_else(|| {
                let key = compact(key);
                (!key.is_empty())
                    .then(|| self.names.iter().position(|names| names.iter().any(|n| compact(n) == key)))
                    .flatten()
            })?;
        self.products.get(found)
    }

    /// Products whose id, name or an alias is close to `wanted`: containing it (or
    /// contained in it), or a few typos away. Best first.
    pub fn suggest(&self, wanted: &str, limit: usize) -> Vec<ProductRef> {
        let key = compact(&lower(strip_version(&lower(wanted))));
        if key.is_empty() {
            return Vec::new();
        }
        let tolerance = (key.chars().count() / 3).max(1);
        let mut scored: Vec<(usize, &VersionsProduct)> = self
            .products
            .iter()
            .zip(&self.names)
            .filter_map(|(product, names)| {
                let score = names
                    .iter()
                    .map(|name| {
                        let name = compact(name);
                        if key.len() >= 3 && (name.contains(&key) || (name.len() >= 3 && key.contains(&name))) {
                            0
                        } else {
                            distance(&key, &name)
                        }
                    })
                    .min()?;
                (score <= tolerance).then_some((score, product))
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.len().cmp(&b.1.name.len())).then_with(|| a.1.id.cmp(&b.1.id)));
        scored.into_iter().take(limit).map(|(_, p)| ProductRef { id: p.id.clone(), name: p.name.clone() }).collect()
    }
}

/// Reads a versions file, schema first (a newer format asks to update Djinio).
pub(crate) fn parse(bytes: &[u8]) -> Result<VersionsFile> {
    let invalid = |reason: String| Error::Invalid { what: "versions", reason };
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    check_schema(&value, "versions")?;
    let file: VersionsFile = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    if file.products.is_empty() {
        return Err(invalid(tr!("it lists no product", "il ne liste aucun produit", "no incluye ningún producto")));
    }
    Ok(file)
}

fn lower(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Letters and digits only: "Node.js" and "node js" both read "nodejs".
fn compact(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// "python 3.12" → "python", "node v20" → "node", "python3" → "python"; "7-zip"
/// stays (no version at the end) and so does "3.12" (nothing would be left).
fn strip_version(key: &str) -> &str {
    let without = key.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '*'));
    if without.len() == key.len() {
        return key;
    }
    let without = without.strip_suffix('v').filter(|t| t.is_empty() || t.ends_with([' ', '-', '@'])).unwrap_or(without);
    let name = without.trim_end_matches([' ', '-', '@', '_']);
    if name.is_empty() { key } else { name }
}

/// Levenshtein distance, on characters.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous + usize::from(ca != *cb);
            previous = row[j + 1];
            row[j + 1] = substitution.min(previous + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// A string, or a number written without quotes (`"cycle": 3.13`).
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    optional_text(deserializer)?.ok_or_else(|| serde::de::Error::custom("missing text"))
}

fn optional_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

/// "yes"/"no" as the contract writes them, or a boolean as endoflife.date does.
fn date_or_flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Bool(b) => Some(if b { "yes" } else { "no" }.to_owned()),
        _ => None,
    })
}

/// `true`, or a date (endoflife.date gives the day a cycle became LTS).
fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Bool(b) => b,
        serde_json::Value::String(s) => !matches!(s.trim().to_ascii_lowercase().as_str(), "" | "no" | "false"),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 21).unwrap()
    }

    fn index() -> Index {
        Index::new(parse(testutil::versions_json("2026-12-21").as_bytes()).unwrap())
    }

    #[test]
    fn finds_products_by_id_name_alias_and_common_names() {
        let index = index();
        for wanted in ["python", "Python", "  PYTHON ", "py", "cpython", "python3", "Python 3.12", "python3.13"] {
            assert_eq!(index.find(wanted).map(|p| p.id.as_str()), Some("python"), "{wanted}");
        }
        for wanted in ["nodejs", "Node.js", "node", "Node JS", "node 20", "node v22"] {
            assert_eq!(index.find(wanted).map(|p| p.id.as_str()), Some("nodejs"), "{wanted}");
        }
        assert_eq!(index.find("Postgres").map(|p| p.id.as_str()), Some("postgresql"));
        assert_eq!(index.find("pg").map(|p| p.id.as_str()), Some("postgresql"));
        assert_eq!(index.find("7-zip").map(|p| p.id.as_str()), Some("7-zip"));
        assert!(index.find("cobol").is_none());
        assert!(index.find("").is_none());
        assert!(index.find("3.12").is_none());
    }

    #[test]
    fn suggests_close_names_for_unknown_products() {
        let index = index();
        let names = |wanted: &str| index.suggest(wanted, 5).into_iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(names("pyton"), ["python"]);
        assert_eq!(names("postgre"), ["postgresql"]);
        assert!(names("zzzzzzzz").is_empty());
    }

    #[test]
    fn support_and_end_of_life_are_computed_for_today() {
        let index = index();
        let python = ProductVersions::of(index.find("python").unwrap(), today());
        let cycle = |name: &str| python.cycles.iter().find(|c| c.cycle == name).unwrap().clone();
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d);

        let current = cycle("3.13");
        assert_eq!(current.eol, Status::Ongoing { until: date(2029, 10, 31) });

        // Active support ended on 2026-10-01, before today; security fixes go on.
        assert_eq!(current.support, Status::Ended { on: date(2026, 10, 1) });
        // Ended today counts as ended.
        assert_eq!(cycle("3.9").eol, Status::Ended { on: date(2026, 12, 21) });
        // "yes": the phase is over; "no": it goes on, both fields alike.
        assert_eq!(cycle("2.7").eol, Status::Ended { on: None });
        assert_eq!(cycle("2.7").support, Status::Ended { on: None }, "no support without security fixes");
        assert_eq!(cycle("3.14").support, Status::Ongoing { until: None });
        assert_eq!(cycle("3.14").eol, Status::Ongoing { until: None });
        assert_eq!(cycle("3.15").eol, Status::Unknown);
        // Newest first, as published.
        assert_eq!(python.cycles.first().unwrap().cycle, "3.15");
    }

    #[test]
    fn reads_loose_values() {
        let file = parse(
            br#"{ "schema": 1, "products": [ { "id": "x", "name": "X",
                  "releases": [ { "cycle": 3.1, "latest": 3.10, "lts": "2024-01-01", "support": true, "eol": false } ] } ] }"#,
        )
        .unwrap();
        let release = &file.products[0].releases[0];
        assert_eq!((release.cycle.as_str(), release.latest.as_deref()), ("3.1", Some("3.1")));
        assert!(release.lts);
        assert_eq!((release.support.as_deref(), release.eol.as_deref()), (Some("yes"), Some("no")));
    }

    #[test]
    fn refuses_other_schemas_and_empty_files() {
        assert!(matches!(parse(br#"{ "schema": 2, "products": [] }"#), Err(Error::Schema { found: 2 })));
        assert!(matches!(parse(br#"{ "schema": 1, "products": [] }"#), Err(Error::Invalid { what: "versions", .. })));
        assert!(matches!(parse(br#"{ "products": [] }"#), Err(Error::Invalid { what: "versions", .. })));
    }

    #[test]
    fn edit_distance() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("python", "python"), 0);
    }
}
