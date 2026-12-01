//! Versioned binary payloads for sheet_ranges and sheet_objects. Stable IDs keep their model byte order.
use super::{BoundRect, Compare, Condition, Rule, SourceBinding};
use crate::{
    Rect,
    chart::{Chart, Kind},
    pivot::{Layout, Member, Pivot, Slicer, Summary},
    print::{Margins, Order, Paper, PrintBinding, PrintSetup, Scale},
    sort::Filter,
};
use std::collections::BTreeMap;
use wenlan_model::{
    ModelError,
    id::{AxisRunId, SheetId},
    sheet::{ColId, RowId},
};
type Result<T> = std::result::Result<T, ModelError>;
fn bad() -> ModelError {
    ModelError::new("invalid or unsupported worksheet feature payload")
}
trait Wire: Sized {
    fn put(&self, w: &mut Vec<u8>) -> Result<()>;
    fn get(r: &mut &[u8]) -> Result<Self>;
}
fn take<'a>(r: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (x, y) = r.split_at_checked(n).ok_or_else(bad)?;
    *r = y;
    Ok(x)
}
macro_rules! integer{($($ty:ty),*)=>{$(impl Wire for $ty{
    fn put(&self,w:&mut Vec<u8>)->Result<()>{w.extend(self.to_le_bytes());Ok(())}
    fn get(r:&mut &[u8])->Result<Self>{Ok(Self::from_le_bytes(take(r,std::mem::size_of::<Self>())?.try_into().map_err(|_|bad())?))}
})*}}
integer!(u8, u16, u32, u64);
impl Wire for f64 {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        if !self.is_finite() {
            return Err(bad());
        }
        self.to_bits().put(w)
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        let n = f64::from_bits(u64::get(r)?);
        if n.is_finite() { Ok(n) } else { Err(bad()) }
    }
}
impl Wire for bool {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        u8::from(*self).put(w)
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        match u8::get(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(bad()),
        }
    }
}
fn put_len(n: usize, w: &mut Vec<u8>) -> Result<()> {
    u32::try_from(n).map_err(|_| bad())?.put(w)
}
impl Wire for String {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        put_len(self.len(), w)?;
        w.extend(self.as_bytes());
        Ok(())
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        let n = u32::get(r)? as usize;
        Ok(std::str::from_utf8(take(r, n)?)
            .map_err(|_| bad())?
            .to_owned())
    }
}
impl<T: Wire> Wire for Vec<T> {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        put_len(self.len(), w)?;
        for x in self {
            x.put(w)?;
        }
        Ok(())
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        let n = u32::get(r)? as usize;
        if n > r.len() {
            return Err(bad());
        }
        (0..n).map(|_| T::get(r)).collect()
    }
}
impl<T: Wire> Wire for Option<T> {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        self.is_some().put(w)?;
        if let Some(x) = self {
            x.put(w)?;
        }
        Ok(())
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        if bool::get(r)? {
            Ok(Some(T::get(r)?))
        } else {
            Ok(None)
        }
    }
}
impl<A: Wire, B: Wire> Wire for (A, B) {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        self.0.put(w)?;
        self.1.put(w)
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        Ok((A::get(r)?, B::get(r)?))
    }
}
impl<K: Wire + Ord, V: Wire> Wire for BTreeMap<K, V> {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        put_len(self.len(), w)?;
        for (k, v) in self {
            k.put(w)?;
            v.put(w)?;
        }
        Ok(())
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        let n = u32::get(r)? as usize;
        if n > r.len() {
            return Err(bad());
        }
        let mut out = Self::new();
        for _ in 0..n {
            if out.insert(K::get(r)?, V::get(r)?).is_some() {
                return Err(bad());
            }
        }
        Ok(out)
    }
}
impl Wire for [u8; 3] {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        w.extend(self);
        Ok(())
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        take(r, 3)?.try_into().map_err(|_| bad())
    }
}
macro_rules! id {($($ty:ty),*)=>{$(impl Wire for $ty{fn put(&self,w:&mut Vec<u8>)->Result<()>{w.extend(self.to_bytes());Ok(())}
    fn get(r:&mut &[u8])->Result<Self>{Self::from_bytes(take(r,16)?.try_into().map_err(|_|bad())?)}})*}}
id!(SheetId, AxisRunId);
macro_rules! record {($ty:ident {$($f:ident),+})=>{impl Wire for $ty{
    fn put(&self,w:&mut Vec<u8>)->Result<()>{$(self.$f.put(w)?;)+Ok(())}
    fn get(r:&mut &[u8])->Result<Self>{Ok(Self{$($f:Wire::get(r)?),+})}}}}
