//! Puts the letters of a page back in reading order. A PDF only says where each letter goes:
//! words, lines, columns and tables have to be found again from the space between them.

/// A letter and its place, from the top left corner of the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    pub text: String,
    pub x: f64,
    /// Where it stands: the base line.
    pub y: f64,
    pub width: f64,
    pub size: f64,
    /// Read from left to right; not the notes written up along a margin.
    pub level: bool,
}

/// Letters that follow one another on a line, without a wide space.
#[derive(Debug, Clone)]
struct Piece {
    text: String,
    left: f64,
    right: f64,
    y: f64,
    size: f64,
    /// Its last letter is an exponent.
    raised: bool,
}

/// Pieces that stand on the same line, from left to right.
type Row = Vec<Piece>;

/// A space between words, for the size of the letters.
const WORD: f64 = 0.18;
/// A space too wide for a word: another cell of a table, another column.
const WIDE: f64 = 1.1;

pub fn text(letters: Vec<Letter>) -> String {
    let (level, turned): (Vec<_>, Vec<_>) = letters.into_iter().partition(|letter| letter.level);
    let rows = rows(pieces(&level));
    let mut out = Writer::default();
    write(&rows, &mut out);
    // What is written sideways comes last, letter after letter, as it was drawn.
    let turned: String = turned.iter().map(|letter| letter.text.as_str()).collect();
    if !turned.trim().is_empty() {
        out.text.push_str("\n\n");
        out.text.push_str(turned.trim());
    }
    out.text.trim().to_owned()
}

/// Follows the letters as they were drawn: most programs write a line from its start to its end.
fn pieces(letters: &[Letter]) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    for letter in letters {
        let blank = letter.text.trim().is_empty();
        let follows = pieces.last_mut().filter(|piece| {
            let size = piece.size.max(letter.size);
            let gap = letter.x - piece.right;
            (letter.y - piece.y).abs() < size * 0.45 && gap > -size * 0.6 && gap < size * WIDE
        });
        match follows {
            Some(piece) => {
                let gap = letter.x - piece.right;
                let apart = blank || gap > piece.size.min(letter.size) * WORD;
                if apart && !piece.text.ends_with(' ') {
                    piece.text.push(' ');
                }
                if !blank {
                    // 10²⁰ written 1020 would be another number.
                    let raised = letter.size < piece.size * 0.85 && piece.y - letter.y > piece.size * 0.2;
                    let digits = letter.text.starts_with(is_digit) && piece.text.ends_with(is_digit);
                    if raised && digits && !std::mem::replace(&mut piece.raised, true) {
                        piece.text.push('^');
                    } else if !raised {
                        piece.raised = false;
                    }
                    // The line of the largest letters: an exponent stands higher.
                    if letter.size > piece.size {
                        (piece.y, piece.size) = (letter.y, letter.size);
                    }
                    piece.text.push_str(&letter.text);
                    piece.right = piece.right.max(letter.x + letter.width);
                }
            }
            None if blank => {}
            None => pieces.push(Piece {
                text: letter.text.clone(),
                left: letter.x,
                right: letter.x + letter.width,
                y: letter.y,
                size: letter.size,
                raised: false,
            }),
        }
    }
    for piece in &mut pieces {
        piece.text = tidy(&piece.text);
    }
    pieces
}

fn is_digit(char: char) -> bool {
    char.is_ascii_digit()
}

/// Letters tied in one drawing are written apart, as people type them, and the dots that lead
/// from a line of a table of contents to its number take no more room than they are worth.
fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for char in text.chars() {
        match char {
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            '\u{ad}' | '\u{200b}' => {}
            '\u{a0}' => out.push(' '),
            '.' if out.ends_with("...") || out.ends_with(". . .") => {}
            ' ' if out.ends_with(' ') || out.ends_with(". . .") => {}
            _ => {
                if out.ends_with(". . .") {
                    out.push(' ');
                }
                out.push(char);
            }
        }
    }
    forwards(out.trim_end())
}

