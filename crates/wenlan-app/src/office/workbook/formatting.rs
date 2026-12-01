use super::*;
use wenlan_calc::style::{Border, CellStyle, Side};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edges {
    Outline,
    All,
    Bottom,
    DoubleBottom,
    None,
}
impl Edges {
    pub(super) fn apply(self, style: &mut CellStyle, area: Area, (r, c): Pos) {
        if self == Self::None {
            style.borders = None;
            style.border_colors = None;
            return;
        }
        let edges = style.borders.get_or_insert_with(Default::default);
        for (side, boundary) in [
            (Side::Top, r == area.top),
            (Side::Bottom, r == area.bottom),
            (Side::Left, c == area.left),
            (Side::Right, c == area.right),
        ] {
            let line = match self {
                Self::All => Border::Thin,
                Self::Outline if boundary => Border::Thin,
                Self::Bottom if side == Side::Bottom && boundary => Border::Thin,
                Self::DoubleBottom if side == Side::Bottom && boundary => Border::Double,
                _ => continue,
            };
            edges.insert(side, line);
        }
    }
}
impl Book {
    pub(super) fn style_index(s: &Worksheet, p: Pos) -> usize {
        s.cells
            .get(&p)
            .map(|c| c.style)
            .filter(|&i| i != 0)
            .or_else(|| s.rows.get(&p.0).and_then(|r| r.style))
            .or_else(|| {
                s.columns
                    .iter()
                    .find(|c| c.first <= p.1 && c.last >= p.1)
                    .and_then(|c| c.style)
            })
            .unwrap_or(0)
    }
    pub(super) fn focus_style_index(&self) -> usize {
        Self::style_index(self.sheet(), self.focus)
    }
    pub fn focus_style(&self) -> &Xf {
        &self.data.book.styles[self.focus_style_index()]
    }
    pub fn theme_slots(&self) -> [[u8; 3]; 10] {
        self.theme_slots
    }
    pub(in crate::office) fn cancel_painter(&mut self) {
        self.painter = None;
    }
    pub(super) fn paint_selection(&mut self, index: usize) -> io::Result<bool> {
        let a = self.area();
        if u64::from(a.right - a.left + 1) * u64::from(a.bottom - a.top + 1) > 100_000 {
            return Err(invalid("格式刷选区超出十万个单元格"));
        }
        self.change_layout(Some(a), |data, i| {
            let s = &mut data.book.sheets[i];
            for r in a.top..=a.bottom {
                for c in a.left..=a.right {
                    s.cells
                        .entry((r, c))
                        .or_insert_with(|| Cell::new(Scalar::Blank))
                        .style = index;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_wrap_indent_vertical_font_and_grouped_decimal_survive_save_and_undo() -> io::Result<()>
    {
        let mut sh = Worksheet::new(
            SheetId::from_u128(10).unwrap(),
            "预算",
            "xl/worksheets/sheet1.xml",
        );
        sh.set("A1", Cell::new(Scalar::Number(12345.6)))?;
        let mut bytes = vec![];
        Spreadsheet::new(sh).write(&mut bytes)?;
        let mut b = Book::read(&bytes, false)?;
        for c in [
            SheetCmd::Italic,
            SheetCmd::Underline,
            SheetCmd::Strike,
            SheetCmd::Wrap,
            SheetCmd::Vertical(Vertical::Top),
            SheetCmd::Indent(true),
            SheetCmd::Font("宋体"),
            SheetCmd::Size(14),
            SheetCmd::Number(NumberFormat::GroupedDecimal),
            SheetCmd::MoreDecimal,
        ] {
            b.command(c)?;
        }
        b.event(SheetEvent::Select((1, 1), true))?;
        b.command(SheetCmd::Edges(Edges::Outline))?;
        b.command(SheetCmd::Edges(Edges::DoubleBottom))?;
        b.command(SheetCmd::Edges(Edges::None))?;
        assert!(b.undo(false));
        let mut b = Book::read(&b.bytes(&bytes)?, false)?;
        let xf = b.focus_style();
        assert_eq!(xf.style.font.as_deref(), Some("宋体"));
        assert_eq!(
            (
                xf.style.size,
                xf.style.italic,
                xf.style.strike,
                xf.style.wrap_text
            ),
            (Some(14.), Some(true), Some(true), Some(true))
        );
        assert_eq!(xf.style.vertical, Some(Vertical::Top));
        assert_eq!(xf.style.indent, Some(1));
        assert_eq!(
            super::super::super::sheets::formatted(&b.sheet().cells[&(0, 0)], Some(xf), false).text,
            "12,345.600"
        );
        b.event(SheetEvent::Select((1, 1), false))?;
        assert_eq!(
            b.focus_style().style.borders.as_ref().unwrap()[&Side::Bottom],
            Border::Double
        );
        assert!(
            !b.focus_style()
                .style
                .borders
                .as_ref()
                .unwrap()
                .contains_key(&Side::Left)
        );
        Ok(())
    }
    #[test]
    fn painter_copies_only_style_once_or_continuously_and_undo_restores_target() -> io::Result<()> {
        let mut bytes = vec![];
        Spreadsheet::new(Worksheet::new(
            SheetId::from_u128(9).unwrap(),
            "工作表",
            "xl/worksheets/sheet1.xml",
        ))
        .write(&mut bytes)?;
        let mut b = Book::read(&bytes, false)?;
        b.write("原值")?;
        b.command(SheetCmd::Bold)?;
        b.command(SheetCmd::Painter)?;
        b.event(SheetEvent::Select((0, 1), false))?;
        assert!(b.active_command(SheetCmd::Bold));
        assert_eq!(b.value(), "");
        assert!(!b.active_command(SheetCmd::Painter));
        assert!(b.undo(false));
        assert!(!b.active_command(SheetCmd::Bold));
        b.event(SheetEvent::Select((0, 0), false))?;
        b.command(SheetCmd::Painter)?;
        b.command(SheetCmd::Painter)?;
        for p in [(1, 1), (2, 2)] {
            b.event(SheetEvent::Select(p, false))?;
            assert!(b.active_command(SheetCmd::Bold));
        }
        b.cancel_painter();
        b.event(SheetEvent::Select((4, 4), false))?;
        assert!(!b.active_command(SheetCmd::Bold));
        let rev = b.past.len();
        b.command(SheetCmd::Spotlight)?;
        assert!(b.active_command(SheetCmd::Spotlight));
        assert_eq!(b.past.len(), rev);
        Ok(())
    }
}
