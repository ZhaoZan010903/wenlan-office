use super::*;

const MAX_CLIPBOARD_CELLS: usize = 100_000;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn range_paste_and_cut_are_single_undoable_transactions() -> io::Result<()> {
        let mut bytes = Vec::new();
        Spreadsheet::new(Worksheet::new(
            SheetId::from_u128(1).map_err(invalid)?,
            "工作表1",
            "xl/worksheets/sheet1.xml",
        ))
        .write(&mut bytes)?;
        let mut book = Book::read(&bytes, false)?;
        book.paste("4\t=A1*2\r\n\"两行\n文字\"\t尾")?;
        assert_eq!(book.sheet().cells[&(0, 1)].value, Scalar::Number(8.));
        book.select((1, 1), true, false);
        assert_eq!(parse_tsv(&book.tsv()?)?[1][0], "两行\n文字");
        book.clear_selection()?;
        assert!(book.sheet().cells.is_empty());
        assert!(book.undo(false));
        assert_eq!(book.sheet().cells.len(), 4);
        assert!(book.undo(false));
        assert!(book.sheet().cells.is_empty());
        Ok(())
    }
}

fn quote(value: String) -> String {
    if value.contains(['\t', '\r', '\n', '"']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

fn parse_tsv(text: &str) -> io::Result<Vec<Vec<String>>> {
    let mut chars = text.chars().peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut cells = 1;
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.next_if_eq(&'"').is_some() => field.push('"'),
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            '\t' | '\n' | '\r' if !quoted => {
                row.push(std::mem::take(&mut field));
                if ch != '\t' {
                    if ch == '\r' {
                        chars.next_if_eq(&'\n');
                    }
                    rows.push(std::mem::take(&mut row));
                    if chars.peek().is_none() {
                        return Ok(rows);
                    }
                }
                cells += 1;
                if cells > MAX_CLIPBOARD_CELLS {
                    return Err(invalid("一次最多粘贴 100 000 个单元格"));
                }
            }
            _ => field.push(ch),
        }
    }
    row.push(field);
    rows.push(row);
    Ok(rows)
}

impl Book {
    pub fn tsv(&self) -> io::Result<String> {
        self.selection_tsv(false)
    }
    pub fn selection_tsv(&self, values: bool) -> io::Result<String> {
        let a = self.area();
        if u64::from(a.bottom - a.top + 1) * u64::from(a.right - a.left + 1)
            > MAX_CLIPBOARD_CELLS as u64
        {
            return Err(invalid("一次最多复制 100 000 个单元格"));
        }
        Ok((a.top..=a.bottom)
            .map(|r| {
                (a.left..=a.right)
                    .map(|c| {
                        let sheet = self.sheet();
                        if self.data.calc.spill_owner(sheet.id, r, c).is_some() {
                            return quote(
                                wenlan_calc::GridRead::cell(
                                    self.data.calc.as_ref(),
                                    sheet.id,
                                    r,
                                    c,
                                )
                                .to_string(),
                            );
                        }
                        let cell = sheet.cells.get(&(r, c));
                        quote(if values {
                            cell.map(|v| v.value.to_string()).unwrap_or_default()
                        } else {
                            raw(cell)
                        })
                    })
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\r\n"))
    }

    pub fn clear_selection(&mut self) -> io::Result<bool> {
        let area = self.area();
        let keys: Vec<_> = self
            .sheet()
            .cells
            .range((area.top, 0)..=(area.bottom, u32::MAX))
            .filter(|((r, c), v)| {
                area.contains(*r, *c) && (v.formula.is_some() || v.value != Scalar::Blank)
            })
            .map(|(pos, _)| *pos)
            .collect();
        if keys.is_empty() {
            return Ok(false);
        }
        let mut changes = vec![];
        for pos in keys {
            let (c, k) = Self::prepare_cell(self.sheet(), pos, "", self.restricted)?;
            changes.push((pos, c, k));
        }
        self.record_cells(changes)
    }

    pub fn paste(&mut self, text: &str) -> io::Result<bool> {
        self.paste_cells(text, false)
    }
    pub fn paste_values(&mut self, text: &str) -> io::Result<bool> {
        self.paste_cells(text, true)
    }
    fn paste_cells(&mut self, text: &str, values: bool) -> io::Result<bool> {
        if text.is_empty() {
            return Ok(false);
        }
        let rows = parse_tsv(text)?;
        let area = self.area();
        let height = rows.len() as u32;
        let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u32;
        if width > MAX_COLUMNS - area.left || height > MAX_ROWS - area.top {
            return Err(invalid("粘贴范围超出工作表边界"));
        }
        let restricted = self.restricted;
        let mut changes = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                let literal;
                let text = if values && text.starts_with(['=', '\'']) {
                    literal = format!("'{text}");
                    &literal
                } else {
                    text
                };
                let pos = (area.top + r as u32, area.left + c as u32);
                let (cell, k) = Self::prepare_cell(self.sheet(), pos, text, restricted)?;
                changes.push((pos, cell, k));
            }
        }
        self.record_cells(changes)
    }
}