/// Arabic and Hebrew are drawn from right to left: found from left to right, their letters are
/// put back in the order they are read.
fn forwards(text: &str) -> String {
    if !text.chars().any(is_leftward) {
        return text.to_owned();
    }
    let letters: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < letters.len() {
        if !is_leftward(letters[at]) {
            out.push(letters[at]);
            at += 1;
            continue;
        }
        // The words that follow go with it, and what stands between them.
        let mut end = at + 1;
        for (index, letter) in letters.iter().enumerate().skip(at + 1) {
            if is_leftward(*letter) {
                end = index + 1;
            } else if letter.is_alphanumeric() {
                break;
            }
        }
        out.extend(letters[at..end].iter().rev());
        at = end;
    }
    out
}

fn is_leftward(char: char) -> bool {
    matches!(char, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

fn rows(mut pieces: Vec<Piece>) -> Vec<Row> {
    pieces.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut rows: Vec<Row> = Vec::new();
    for piece in pieces {
        match rows.last_mut() {
            Some(row) if (piece.y - row[0].y).abs() < piece.size.min(row[0].size) * 0.4 => row.push(piece),
            _ => rows.push(vec![piece]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.left.total_cmp(&b.left));
    }
    rows
}

/// Writes the rows one under the other, except where they are columns of prose: each one is
/// read to its end first.
fn write(rows: &[Row], out: &mut Writer) {
    let mut at = 0;
    while at < rows.len() {
        if let Some((count, gutter)) = columns(&rows[at..]) {
            let split = |left: bool| -> Vec<Row> {
                rows[at..at + count]
                    .iter()
                    .map(|row| row.iter().filter(|piece| (piece.left < gutter) == left).cloned().collect::<Row>())
                    .filter(|row| !row.is_empty())
                    .collect()
            };
            for side in [split(true), split(false)] {
                out.pause();
                write(&side, out);
            }
            out.pause();
            at += count;
        } else {
            out.row(&rows[at]);
            at += 1;
        }
    }
}

/// How many of the first rows make columns side by side, and where the space between the first
/// one and the others is.
fn columns(rows: &[Row]) -> Option<(usize, f64)> {
    let mut best = None;
    // The parts of the page's width that are written on, from left to right.
    let mut taken: Vec<(f64, f64)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        for piece in row {
            take(&mut taken, piece.left, piece.right);
        }
        if taken.len() < 2 {
            // One block over the whole width: nothing more to find below it. A first line alone
            // may be the start of a column whose neighbour stands a little lower.
            if index > 0 {
                break;
            }
            continue;
        }
        let gutters = taken.windows(2).map(|pair| (pair[0].1, pair[1].0));
        let size = row[0].size;
        for (start, end) in gutters.filter(|(start, end)| end - start > size * 0.8) {
            let gutter = (start + end) / 2.0;
            if is_prose(&rows[..=index], gutter) {
                best = Some((index + 1, gutter));
                break;
            }
        }
    }
    best
}

fn take(taken: &mut Vec<(f64, f64)>, left: f64, right: f64) {
    let mut merged = (left, right);
    taken.retain(|&(start, end)| {
        let apart = end < merged.0 || start > merged.1;
        if !apart {
            merged = (merged.0.min(start), merged.1.max(end));
        }
        apart
    });
    taken.push(merged);
    taken.sort_by(|a, b| a.0.total_cmp(&b.0));
}

/// Columns of prose have lines on both sides that fill them. The cells of a table are short, and
/// are read across.
fn is_prose(rows: &[Row], gutter: f64) -> bool {
    [true, false].into_iter().all(|left| {
        let side = rows.iter().map(|row| row.iter().filter(move |piece| (piece.left < gutter) == left));
        let mut lengths: Vec<usize> = side
            .map(|row| row.map(|piece| piece.text.chars().count()).max().unwrap_or(0))
            .filter(|&length| length > 0)
            .collect();
        lengths.sort_unstable();
        lengths.len() >= 4 && lengths[lengths.len() / 2] >= 25
    })
}

#[derive(Default)]
struct Writer {
    text: String,
    /// The last line written: its base line and the size of its letters.
    last: Option<(f64, f64)>,
    /// How many cells it had.
    cells: usize,
}

impl Writer {
    fn row(&mut self, row: &Row) {
        let Some(first) = row.first() else { return };
        let size = row.iter().map(|piece| piece.size).fold(0.0, f64::max);
        if let Some((y, before)) = self.last {
            // The rows of a table stay together, however much room they have.
            let far = if row.len() > 1 && row.len() == self.cells { 4.0 } else { 1.9 };
            let apart = (first.y - y).abs() > size.max(before) * far;
            self.text.push_str(if apart { "\n\n" } else { "\n" });
        }
        for (index, piece) in row.iter().enumerate() {
            if index > 0 {
                let gap = piece.left - row[index - 1].right;
                self.text.push_str(match gap {
                    _ if gap > size * WIDE => " | ",
                    _ if gap > size * WORD => " ",
                    _ => "",
                });
            }
            self.text.push_str(&piece.text);
        }
        self.last = Some((first.y, size));
        self.cells = row.len();
    }

    /// What follows stands elsewhere on the page.
    fn pause(&mut self) {
        if self.last.take().is_some() {
            self.text.push_str("\n\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words of 5-point letters, 10 points high, written from `x` at `y`.
    fn at(x: f64, y: f64, text: &str) -> Vec<Letter> {
        let letter = |(index, char): (usize, char)| Letter {
            text: char.to_string(),
            x: x + index as f64 * 5.0,
            y,
            width: 5.0,
            size: 10.0,
            level: true,
        };
        text.chars().enumerate().map(letter).collect()
    }

    #[test]
    fn columns_of_prose_are_read_one_after_the_other() {
        let mut letters = at(0.0, 20.0, "The title of the article, over the two columns that follow it, from side to side");
        for line in 0..6 {
            let y = 50.0 + f64::from(line) * 12.0;
            letters.extend(at(0.0, y, &format!("left line {line} which goes on and on")));
            letters.extend(at(220.0, y, &format!("right line {line} which goes on and on")));
        }
        let text = text(letters);
        assert!(text.find("left line 5").unwrap() < text.find("right line 0").unwrap(), "{text}");
        assert!(text.starts_with("The title"), "{text}");
    }

    #[test]
    fn cells_are_read_across_whatever_the_order_they_were_drawn_in() {
        let mut letters = Vec::new();
        for (x, words) in [(0.0, ["Item", "Rent", "Water"]), (200.0, ["Price", "740", "55"])] {
            for (line, word) in words.iter().enumerate() {
                letters.extend(at(x, 20.0 + line as f64 * 14.0, word));
            }
        }
        assert_eq!(text(letters), "Item | Price\nRent | 740\nWater | 55");
    }

    #[test]
    fn spaces_come_from_the_gaps() {
        let mut letters = at(0.0, 20.0, "two");
        letters.extend(at(19.0, 20.0, "words"));
        letters.extend(at(0.0, 60.0, "far below"));
        assert_eq!(text(letters), "two words\n\nfar below");
    }

    #[test]
    fn exponents_and_tied_letters_are_written_apart() {
        let mut letters = at(0.0, 20.0, "10");
        letters.push(Letter { text: "2".into(), x: 10.0, y: 16.0, width: 3.0, size: 6.0, level: true });
        letters.push(Letter { text: "0".into(), x: 13.0, y: 16.0, width: 3.0, size: 6.0, level: true });
        assert_eq!(text(letters), "10^20");
        assert_eq!(tidy("eﬃcace\u{a0}: ﬁn . . . . . . . 12"), "efficace : fin . . . 12");
        assert_eq!(forwards("a םולש b"), "a שלום b");
    }
}
