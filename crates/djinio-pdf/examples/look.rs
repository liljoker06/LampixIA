//! `cargo run --example look -- file.pdf [page]`: the text of a document, or a page as a picture.

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a PDF");
    let bytes = std::fs::read(&path).expect("a file");
    if let Some(page) = args.next().and_then(|page| page.parse::<usize>().ok()) {
        let picture = djinio_pdf::picture(bytes, page - 1, 1_568).expect("a page");
        std::fs::write("page.png", &picture.png).expect("page.png written");
        println!("page.png: {}×{}, {} bytes", picture.width, picture.height, picture.png.len());
        return;
    }
    let started = std::time::Instant::now();
    let pages = djinio_pdf::read(bytes).expect("a readable PDF");
    eprintln!("{} pages, {:?}", pages.len(), started.elapsed());
    for (index, page) in pages.iter().enumerate() {
        println!("=== page {}{}\n{}\n", index + 1, if page.scanned { " (scanned)" } else { "" }, page.text);
    }
}
