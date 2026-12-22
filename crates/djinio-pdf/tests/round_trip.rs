//! What is written is read again: both halves of the crate, on the fonts of this computer.

use djinio_pdf::{Error, is_pdf, picture, read, write};

fn page(markdown: &str) -> String {
    let pages = read(write(markdown, "Test").unwrap()).unwrap();
    assert!(pages.iter().all(|page| !page.scanned));
    pages.into_iter().map(|page| page.text).collect::<Vec<_>>().join("\n=====\n")
}

#[test]
fn words_lists_and_tables_come_back() {
    let text = page(
        "# Lease\n\nMade in **Lyon**, on [the site](https://example.org).\n\n1. Keys\n2. Deposit\n\n\
         | Item | Amount |\n|---|--:|\n| Rent | 740 |\n| Water and heating | 55 |\n",
    );
    for expected in ["Lease", "Made in Lyon, on the site.", "1. Keys", "2. Deposit", "Item | Amount", "Water and heating | 55"] {
        assert!(text.contains(expected), "{expected:?} in {text}");
    }
}

#[test]
fn accents_are_kept() {
    assert!(page("Où est passé l'été ? À Noël, garçon : « déjà »…").contains("Où est passé l'été ? À Noël, garçon : « déjà »"));
}

#[test]
fn a_long_text_takes_several_numbered_pages() {
    let long = "A paragraph that fills a line of the page, and then a little more of the next one, to be long enough.\n\n";
    let text = page(&long.repeat(60));
    assert!(text.contains("=====") && text.contains("1 / "), "{text}");
    // The names of the columns come again on each page.
    let rows: String = (0..90).map(|n| format!("| {n} | thing |\n")).collect();
    let text = page(&format!("| Number | Object |\n|---|---|\n{rows}"));
    assert!(text.matches("Number | Object").count() >= 2, "{text}");
    assert!(text.contains("89 | thing"));
}

#[test]
fn a_page_can_be_seen() {
    let pdf = write("# Hello", "Test").unwrap();
    let seen = picture(pdf.clone(), 0, 800).unwrap();
    assert!(seen.png.starts_with(b"\x89PNG") && seen.height == 800 && seen.width < 800, "{}×{}", seen.width, seen.height);
    assert!(picture(pdf, 1, 800).is_err(), "there is no second page");
}

#[test]
fn what_is_not_a_document_is_an_error() {
    for bytes in [&b""[..], b"hello", b"%PDF-1.7\nnothing more", b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>"] {
        assert_eq!(read(bytes.to_vec()).unwrap_err(), Error::Unreadable, "{:?}", String::from_utf8_lossy(bytes));
    }
    let whole = write("# Hello\n\nWorld", "Test").unwrap();
    // Cut anywhere: an error or what is left of it, never a crash.
    for part in 1..12 {
        let _ = read(whole[..whole.len() * part / 12].to_vec());
    }
    assert!(is_pdf(&whole) && !is_pdf(b"PK\x03\x04"));
}

#[test]
fn an_empty_document_is_a_blank_page() {
    assert_eq!(page("").trim(), "");
    assert!(page("| a |\n|---|\n").contains('a'));
    page("- \n- \n\n> \n\n```\n```\n\n# \n");
}
