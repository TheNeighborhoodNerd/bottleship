//! Spreadsheets for tables (#523 task 3): a table as CSV, and rows from a
//! CSV. Both are plain text; nothing in a file is ever run. On the way out a
//! text value that a spreadsheet program would take for a formula is made
//! safe; on the way in every value goes through the same check as a typed one.

use serde_json::Value;

use super::{Collection, Field, FieldKind, MAX_LONG_TEXT_CHARS, MAX_ROWS, Row, key_from};

/// What a download is served as, and its file name.
pub const CONTENT_TYPE_CSV: &str = "text/csv; charset=utf-8";

pub fn disposition(slug: &str) -> String {
    format!("attachment; filename=\"{slug}.csv\"")
}

/// `base?c=slug`.
pub fn address(base: &str, slug: &str) -> String {
    format!("{base}?c={slug}")
}

/// The table's settings page with a notice and the spreadsheet section open.
pub fn settings_address(base: &str, id: i64, notice: &str) -> String {
    format!("{base}?id={id}&notice={notice}#sheet-heading")
}

/// Biggest file read.
pub const MAX_BYTES: usize = 1_000_000;

/// Why a file wasn't read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvRefused {
    /// Not text (or not UTF-8).
    NotText,
    /// A quote was opened and never closed.
    BadQuote,
    /// A cell longer than the longest long text.
    CellTooLong,
    /// More rows than a table holds.
    TooManyRows,
    /// Nothing there, or only the headings.
    Empty,
    /// No heading matches a field of this table.
    NoKnownColumn,
}

/// Why a row of the file was refused (the file's line, from 2, as a
/// spreadsheet numbers it) and which field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowRefused {
    pub line: usize,
    pub label: String,
    pub refused: super::ValueRefused,
}

impl CsvRefused {
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotText => "not_text",
            Self::BadQuote => "bad_quote",
            Self::CellTooLong => "cell_long",
            Self::TooManyRows => "too_many",
            Self::Empty => "empty",
            Self::NoKnownColumn => "no_column",
        }
    }
}

/// The word that carries a refused value through the address.
pub const fn why_code(refused: super::ValueRefused) -> &'static str {
    use super::ValueRefused as V;
    match refused {
        V::TextTooLong => "long",
        V::NotANumber => "number",
        V::NotMoney => "money",
        V::NotADate => "date",
        V::NotALink => "link",
        V::NotAChoice => "choice",
        V::Required => "required",
    }
}

pub fn why_from_code(code: &str) -> Option<super::ValueRefused> {
    use super::ValueRefused as V;
    [
        V::TextTooLong,
        V::NotANumber,
        V::NotMoney,
        V::NotADate,
        V::NotALink,
        V::NotAChoice,
        V::Required,
    ]
    .into_iter()
    .find(|refused| why_code(*refused) == code)
}

/// What stands between the cells, and the text after a spreadsheet's own
/// `sep=;` line, if it starts with one. Where the decimal sign is a comma,
/// spreadsheets put `;` between the cells, so a first line with more `;` than
/// `,` (outside quotes) is such a file.
fn separator(text: &str) -> (u8, &str) {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    match first.trim_end_matches('\r') {
        "sep=;" => return (b';', rest),
        "sep=," => return (b',', rest),
        _ => {}
    }
    let (mut quoted, mut commas, mut semicolons) = (false, 0_usize, 0_usize);
    for letter in first.chars() {
        match letter {
            '"' => quoted = !quoted,
            ',' if !quoted => commas += 1,
            ';' if !quoted => semicolons += 1,
            _ => {}
        }
    }
    (if semicolons > commas { b';' } else { b',' }, text)
}

fn as_text(bytes: &[u8]) -> Result<&str, CsvRefused> {
    let text = std::str::from_utf8(bytes).map_err(|_| CsvRefused::NotText)?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// A last line of our own, after the file's. The reader takes a quote that
/// is never closed as running to the end; then this line is inside a cell.
const END: &str = "\u{1}";

/// The cells of a CSV file, with `,` or `;` between them. Quotes, doubled
/// quotes, line breaks inside quotes, a leading byte-order mark and CRLF or
/// LF are understood; blank lines are left out.
pub fn parse(bytes: &[u8]) -> Result<Vec<Vec<String>>, CsvRefused> {
    let (separator, text) = separator(as_text(bytes)?);
    let with_end = [text, "\n", END].concat();
    let mut reader = ::csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(separator)
        .from_reader(with_end.as_bytes());
    let mut rows: Vec<Vec<String>> = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|_| CsvRefused::NotText)?;
        if record.len() == 1 && record.get(0) == Some("") {
            continue;
        }
        if record
            .iter()
            .any(|cell| cell.chars().count() > MAX_LONG_TEXT_CHARS)
        {
            return Err(CsvRefused::CellTooLong);
        }
        rows.push(record.iter().map(str::to_string).collect());
        // The headings, the most rows, and our own last line.
        if rows.len() > MAX_ROWS + 2 {
            return Err(CsvRefused::TooManyRows);
        }
    }
    let end = rows.pop();
    if end.is_none_or(|last| last != [END]) {
        return Err(CsvRefused::BadQuote);
    }
    if rows.len() > MAX_ROWS + 1 {
        return Err(CsvRefused::TooManyRows);
    }
    Ok(rows)
}

/// A number from a file with `;` between its cells, where a comma is most
/// likely the decimal sign: `1.234,56` becomes `1234.56`. One that isn't
/// written that way is left for the usual check; `1,234` becomes `1.234`,
/// which that check refuses, as it could mean two things.
fn with_decimal_point(text: &str) -> String {
    match text.split_once(',') {
        Some((whole, part)) if !part.contains([',', '.']) => {
            let whole = whole.replace(['.', ' ', '\u{a0}', '\u{202f}'], "");
            [whole.as_str(), ".", part].concat()
        }
        _ => text.to_string(),
    }
}

