//! The approved artwork is embedded in the executable and rendered at the widget's scale.
use iced::{Element, widget::svg};
use std::path::Path;
use wenlan_model::files::{FileClass, FileFormat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Logo,
    Word,
    Excel,
    Xlsm,
    Ppt,
    Pdf,
    Markdown,
    Txt,
    Document,
    Base,
    Board,
}

impl Icon {
    pub fn file(format: FileFormat) -> Self {
        if format == FileFormat::Xlsm {
            return Self::Xlsm;
        }
        match format.class() {
            FileClass::Word => Self::Word,
            FileClass::Spreadsheet => Self::Excel,
            FileClass::Presentation => Self::Ppt,
            FileClass::Pdf => Self::Pdf,
            FileClass::Markdown => Self::Markdown,
            FileClass::Text => Self::Txt,
        }
    }
    pub fn path(path: &Path) -> Self {
        path.extension()
            .and_then(|v| v.to_str())
            .and_then(FileFormat::from_extension)
            .map(Self::file)
            .unwrap_or(Self::Txt)
    }
    pub fn manuscript(kind: &str) -> Self {
        match kind {
            "spreadsheet" => Self::Excel,
            "database" => Self::Base,
            "presentation" => Self::Ppt,
            "board" => Self::Board,
            _ => Self::Document,
        }
    }
    pub fn view<'a, M: 'a>(self, size: f32) -> Element<'a, M> {
        // A stable handle lets both iced renderers cache each asset between frames.
        macro_rules! asset {
            ($name:literal) => {{
                static HANDLE: std::sync::OnceLock<svg::Handle> = std::sync::OnceLock::new();
                HANDLE
                    .get_or_init(|| {
                        svg::Handle::from_memory(
                            &include_bytes!(concat!(
                                "../../../../docs/design/icons/wenlan-",
                                $name,
                                ".svg"
                            ))[..],
                        )
                    })
                    .clone()
            }};
        }
        let handle = match self {
            Self::Logo => asset!("logo"),
            Self::Word => asset!("word"),
            Self::Excel => asset!("excel"),
            Self::Xlsm => asset!("xlsm"),
            Self::Ppt => asset!("ppt"),
            Self::Pdf => asset!("pdf"),
            Self::Markdown => asset!("markdown"),
            Self::Txt => asset!("txt"),
            Self::Document => asset!("doc"),
            Self::Base => asset!("base"),
            Self::Board => asset!("board"),
        };
        svg(handle).width(size).height(size).into()
    }
}
