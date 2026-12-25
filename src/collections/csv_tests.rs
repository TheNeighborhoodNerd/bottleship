#![allow(clippy::unwrap_used)]
use super::*;
use crate::access::Access;
use crate::collections::{CollectionId, RowId};

fn field(key: &str, label: &str, kind: FieldKind) -> Field {
    Field {
        key: key.into(),
        label: label.into(),
        kind,
        options: Vec::new(),
        required: false,
    }
}

fn table() -> Collection {
    Collection {
        id: CollectionId::new(1),
        slug: "t".into(),
        name: "T".into(),
        shape: None,
        currency: "$".into(),
        access: Access::Admins,
        editors: Access::Admins,
        version: 1,
        made_at: 0,
        fields: vec![
            field("name", "Name", FieldKind::Text),
            field("paid", "Paid", FieldKind::Money),
            field("done", "Done", FieldKind::YesNo),
        ],
    }
}

fn s(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_string()).collect()
}

#[test]
fn quotes_commas_line_breaks_and_a_bom_are_read() {
    let file = "\u{feff}Name,Paid\r\n\"Smith, J\",\"12.50\"\n\"say \"\"hi\"\"\",\"two\nlines\"\n\n";
    let rows = parse(file.as_bytes()).unwrap();
    assert_eq!(rows[0], s(&["Name", "Paid"]));
    assert_eq!(rows[1], s(&["Smith, J", "12.50"]));
    assert_eq!(rows[2], s(&["say \"hi\"", "two\nlines"]));
    assert_eq!(rows.len(), 3, "blank lines are skipped");
    // No final newline; an empty last cell.
    assert_eq!(
        parse(b"a,b\nc,").unwrap(),
        vec![s(&["a", "b"]), s(&["c", ""])]
    );
}

#[test]
fn bad_files_are_refused_not_guessed() {
    assert_eq!(parse(&[0xff, 0xfe, b'a']), Err(CsvRefused::NotText));
    assert_eq!(parse(b"a,\"b\nc"), Err(CsvRefused::BadQuote));
    let long = format!("a\n{}", "x".repeat(MAX_LONG_TEXT_CHARS + 1));
    assert_eq!(parse(long.as_bytes()), Err(CsvRefused::CellTooLong));
    let many = "a\n".repeat(MAX_ROWS + 5);
    assert_eq!(parse(many.as_bytes()), Err(CsvRefused::TooManyRows));
    assert_eq!(to_typed(&table(), &[]), Err(CsvRefused::Empty));
    assert_eq!(to_typed(&table(), &[s(&["Name"])]), Err(CsvRefused::Empty));
    assert_eq!(
        to_typed(&table(), &[s(&["Colour"]), s(&["red"])]),
        Err(CsvRefused::NoKnownColumn)
    );
}

#[test]
fn headings_match_labels_in_any_order_and_case_and_missing_ones_are_blank() {
    let cells = vec![
        s(&["PAID ", "name", "Colour"]),
        s(&["5", "Sam", "red"]),
        s(&["6"]),
    ];
    let typed = to_typed(&table(), &cells).unwrap();
    assert_eq!(
        typed[0],
        vec![
            ("name".to_string(), "Sam".to_string()),
            ("paid".to_string(), "5".to_string()),
            ("done".to_string(), String::new()),
        ]
    );
    assert_eq!(typed[1][0].1, "", "a short line has blanks");
    assert_eq!(typed[1][1].1, "6");
}

fn row(values: serde_json::Value) -> Row {
    Row {
        id: RowId::new(1),
        values: values.as_object().unwrap().clone(),
        changed_at: 0,
        changed_by: None,
    }
}

#[test]
fn a_table_is_written_out_and_formulas_are_made_safe() {
    let rows = vec![
        row(serde_json::json!({"name": "Smith, \"J\"", "paid": 1250, "done": true})),
        row(serde_json::json!({"name": "=HYPERLINK(\"http://x\")", "done": false})),
        row(serde_json::json!({"name": "-1+2", "paid": 5})),
    ];
    let out = write(&table(), &rows);
    let lines: Vec<&str> = out.split("\r\n").collect();
    assert_eq!(lines[0], "Name,Paid,Done");
    assert_eq!(lines[1], "\"Smith, \"\"J\"\"\",12.50,yes");
    assert_eq!(lines[2], "\"'=HYPERLINK(\"\"http://x\"\")\",,no");
    assert_eq!(lines[3], "'-1+2,0.05,");
    // What went out reads back as the same cells.
    let back = parse(out.as_bytes()).unwrap();
    assert_eq!(back[1], s(&["Smith, \"J\"", "12.50", "yes"]));
    // Reading our own file back removes the guard again.
    let typed = to_typed(&table(), &back).unwrap();
    assert_eq!(typed[1][0].1, "=HYPERLINK(\"http://x\")");
    assert_eq!(typed[2][0].1, "-1+2");
}

