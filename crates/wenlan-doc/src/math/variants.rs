//! Prebuilt vertical variants in the OpenType MATH table. Offsets in
//! MathVariants are relative to MathVariants, not the enclosing MATH table.
use super::{MathBox, atom};
use crate::shaping::{Shaper, TextStyle};
use skrifa::{
    GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
    raw::{FontData, FontRead, FontRef, TableProvider, tables::layout::CoverageTable},
};
use std::io;
use wenlan_model::drawing::DrawCommand;

fn word(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(offset..offset + 2)?.try_into().ok()?,
    ))
}
fn offset_table(data: &[u8], offset: usize) -> Option<&[u8]> {
    let relative = usize::from(word(data, offset)?);
    (relative != 0).then(|| data.get(relative..)).flatten()
}
/// Find the smallest covered variant whose vertical advance reaches the
/// requested height, in font design units.
fn vertical_variant(math: &[u8], glyph: GlyphId, height: f64) -> Option<(GlyphId, u16)> {
    if word(math, 0)? != 1 {
        return None;
    }
    let variants = offset_table(math, 8)?;
    let coverage = CoverageTable::read(FontData::new(offset_table(variants, 2)?)).ok()?;
    let i = match coverage {
        CoverageTable::Format1(table) => table.get(glyph)?,
        CoverageTable::Format2(table) => {
            let glyph = u16::try_from(glyph.to_u32()).ok()?;
            let records = table.range_records();
            let index = records.partition_point(|r| r.end_glyph_id().to_u16() < glyph);
            let record = records.get(index)?;
            let delta = glyph.checked_sub(record.start_glyph_id().to_u16())?;
            record.start_coverage_index().checked_add(delta)?
        }
    };
    if i >= word(variants, 6)? {
        return None;
    }
    let construction = offset_table(variants, 10 + usize::from(i) * 2)?;
    let count = usize::from(word(construction, 2)?);
    let records = construction.get(4..4 + 4 * count)?.chunks_exact(4);
    records
        .map(|r| {
            (
                u16::from_be_bytes([r[0], r[1]]),
                u16::from_be_bytes([r[2], r[3]]),
            )
        })
        .filter(|&(id, advance)| id != 0 && f64::from(advance) >= height)
        .min_by_key(|&(_, advance)| advance)
        .map(|(id, advance)| (GlyphId::new(u32::from(id)), advance))
}

fn substitute(boxed: &mut MathBox, sh: &Shaper, target: f64) -> Option<()> {
    let [item] = boxed.items.as_mut_slice() else {
        return None;
    };
    let DrawCommand::Glyphs(run) = &mut item.command else {
        return None;
    };
    let [glyph] = run.glyphs.as_mut_slice() else {
        return None;
    };
    let face = sh.fonts().get(run.font, run.face_index)?;
    let font = FontRef::from_index(face.bytes(), face.face_index).ok()?;
    let em_dip = run.size_pt * 4. / 3.;
    let units = f64::from(font.head().ok()?.units_per_em());
    if units <= 0. {
        return None;
    }
    let per_unit = em_dip / units;
    let math = font.table_data(skrifa::Tag::new(b"MATH"))?;
    let (id, extent) = vertical_variant(
        math.as_bytes(),
        GlyphId::new(glyph.glyph_id),
        target / per_unit,
    )?;
    let metrics = font.glyph_metrics(Size::new(em_dip as f32), LocationRef::default());
    let ink = metrics.bounds(id)?;
    let advance = f64::from(metrics.advance_width(id)?);
    let ink_height = f64::from(ink.y_max - ink.y_min);
    if ink_height <= 0. || advance <= 0. {
        return None;
    }
    boxed.height = (f64::from(extent) * per_unit).max(ink_height);
    boxed.baseline = (boxed.height - ink_height) / 2. + f64::from(ink.y_max);
    // A font can give a variant an overhang; reserve its ink and advance.
    let left = (-f64::from(ink.x_min)).max(0.);
    boxed.width = left + advance.max(f64::from(ink.x_max));
    glyph.glyph_id = id.to_u32();
    glyph.position.x = left;
    glyph.position.y = boxed.baseline;
    glyph.advance.x = advance;
    // Preserve font identity, face index, point size and the shaped Unicode cluster.
    Some(())
}
pub(super) fn stretch(
    sh: &mut Shaper,
    style: &TextStyle,
    text: &str,
    target: f64,
) -> io::Result<MathBox> {
    let mut b = atom(sh, style, text)?;
    if substitute(&mut b, sh, target).is_some() {
        return Ok(b);
    }
    let fallback = TextStyle {
        size_pt: (target * 0.75).max(style.size_pt),
        ..style.clone()
    };
    atom(sh, &fallback, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(format: u16) -> Vec<u8> {
        // One vertical construction for glyph 42. Horizontal arrays and the
        // assembly are absent. The construction starts after the coverage.
        let coverage = if format == 1 {
            vec![1, 1, 42]
        } else {
            vec![2, 1, 42, 42, 0]
        };
        let mut words = vec![
            1,
            0,
            0,
            0,
            10,
            0,
            12,
            0,
            1,
            0,
            12 + coverage.len() as u16 * 2,
        ];
        words.extend(coverage);
        words.extend([0, 3, 42, 900, 70, 1300, 71, 1950]);
        words.into_iter().flat_map(u16::to_be_bytes).collect()
    }
    #[test]
    fn coverage_formats_select_exact_or_next_larger_design_size() {
        for f in [1, 2] {
            let b = fixture(f);
            let pick =
                |g, h| vertical_variant(&b, GlyphId::new(g), h).map(|(g, e)| (g.to_u32(), e));
            assert_eq!(pick(42, 901.), Some((70, 1300)));
            assert_eq!(pick(42, 1300.), Some((70, 1300)));
            assert_eq!(pick(42, 1301.), Some((71, 1950)));
            assert!(pick(42, 1951.).is_none());
            assert!(pick(40, 10.).is_none());
            for len in 0..b.len() {
                assert!(vertical_variant(&b[..len], GlyphId::new(42), 901.).is_none())
            }
        }
    }
}