macro_rules! ordinal {($ty:ident {$($k:ident=$i:literal),+})=>{impl Wire for $ty{
    fn put(&self,w:&mut Vec<u8>)->Result<()>{let n:u8=match self{$(Self::$k=>$i),+};n.put(w)}
    fn get(r:&mut &[u8])->Result<Self>{match u8::get(r)?{$($i=>Ok(Self::$k)),+,_=>Err(bad())}}}}}
impl Wire for Rect {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        Rect::new(self.top, self.left, self.bottom, self.right)?;
        self.top.put(w)?;
        self.left.put(w)?;
        self.bottom.put(w)?;
        self.right.put(w)
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        Rect::new(u32::get(r)?, u32::get(r)?, u32::get(r)?, u32::get(r)?)
    }
}
record!(RowId { run, offset });
record!(ColId { run, offset });
record!(BoundRect { sheet, first, last });
record!(SourceBinding { area, columns });
ordinal!(Compare{Greater=0,Less=1,Equal=2,NotEqual=3,GreaterEqual=4,LessEqual=5,Between=6,NotBetween=7});
record!(Condition {
    compare,
    first,
    second,
    priority,
    fill,
    stop_if_true
});
impl Wire for Rule {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Merge => 0u8.put(w),
            Self::List {
                choices,
                allow_blank,
            } => {
                1u8.put(w)?;
                choices.put(w)?;
                allow_blank.put(w)
            }
            Self::Conditional(c) => {
                c.validate()?;
                2u8.put(w)?;
                c.put(w)
            }
            Self::Note { author, text } => {
                3u8.put(w)?;
                author.put(w)?;
                text.put(w)
            }
            Self::Anchor { label } => {
                4u8.put(w)?;
                label.put(w)
            }
        }
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        match u8::get(r)? {
            0 => Ok(Self::Merge),
            1 => {
                let choices = Vec::<String>::get(r)?;
                if choices.is_empty()
                    || choices.iter().any(|s| s.trim().is_empty())
                    || choices
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != choices.len()
                {
                    return Err(bad());
                }
                Ok(Self::List {
                    choices,
                    allow_blank: bool::get(r)?,
                })
            }
            2 => {
                let c = Condition::get(r)?;
                c.validate()?;
                Ok(Self::Conditional(c))
            }
            3 => {
                let author = String::get(r)?;
                let text = String::get(r)?;
                if text.is_empty() {
                    return Err(bad());
                }
                Ok(Self::Note { author, text })
            }
            4 => {
                let label = String::get(r)?;
                if label.trim().is_empty() {
                    return Err(bad());
                }
                Ok(Self::Anchor { label })
            }
            _ => Err(bad()),
        }
    }
}
ordinal!(Kind{Column=0,Bar=1,Line=2,Area=3,Pie=4,Scatter=5});
use crate::chart::Placement;
record!(Placement {
    cells,
    from_offset_emu,
    to_offset_emu
});
record!(Chart {
    kind,
    area,
    label,
    series,
    title,
    placement
});
ordinal!(Summary{Sum=0,Count=1,Average=2,Min=3,Max=4});
ordinal!(Layout{Tabular=0,Compact=1});
impl Wire for Member {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Blank => 0u8.put(w),
            Self::Number(n) => {
                1u8.put(w)?;
                n.put(w)
            }
            Self::Text(s) => {
                2u8.put(w)?;
                s.put(w)
            }
            Self::Boolean(b) => {
                3u8.put(w)?;
                b.put(w)
            }
            Self::Error(s) => {
                4u8.put(w)?;
                s.put(w)
            }
        }
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        match u8::get(r)? {
            0 => Ok(Self::Blank),
            1 => Ok(Self::Number(f64::get(r)?)),
            2 => Ok(Self::Text(String::get(r)?)),
            3 => Ok(Self::Boolean(bool::get(r)?)),
            4 => Ok(Self::Error(String::get(r)?)),
            _ => Err(bad()),
        }
    }
}
record!(Slicer { field, selected });
record!(Pivot {
    source_sheet,
    source,
    row_fields,
    column_field,
    data_field,
    summary,
    slicers,
    layout,
    subtotal_fields,
    manual_order,
    caption,
    binding
});
ordinal!(Paper{A3=0,A4=1,A5=2,Letter=3,Legal=4});
ordinal!(Order{AcrossThenDown=0,DownThenAcross=1});
record!(Margins {
    left,
    right,
    top,
    bottom
});
impl Wire for Scale {
    fn put(&self, w: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Percent(n) => {
                0u8.put(w)?;
                n.put(w)
            }
            Self::Fit { wide, tall } => {
                1u8.put(w)?;
                wide.put(w)?;
                tall.put(w)
            }
        }
    }
    fn get(r: &mut &[u8]) -> Result<Self> {
        match u8::get(r)? {
            0 => {
                let n = u16::get(r)?;
                if !(10..=400).contains(&n) {
                    return Err(bad());
                }
                Ok(Self::Percent(n))
            }
            1 => Ok(Self::Fit {
                wide: Wire::get(r)?,
                tall: Wire::get(r)?,
            }),
            _ => Err(bad()),
        }
    }
}
record!(PrintBinding {
    sheet,
    areas,
    rows,
    columns,
    row_breaks,
    column_breaks
});
record!(PrintSetup {
    paper,
    landscape,
    margins_inches,
    areas,
    repeat_rows,
    repeat_columns,
    row_breaks,
    column_breaks,
    scale,
    show_axis_headers,
    order,
    horizontal_center,
    vertical_center,
    binding
});
record!(Filter {
    area,
    columns,
    binding
});

