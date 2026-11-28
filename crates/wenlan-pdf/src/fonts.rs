//! Offline font substitution for non-embedded East Asian CID fonts.
use fontique::{
    Attributes, Collection, FallbackKey, FontStyle, FontWeight, QueryStatus, Script, SourceCache,
};
use hayro_interpret::{
    InterpreterSettings,
    font::{FallbackFontQuery, FontData, FontQuery},
    hayro_cmap::CidFamily,
};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Coverage {
    families: &'static [&'static str],
    script: Script,
    sample: char,
    locale: &'static str,
}
fn coverage(request: &FallbackFontQuery) -> Option<Coverage> {
    match &request.character_collection.as_ref()?.family {
        CidFamily::AdobeGB1 => Some(Coverage {
            families: &[
                "SimSun",
                "Microsoft YaHei",
                "Noto Serif CJK SC",
                "Noto Sans CJK SC",
                "PingFang SC",
            ],
            script: Script(*b"Hani"),
            sample: '简',
            locale: "zh-Hans",
        }),
        CidFamily::AdobeCNS1 => Some(Coverage {
            families: &[
                "PMingLiU",
                "Microsoft JhengHei",
                "Noto Serif CJK TC",
                "Noto Sans CJK TC",
                "PingFang TC",
                "Microsoft YaHei",
            ],
            script: Script(*b"Hani"),
            sample: '體',
            locale: "zh-Hant",
        }),
        CidFamily::AdobeJapan1 => Some(Coverage {
            families: &[
                "Yu Mincho",
                "Yu Gothic",
                "MS Mincho",
                "Noto Serif CJK JP",
                "Noto Sans CJK JP",
                "Hiragino Mincho ProN",
            ],
            script: Script(*b"Hira"),
            sample: 'あ',
            locale: "ja",
        }),
        CidFamily::AdobeKorea1 => Some(Coverage {
            families: &[
                "Batang",
                "Malgun Gothic",
                "Noto Serif CJK KR",
                "Noto Sans CJK KR",
                "Apple SD Gothic Neo",
            ],
            script: Script(*b"Hang"),
            sample: '한',
            locale: "ko",
        }),
        _ => None,
    }
}

thread_local! {
    static FONTS: RefCell<(Collection, SourceCache)> = RefCell::default();
}
fn local_face(request: &FallbackFontQuery, coverage: &Coverage) -> Option<(FontData, u32)> {
    FONTS.with(|fonts| {
        let mut fonts = fonts.borrow_mut();
        let (collection, cache) = &mut *fonts;
        let mut query = collection.query(cache);
        query.set_families(
            [
                request.font_family.as_deref(),
                request.font_name.as_deref(),
                request.post_script_name.as_deref(),
            ]
            .into_iter()
            .flatten()
            .chain(coverage.families.iter().copied()),
        );
        let lang = coverage.locale.parse().ok();
        query.set_fallbacks(FallbackKey::new(coverage.script, lang.as_ref()));
        query.set_attributes(Attributes {
            weight: if request.is_bold {
                FontWeight::BOLD
            } else {
                FontWeight::new(request.font_weight.clamp(1, 1000) as f32)
            },
            style: if request.is_italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..Default::default()
        });
        let mut face = None;
        query.matches_with(|font| {
            if font
                .charmap()
                .and_then(|m| m.map(coverage.sample))
                .is_some_and(|g| g != 0)
            {
                face = Some((font.blob.clone().into_raw_parts().0, font.index));
                QueryStatus::Stop
            } else {
                QueryStatus::Continue
            }
        });
        face
    })
}
/// Both the text collector and rasterizer must measure the same substituted face.
/// Hayro calls the resolver only when a font program is absent, including the standard 14.
pub(crate) fn install_fallback(settings: &mut InterpreterSettings) -> Arc<AtomicBool> {
    let previous = settings.font_resolver.clone();
    let missing = Arc::new(AtomicBool::new(false));
    let flag = missing.clone();
    settings.font_resolver = Arc::new(move |query| {
        if let FontQuery::Fallback(request) = query
            && let Some(coverage) = coverage(request)
        {
            if let Some(face) = local_face(request, &coverage) {
                return Some(face);
            }
            flag.store(true, Ordering::Relaxed);
        }
        previous(query)
    });
    missing
}