#[test]
fn a_cell_that_starts_with_a_carriage_return_is_guarded_too() {
    assert_eq!(guarded("\r=1+1"), "'\r'=1+1");
    assert_eq!(unguarded("'\r'=1+1"), "\r=1+1");
    // Files from before the parts were guarded too.
    assert_eq!(unguarded("'\r=1+1"), "\r=1+1");
    assert_eq!(guarded("plain"), "plain");
}

#[test]
fn a_part_that_becomes_a_cell_where_lists_have_semicolons_is_guarded() {
    for (text, out) in [
        ("x;=HYPERLINK(1);y", "x;'=HYPERLINK(1);y"),
        ("x; =1+1", "x; '=1+1"),
        ("x\n=cmd|' /C calc'!A0", "x\n'=cmd|' /C calc'!A0"),
        ("x\r\n\r\n@a", "x\r\n\r\n'@a"),
        ("a;b - c = d", "a;b - c = d"),
    ] {
        assert_eq!(guarded(text), out);
        assert_eq!(unguarded(out), text);
    }
}

#[test]
fn a_file_with_semicolons_is_read_with_its_decimal_commas() {
    let paid = |cell: &str| {
        let file = format!("\u{feff}Name;Paid;Done\r\n\"Smith; J\";{cell};yes\r\n");
        read(&table(), file.as_bytes()).unwrap()[0][1].1.clone()
    };
    assert_eq!(paid("12,50"), "12.50");
    assert_eq!(paid("1.234,56"), "1234.56");
    assert_eq!(paid("1\u{a0}234,56"), "1234.56");
    assert_eq!(paid("12.50"), "12.50");
    assert_eq!(paid("1,234.56"), "1,234.56");
    assert_eq!(paid("7"), "7");
    // 1.234 or 1234? Not guessed: the usual check refuses it.
    assert!(crate::collections::check_value(FieldKind::Money, &paid("1,234")).is_err());
    // Words keep their commas, and a comma file its thousands.
    let rows = read(&table(), b"Name;Paid\nSmith, J;5\n").unwrap();
    assert_eq!(rows[0][0].1, "Smith, J");
    let rows = read(&table(), b"Name,Paid\nSam,\"1,234\"\n").unwrap();
    assert_eq!(rows[0][1].1, "1,234");
}

#[test]
fn the_separator_is_told_from_the_first_line() {
    assert_eq!(parse(b"a;b\n1;2").unwrap()[1], s(&["1", "2"]));
    assert_eq!(parse(b"a,b\n1;2,3").unwrap()[1], s(&["1;2", "3"]));
    assert_eq!(parse(b"\"a;b;c\",d\n1,2").unwrap()[0], s(&["a;b;c", "d"]));
    // Excel's own first line.
    assert_eq!(parse(b"sep=;\r\na;b\r\n1;2").unwrap().len(), 2);
    assert_eq!(parse(b"Name\nSam").unwrap().len(), 2);
    // Our own download of a table whose only field has a `;` in its name.
    assert_eq!(parse(quoted("A;B").as_bytes()).unwrap()[0], s(&["A;B"]));
}

#[test]
fn a_quote_never_closed_is_found_wherever_it_is() {
    for bad in ["a,\"b\nc", "a\n\"", "a;\"b\n", "\"a", "a,b\n1,\"2\"\"\n"] {
        assert_eq!(parse(bad.as_bytes()), Err(CsvRefused::BadQuote), "{bad:?}");
    }
    assert!(parse(b"a,b\n1,\"2\"").is_ok());
    assert_eq!(parse(b"").unwrap(), Vec::<Vec<String>>::new());
}

#[test]
fn a_file_of_long_cells_is_read_once_not_again_for_every_letter() {
    let line = format!("{}\n", "x".repeat(MAX_LONG_TEXT_CHARS));
    let file = format!("Name\n{}", line.repeat(190));
    let began = std::time::Instant::now();
    assert_eq!(parse(file.as_bytes()).unwrap().len(), 191);
    assert!(began.elapsed() < std::time::Duration::from_secs(2));
}