macro_rules! frame {
    ($ty:ident,$tag:literal) => {
        impl $ty {
            /// Encodes a versioned payload for SQLite. Row bounds for a Rule live in its containing sheet_ranges row.
            pub fn encode(&self) -> Result<Vec<u8>> {
                let mut out = b"WLCF".to_vec();
                out.extend([1, $tag]);
                self.put(&mut out)?;
                Ok(out)
            }
            pub fn decode(data: &[u8]) -> Result<Self> {
                let mut r = data;
                if take(&mut r, 4)? != b"WLCF" || u8::get(&mut r)? != 1 || u8::get(&mut r)? != $tag
                {
                    return Err(bad());
                }
                let out = Self::get(&mut r)?;
                if !r.is_empty() {
                    return Err(bad());
                }
                Ok(out)
            }
        }
    };
}
frame!(Rule, 1);
impl Chart {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = b"WLCF".to_vec();
        out.extend([2, 2]);
        self.put(&mut out)?;
        Ok(out)
    }
    pub fn decode(data: &[u8]) -> Result<Self> {
        let mut r = data;
        if take(&mut r, 4)? != b"WLCF" {
            return Err(bad());
        }
        let v = u8::get(&mut r)?;
        if u8::get(&mut r)? != 2 {
            return Err(bad());
        }
        let chart = match v {
            1 => Self {
                kind: Wire::get(&mut r)?,
                area: Wire::get(&mut r)?,
                label: Wire::get(&mut r)?,
                series: Wire::get(&mut r)?,
                title: Wire::get(&mut r)?,
                placement: None,
            },
            2 => Self::get(&mut r)?,
            _ => return Err(bad()),
        };
        if !r.is_empty() || chart.series.is_empty() {
            return Err(bad());
        }
        Ok(chart)
    }
}
frame!(Pivot, 3);
frame!(PrintSetup, 4);
frame!(Filter, 5);

use crate::style::{Border, CellStyle, Horizontal, NumberFormat, Side, Underline, Vertical};
ordinal!(NumberFormat{General=0,Number=1,Currency=2,Percent=3,PercentWhole=4,GroupedDecimal=5,Scientific=6});
ordinal!(Underline{Single=0,Double=1});
ordinal!(Horizontal{Left=0,Center=1,Right=2,Justify=3});
ordinal!(Vertical{Top=0,Center=1,Bottom=2});
ordinal!(Side{Left=0,Right=1,Top=2,Bottom=3});
ordinal!(Border{Thin=0,Medium=1,Double=2,Dashed=3,Dotted=4,DashDot=5,DashDotDot=6});
record!(CellStyle {
    bold,
    italic,
    underline,
    strike,
    font,
    size,
    color,
    fill,
    horizontal,
    vertical,
    number,
    borders,
    wrap_text,
    shrink_to_fit,
    indent,
    rotation,
    border_colors
});
impl CellStyle {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let mut out = b"WLCF".to_vec();
        out.extend([2, 6]);
        self.put(&mut out)?;
        Ok(out)
    }
    pub fn decode(mut r: &[u8]) -> Result<Self> {
        if take(&mut r, 4)? != b"WLCF" {
            return Err(bad());
        }
        let version = u8::get(&mut r)?;
        if u8::get(&mut r)? != 6 {
            return Err(bad());
        }
        let val = match version {
            2 => Self::get(&mut r)?,
            1 => Self {
                bold: Wire::get(&mut r)?,
                italic: Wire::get(&mut r)?,
                underline: Wire::get(&mut r)?,
                strike: Wire::get(&mut r)?,
                font: Wire::get(&mut r)?,
                size: Wire::get(&mut r)?,
                color: Wire::get(&mut r)?,
                fill: Wire::get(&mut r)?,
                horizontal: Wire::get(&mut r)?,
                vertical: Wire::get(&mut r)?,
                number: Wire::get(&mut r)?,
                borders: Wire::get(&mut r)?,
                ..Default::default()
            },
            _ => return Err(bad()),
        };
        if !r.is_empty() {
            return Err(bad());
        }
        Ok(val)
    }
}
use crate::style::SheetDimensions;
record!(SheetDimensions {
    widths,
    heights,
    freeze_header
});
frame!(SheetDimensions, 7);
