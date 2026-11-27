use std::io::{self, Cursor, Read};
use wenlan_calc::{FormulaBook, GridRead, Rect, Scalar};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{Address, CellInput, Sheet, Workbook},
};
use wenlan_ooxml::csv::{self, Delimiter, Document, Encoding, Ending, Format, Limits, Record};
fn sheet(id: u128, name: &str) -> Sheet {
    Sheet::new(
        SheetId::from_u128(id).unwrap(),
        name,
        AxisRunId::from_u128(id + 10).unwrap(),
        AxisRunId::from_u128(id + 20).unwrap(),
    )
    .unwrap()
}
struct Bytewise<'a>(&'a [u8]);
impl Read for Bytewise<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = b.len().min(1);
        self.0.read(&mut b[..n])
    }
}
#[test]
fn encodings_delimiters_bom_and_embedded_crlf_roundtrip() {
    for enc in [
        Encoding::Utf8,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gbk,
        Encoding::Gb18030,
    ] {
        for delimiter in [Delimiter::Comma, Delimiter::Tab] {
            for bom in [false, true] {
                if bom && matches!(enc, Encoding::Gb18030 | Encoding::Gbk) {
                    continue;
                }
                let records = vec![
                    Record {
                        fields: vec!["001".into(), "中文\r\n\"逗,号\t\"".into(), "".into()],
                        ending: Ending::CrLf,
                    },
                    Record {
                        fields: vec!["".into()],
                        ending: Ending::Cr,
                    },
                    Record {
                        fields: vec![if enc == Encoding::Gbk {
                            "汉字".into()
                        } else {
                            "𠮷🍃".into()
                        }],
                        ending: Ending::Lf,
                    },
                    Record {
                        fields: vec!["末尾".into(), "".into()],
                        ending: Ending::None,
                    },
                ];
                let expected = Document {
                    records,
                    format: Format {
                        encoding: enc,
                        delimiter,
                        bom,
                    },
                };
                let mut raw = vec![];
                expected.write(&mut raw).unwrap();
                let actual =
                    Document::read(Bytewise(&raw), Some(enc), delimiter, Limits::default())
                        .unwrap();
                assert_eq!(expected, actual);
                let mut second = vec![];
                actual.write(&mut second).unwrap();
                assert_eq!(raw, second);
                if bom || matches!(enc, Encoding::Utf8 | Encoding::Gb18030) {
                    assert_eq!(
                        Document::read(Cursor::new(&raw), None, delimiter, Limits::default())
                            .unwrap(),
                        expected
                    );
                }
            }
        }
    }
}
#[test]
fn malformed_fields_encoding_and_budgets_are_diagnostics() {
    let read =
        |raw: &[u8], limits| Document::read(raw, Some(Encoding::Utf8), Delimiter::Comma, limits);
    for input in [
        b"a,\"open\r\n".as_slice(),
        b"\"x\"unexpected",
        b"raw\"quote",
        b"\xff",
    ] {
        assert!(read(input, Limits::default()).is_err());
    }
    assert!(
        read(
            b"a,b",
            Limits {
                max_columns: 1,
                ..Limits::default()
            }
        )
        .is_err()
    );
    assert!(
        read(
            b"abc",
            Limits {
                max_field_bytes: 2,
                ..Limits::default()
            }
        )
        .is_err()
    );
    assert!(
        read(
            b"r\ns",
            Limits {
                max_rows: 1,
                ..Limits::default()
            }
        )
        .is_err()
    );
    assert!(
        read(
            b"a,b",
            Limits {
                max_bytes: 2,
                ..Limits::default()
            }
        )
        .is_err()
    );
    let invalid = Document {
        format: Format {
            encoding: Encoding::Gbk,
            ..Default::default()
        },
        records: vec![Record {
            fields: vec!["🍃".into()],
            ending: Ending::None,
        }],
    };
    assert!(invalid.write(io::sink()).is_err());
    let big = format!("\"{}\"\"𠮷\",tail,\r\n", "甲".repeat(8190));
    assert_eq!(
        read(big.as_bytes(), Limits::default()).unwrap().records[0].fields[0],
        format!("{}\"𠮷", "甲".repeat(8190))
    );
}
#[test]
fn automatic_dialect_and_utf16_endianness_observe_quotes_and_encoding_boundaries() {
    let records = vec![
        Record {
            fields: vec!["标题".into(), "备注".into(), "序号".into()],
            ending: Ending::CrLf,
        },
        Record {
            fields: vec![
                format!("{}𠮷", "中".repeat(3000)),
                "\t,\r\n引号\"与\",,,".into(),
                "001".into(),
            ],
            ending: Ending::CrLf,
        },
    ];
    for enc in [
        Encoding::Utf8,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gb18030,
    ] {
        for delimiter in [Delimiter::Comma, Delimiter::Tab] {
            let expected = Document {
                format: Format {
                    encoding: enc,
                    bom: false,
                    delimiter,
                },
                records: records.clone(),
            };
            let mut b = Vec::new();
            expected.write(&mut b).unwrap();
            let actual = Document::read_auto(Bytewise(&b), None, Limits::default()).unwrap();
            assert_eq!(actual, expected);
        }
    }
    // The bounded sample cuts a UTF-8 character in the middle of its four bytes.
    let content = format!("x\ty\n\"{}🍃\"\tz", "a".repeat(65529));
    assert_eq!(
        Document::read_auto(content.as_bytes(), None, Limits::default())
            .unwrap()
            .format
            .delimiter,
        Delimiter::Tab
    );
    // An explicit UTF-8 decoder and comma dialect win over unmarked UTF-16/TSV heuristics.
    let raw = b"A\0\t\0B\0";
    let forced = Document::read(
        raw.as_slice(),
        Some(Encoding::Utf8),
        Delimiter::Comma,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(forced.records[0].fields, ["A\0\t\0B\0"]);
    assert_eq!(forced.format.encoding, Encoding::Utf8);
    let automatic = Document::read_auto(raw.as_slice(), None, Limits::default()).unwrap();
    assert_eq!(automatic.records[0].fields, ["A", "B"]);
    assert_eq!(automatic.format.encoding, Encoding::Utf16Le);
}
#[test]
fn sheet_export_budget_counts_actual_bom_quotes_terminator_and_encoded_fields() {
    let mut tab = sheet(25, "限额");
    let id = tab.id;
    for (row, col, s) in [(0, 0, "a,\""), (0, 1, ""), (1, 0, "中"), (1, 1, "尾")] {
        tab.set(
            Address::new(row, col).unwrap(),
            Some(CellInput::Text(s.into())),
        )
        .unwrap();
    }
    let mut calc = FormulaBook::from_model(&Workbook::new(tab)).unwrap();
    let area = Rect::new(0, 0, 1, 1).unwrap();
    for enc in [
        Encoding::Utf8,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Gb18030,
    ] {
        let format = Format {
            encoding: enc,
            delimiter: Delimiter::Comma,
            bom: enc != Encoding::Gb18030,
        };
        let mut complete = Vec::new();
        csv::export_sheet(
            &mut calc,
            id,
            area,
            format,
            Limits::default(),
            &mut complete,
        )
        .unwrap();
        let exact = Limits {
            max_bytes: complete.len() as u64,
            max_field_bytes: 3,
            ..Limits::default()
        };
        let mut copy = Vec::new();
        csv::export_sheet(&mut calc, id, area, format, exact, &mut copy).unwrap();
        assert_eq!(copy, complete);
        let mut limited = Vec::new();
        assert!(
            csv::export_sheet(
                &mut calc,
                id,
                area,
                format,
                Limits {
                    max_bytes: exact.max_bytes - 1,
                    ..exact
                },
                &mut limited
            )
            .is_err()
        );
        assert!((limited.len() as u64) < exact.max_bytes);
        assert!(
            csv::export_sheet(
                &mut calc,
                id,
                area,
                format,
                Limits {
                    max_field_bytes: 2,
                    ..exact
                },
                io::sink()
            )
            .is_err()
        );
    }
}
#[test]
fn export_requires_an_explicit_sheet_and_writes_computed_values() {
    let input = sheet(1, "数据");
    let mut summary = sheet(2, "汇总");
    let mut model = Workbook::new(input);
    model.sheets[0]
        .set(Address::new(0, 0).unwrap(), Some(CellInput::Number(8.)))
        .unwrap();
    summary
        .set(
            Address::new(0, 0).unwrap(),
            Some(CellInput::Formula("='数据'!A1*2".into())),
        )
        .unwrap();
    summary
        .set(
            Address::new(0, 1).unwrap(),
            Some(CellInput::Text("001".into())),
        )
        .unwrap();
    let id = summary.id;
    model.sheets.push(summary);
    let mut calc = FormulaBook::from_excel_model(&model).unwrap();
    let mut out = vec![];
    csv::export_sheet(
        &mut calc,
        id,
        Rect::new(0, 0, 0, 1).unwrap(),
        Format::default(),
        Limits::default(),
        &mut out,
    )
    .unwrap();
    assert_eq!(out, b"16,001");
    assert!(
        csv::export_sheet(
            &mut calc,
            SheetId::from_u128(99).unwrap(),
            Rect::new(0, 0, 0, 0).unwrap(),
            Format::default(),
            Limits::default(),
            io::sink()
        )
        .is_err()
    );
}
#[test]
fn excel_numeric_count_criteria_distinguish_absent_numeric_zero_and_text_zero() {
    let mut tab = sheet(1, "条件");
    let id = tab.id;
    for (row, value) in [
        (1, CellInput::Number(0.)),
        (2, CellInput::Text("0".into())),
        (3, CellInput::Formula("=\"\"".into())),
        (4, CellInput::Number(-1.)),
        (5, CellInput::Number(1.)),
        (6, CellInput::Text("text".into())),
    ] {
        tab.set(Address::new(row, 0).unwrap(), Some(value)).unwrap();
    }
    // Excel 16.0 single-cell observations, ordered blank, 0, text "0", ="", -1, 1, text.
    let cases = [
        ("0", [0, 1, 1, 0, 0, 0, 0]),
        ("\"=0\"", [0, 1, 1, 0, 0, 0, 0]),
        ("\"<>0\"", [1, 0, 1, 1, 1, 1, 1]),
        ("\">=0\"", [0, 1, 0, 0, 0, 1, 0]),
        ("\"<=0\"", [0, 1, 0, 0, 1, 0, 0]),
        ("\">0\"", [0, 0, 0, 0, 0, 1, 0]),
        ("\"<0\"", [0, 0, 0, 0, 1, 0, 0]),
        ("\"\"", [1, 0, 0, 1, 0, 0, 0]),
        ("$X$1", [0, 1, 1, 0, 0, 0, 0]),
    ];
    let mut expectations = vec![];
    for (f, fun) in ["COUNTIF", "COUNTIFS"].iter().enumerate() {
        for (k, (crit, numbers)) in cases.iter().enumerate() {
            let col = (1 + k + f * cases.len()) as u32;
            for (i, count) in numbers.iter().enumerate() {
                tab.set(
                    Address::new(i as u32, col).unwrap(),
                    Some(CellInput::Formula(format!("={fun}(A{},{crit})", i + 1))),
                )
                .unwrap();
                expectations.push((i as u32, col, *count));
            }
        }
    }
    let model = Workbook::new(tab);
    let mut excel = FormulaBook::from_excel_model(&model).unwrap();
    excel.recalculate();
    for (r, c, n) in expectations {
        assert_eq!(
            excel.cell(id, r, c),
            Scalar::Number(f64::from(n)),
            "row {r} column {c}"
        )
    }
    let mut native = FormulaBook::from_model(&model).unwrap();
    native.recalculate();
    for c in [1, 1 + cases.len() as u32] {
        assert_eq!(native.cell(id, 0, c), Scalar::Number(1.));
        assert_eq!(native.cell(id, 2, c), Scalar::Number(0.))
    }
}