/// A file's rows as typed values for each field of the table ([`to_typed`]).
pub fn read(
    collection: &Collection,
    bytes: &[u8],
) -> Result<Vec<Vec<(String, String)>>, CsvRefused> {
    let mut rows = to_typed(collection, &parse(bytes)?)?;
    if separator(as_text(bytes)?).0 == b';' {
        for row in &mut rows {
            for (field, (_, text)) in collection.fields.iter().zip(row) {
                if matches!(field.kind, FieldKind::Number | FieldKind::Money) {
                    *text = with_decimal_point(text);
                }
            }
        }
    }
    Ok(rows)
}

/// For each field, which column of the file holds it (headings match a
/// field's label ignoring case and spacing). `None`: the file has none.
pub fn columns(collection: &Collection, heading: &[String]) -> Vec<Option<usize>> {
    collection
        .fields
        .iter()
        .map(|field| {
            heading
                .iter()
                .position(|cell| key_from(cell.trim()) == key_from(&field.label))
        })
        .collect()
}

/// The file's rows as typed values for each field, ready for the same check
/// as a typed form. The first row is the headings.
pub fn to_typed(
    collection: &Collection,
    cells: &[Vec<String>],
) -> Result<Vec<Vec<(String, String)>>, CsvRefused> {
    let Some((heading, rest)) = cells.split_first() else {
        return Err(CsvRefused::Empty);
    };
    if rest.is_empty() {
        return Err(CsvRefused::Empty);
    }
    let found = columns(collection, heading);
    if found.iter().all(Option::is_none) {
        return Err(CsvRefused::NoKnownColumn);
    }
    Ok(rest
        .iter()
        .map(|line| {
            collection
                .fields
                .iter()
                .zip(&found)
                .map(|(field, column)| {
                    let text = column
                        .and_then(|column| line.get(column))
                        .map(|text| unguarded(text))
                        .unwrap_or_default();
                    (field.key.clone(), text)
                })
                .collect()
        })
        .collect())
}

/// What a spreadsheet program reads as a formula when a cell starts with it
/// (tab and carriage return too: OWASP's list).
const FORMULA_STARTS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

/// The same inside a text, after what may start a new cell.
const FORMULA_SIGNS: [char; 4] = ['=', '+', '-', '@'];

/// Whether a spreadsheet program may take what follows `letter` for the start
/// of a cell. Where the list separator is `;`, a program cuts our file at the
/// `;` in a text too, quotes or not, and then at its line breaks.
fn starts_cell(letter: char) -> bool {
    matches!(letter, ';' | '\t' | '\n' | '\r')
}

/// A text a spreadsheet program could take for a formula gets a `'` in
/// front, so opening the file never runs anything; so does each part of it
/// that could become a cell of its own.
pub(crate) fn guarded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    if text.starts_with(FORMULA_STARTS) {
        out.push('\'');
    }
    let mut new_cell = false;
    for letter in text.chars() {
        if new_cell && FORMULA_SIGNS.contains(&letter) {
            out.push('\'');
        }
        new_cell = starts_cell(letter) || (new_cell && letter == ' ');
        out.push(letter);
    }
    out
}

/// Undoes [`guarded`] on a file this program wrote.
fn unguarded(text: &str) -> String {
    let text = match text.strip_prefix('\'') {
        Some(rest) if rest.starts_with(FORMULA_STARTS) => rest,
        _ => text,
    };
    let mut out = String::with_capacity(text.len());
    let mut new_cell = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if new_cell
            && letter == '\''
            && letters
                .peek()
                .is_some_and(|next| FORMULA_SIGNS.contains(next))
        {
            new_cell = false;
            continue;
        }
        new_cell = starts_cell(letter) || (new_cell && letter == ' ');
        out.push(letter);
    }
    out
}

fn cell_text(collection: &Collection, field: &Field, row: &Row) -> String {
    match (field.kind, row.values.get(&field.key)) {
        (_, None | Some(Value::Null)) => String::new(),
        (FieldKind::Money, Some(Value::Number(number))) => number
            .as_i64()
            .map(|cents| format!("{}.{:02}", cents / 100, cents % 100))
            .unwrap_or_default(),
        (FieldKind::YesNo, Some(Value::Bool(yes))) => if *yes { "yes" } else { "no" }.to_string(),
        (FieldKind::Number, Some(Value::String(text)))
        | (FieldKind::Date, Some(Value::String(text))) => text.clone(),
        (kind, Some(value)) => {
            let _ = collection;
            guarded(&super::value_words(kind, value, ""))
        }
    }
}

pub(crate) fn quoted(text: &str) -> String {
    if text.contains([',', ';', '"', '\n', '\r']) {
        ["\"", &text.replace('"', "\"\""), "\""].concat()
    } else {
        text.to_string()
    }
}

/// The table as CSV: a heading line of the field labels, then each row in
/// the table's order. Money as `12.50` and yes/no as `yes`/`no`.
pub fn write(collection: &Collection, rows: &[Row]) -> String {
    let mut out = String::new();
    let heading: Vec<String> = collection
        .fields
        .iter()
        .map(|field| quoted(&guarded(&field.label)))
        .collect();
    out.push_str(&heading.join(","));
    out.push_str("\r\n");
    for row in rows {
        let line: Vec<String> = collection
            .fields
            .iter()
            .map(|field| quoted(&cell_text(collection, field, row)))
            .collect();
        out.push_str(&line.join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
#[path = "csv_tests.rs"]
mod tests;
