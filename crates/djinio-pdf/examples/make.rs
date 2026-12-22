//! `cargo run --example make -- file.md file.pdf`: a PDF from Markdown.

fn main() {
    let mut args = std::env::args().skip(1);
    let markdown = std::fs::read_to_string(args.next().expect("a Markdown file")).expect("a file");
    let started = std::time::Instant::now();
    let pdf = djinio_pdf::write(&markdown, "Document").expect("a PDF");
    println!("{} bytes, {:?}", pdf.len(), started.elapsed());
    std::fs::write(args.next().expect("where to write it"), pdf).expect("written");
}
