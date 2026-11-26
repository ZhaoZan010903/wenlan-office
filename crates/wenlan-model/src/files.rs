//! Disk format identity and format-specific options, independent of working-copy revisions.
use crate::drawing::ColorToken;
use crate::id::FileId;
use crate::{ModelError, Validate};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileClass {
    Word,
    Spreadsheet,
    Presentation,
    Pdf,
    Markdown,
    Text,
}

impl FileClass {
    pub const fn color_token(self) -> ColorToken {
        match self {
            Self::Word => ColorToken::FileWord,
            Self::Spreadsheet => ColorToken::FileExcel,
            Self::Presentation => ColorToken::FilePpt,
            Self::Pdf => ColorToken::FilePdf,
            Self::Markdown => ColorToken::FileMarkdown,
            Self::Text => ColorToken::FileTxt,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFormat {
    Docx,
    Doc,
    Rtf,
    Odt,
    Xlsx,
    Xlsm,
    Csv,
    Xls,
    Ods,
    Pptx,
    Ppt,
    Odp,
    Pdf,
    Md,
    Txt,
}
wire_enum!(FileFormat { Docx=0, Doc=1, Rtf=2, Odt=3, Xlsx=4, Xlsm=5, Csv=6,
    Xls=7, Ods=8, Pptx=9, Ppt=10, Odp=11, Pdf=12, Md=13, Txt=14 });

impl FileFormat {
    pub const ALL: [Self; 15] = [
        Self::Docx,
        Self::Doc,
        Self::Rtf,
        Self::Odt,
        Self::Xlsx,
        Self::Xlsm,
        Self::Csv,
        Self::Xls,
        Self::Ods,
        Self::Pptx,
        Self::Ppt,
        Self::Odp,
        Self::Pdf,
        Self::Md,
        Self::Txt,
    ];

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Doc => "doc",
            Self::Rtf => "rtf",
            Self::Odt => "odt",
            Self::Xlsx => "xlsx",
            Self::Xlsm => "xlsm",
            Self::Csv => "csv",
            Self::Xls => "xls",
            Self::Ods => "ods",
            Self::Pptx => "pptx",
            Self::Ppt => "ppt",
            Self::Odp => "odp",
            Self::Pdf => "pdf",
            Self::Md => "md",
            Self::Txt => "txt",
        }
    }
    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        Self::ALL
            .into_iter()
            .find(|f| f.extension().eq_ignore_ascii_case(extension))
    }
    pub const fn class(self) -> FileClass {
        match self {
            Self::Docx | Self::Doc | Self::Rtf | Self::Odt => FileClass::Word,
            Self::Xlsx | Self::Xlsm | Self::Csv | Self::Xls | Self::Ods => FileClass::Spreadsheet,
            Self::Pptx | Self::Ppt | Self::Odp => FileClass::Presentation,
            Self::Pdf => FileClass::Pdf,
            Self::Md => FileClass::Markdown,
            Self::Txt => FileClass::Text,
        }
    }
    /// Intermediate native format used by the local conversion engine.
    pub const fn conversion_target(self) -> Option<Self> {
        match self {
            Self::Doc | Self::Rtf | Self::Odt => Some(Self::Docx),
            Self::Xls | Self::Ods => Some(Self::Xlsx),
            Self::Ppt | Self::Odp => Some(Self::Pptx),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskRevision {
    pub sha256: [u8; 32],
    pub byte_length: u64,
    pub modified_unix_ms: Option<i64>,
}
wire_struct!(DiskRevision {
    sha256,
    byte_length,
    modified_unix_ms
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Gbk,
    Gb18030,
}
wire_enum!(TextEncoding { Utf8=0, Utf16Le=1, Utf16Be=2, Gbk=3, Gb18030=4 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
}
wire_enum!(LineEnding { Lf=0, CrLf=1, Cr=2 });

/// Metadata only. Exact mixed separators belong to the text pieces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFormat {
    pub encoding: TextEncoding,
    pub bom: bool,
    pub preferred_ending: LineEnding,
    pub mixed_endings: bool,
    pub trailing_newline: bool,
}
wire_struct!(TextFormat {
    encoding,
    bom,
    preferred_ending,
    mixed_endings,
    trailing_newline
});
impl Default for TextFormat {
    fn default() -> Self {
        Self {
            encoding: TextEncoding::Utf8,
            bom: false,
            preferred_ending: LineEnding::Lf,
            mixed_endings: false,
            trailing_newline: false,
        }
    }
}
impl Validate for TextFormat {
    fn validate(&self) -> Result<(), ModelError> {
        if self.bom && matches!(self.encoding, TextEncoding::Gbk | TextEncoding::Gb18030) {
            return Err(ModelError::new("BOM requires a Unicode encoding"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvFormat {
    pub text: TextFormat,
    /// ASCII field separator, including comma, tab and semicolon.
    pub delimiter: u8,
}
wire_struct!(CsvFormat { text, delimiter });

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordInfo {
    pub sections: Option<u32>,
    pub tracks_revisions: bool,
}
wire_struct!(WordInfo {
    sections,
    tracks_revisions
});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkbookInfo {
    pub sheets: Option<u32>,
    pub contains_vba: bool,
    pub preserve_package: bool,
}
wire_struct!(WorkbookInfo {
    sheets,
    contains_vba,
    preserve_package
});

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresentationInfo {
    pub slides: Option<u32>,
    pub masters: Option<u32>,
}
wire_struct!(PresentationInfo { slides, masters });

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfInfo {
    pub pages: Option<u32>,
    pub encrypted: bool,
}
wire_struct!(PdfInfo { pages, encrypted });

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatDetails {
    Word(WordInfo),
    Workbook(WorkbookInfo),
    Csv(CsvFormat),
    Presentation(PresentationInfo),
    Pdf(PdfInfo),
    Markdown(TextFormat),
    Text(TextFormat),
}
wire_variants!(FormatDetails { Word(WordInfo)=0, Workbook(WorkbookInfo)=1, Csv(CsvFormat)=2,
    Presentation(PresentationInfo)=3,Pdf(PdfInfo)=4,Markdown(TextFormat)=5,Text(TextFormat)=6 });

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMetadata {
    pub id: FileId,
    /// Persisted local locator. Opening it is subject to storage's directory permissions.
    pub path: String,
    pub format: FileFormat,
    pub observed: Option<DiskRevision>,
    pub details: FormatDetails,
}
wire_struct!(FileMetadata {
    id,
    path,
    format,
    observed,
    details
});

impl Validate for FileMetadata {
    fn validate(&self) -> Result<(), ModelError> {
        let name = self.path.rsplit(['/', '\\']).next().unwrap_or("");
        let extension = name.rsplit_once('.').and_then(|(stem, extension)| {
            (!stem.is_empty())
                .then(|| FileFormat::from_extension(extension))
                .flatten()
        });
        if self.path.contains('\0') || extension != Some(self.format) {
            return Err(ModelError::new(
                "file locator and format extension disagree",
            ));
        }
        match (&self.details, self.format.class()) {
            (FormatDetails::Word(_), FileClass::Word)
            | (FormatDetails::Presentation(_), FileClass::Presentation)
            | (FormatDetails::Pdf(_), FileClass::Pdf) => Ok(()),
            (FormatDetails::Workbook(workbook), FileClass::Spreadsheet)
                if self.format != FileFormat::Csv =>
            {
                if self.format == FileFormat::Xlsm && !workbook.preserve_package {
                    return Err(ModelError::new(
                        "XLSM requires original-package preservation",
                    ));
                }
                if self.format == FileFormat::Xlsx && workbook.contains_vba {
                    return Err(ModelError::new(
                        "macro-enabled workbook cannot be identified as XLSX",
                    ));
                }
                Ok(())
            }
            (FormatDetails::Csv(csv), FileClass::Spreadsheet) if self.format == FileFormat::Csv => {
                if !(csv.delimiter == b'\t'
                    || csv.delimiter.is_ascii_graphic()
                    || csv.delimiter == b' ')
                    || csv.delimiter == b'"'
                {
                    return Err(ModelError::new("invalid CSV delimiter"));
                }
                csv.text.validate()
            }
            (FormatDetails::Markdown(text), FileClass::Markdown)
            | (FormatDetails::Text(text), FileClass::Text) => text.validate(),
            _ => Err(ModelError::new(
                "metadata options disagree with file format",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode, encode};
    fn sample(format: FileFormat) -> FileMetadata {
        let details = match format.class() {
            FileClass::Word => FormatDetails::Word(WordInfo {
                sections: Some(4),
                tracks_revisions: true,
            }),
            FileClass::Spreadsheet if format == FileFormat::Csv => FormatDetails::Csv(CsvFormat {
                text: TextFormat {
                    encoding: TextEncoding::Gb18030,
                    mixed_endings: true,
                    ..Default::default()
                },
                delimiter: b';',
            }),
            FileClass::Spreadsheet => FormatDetails::Workbook(WorkbookInfo {
                sheets: Some(3),
                contains_vba: format == FileFormat::Xlsm,
                preserve_package: format == FileFormat::Xlsm,
            }),
            FileClass::Presentation => FormatDetails::Presentation(PresentationInfo {
                slides: Some(8),
                masters: Some(2),
            }),
            FileClass::Pdf => FormatDetails::Pdf(PdfInfo {
                pages: Some(120),
                encrypted: true,
            }),
            FileClass::Markdown => FormatDetails::Markdown(Default::default()),
            FileClass::Text => FormatDetails::Text(TextFormat {
                encoding: TextEncoding::Utf16Be,
                bom: true,
                preferred_ending: LineEnding::CrLf,
                mixed_endings: true,
                trailing_newline: false,
            }),
        };
        FileMetadata {
            id: FileId::from_u128(7).unwrap(),
            path: format!("D:/档案/年度报告.{}", format.extension()),
            format,
            observed: Some(DiskRevision {
                sha256: [23; 32],
                byte_length: 9_000_000_000,
                modified_unix_ms: Some(27),
            }),
            details,
        }
    }
    #[test]
    fn all_disk_formats_round_trip_with_their_own_options() {
        for (format, token) in [
            (FileFormat::Docx, ColorToken::FileWord),
            (FileFormat::Xlsx, ColorToken::FileExcel),
            (FileFormat::Pptx, ColorToken::FilePpt),
            (FileFormat::Pdf, ColorToken::FilePdf),
            (FileFormat::Md, ColorToken::FileMarkdown),
            (FileFormat::Txt, ColorToken::FileTxt),
        ] {
            assert_eq!(format.class().color_token(), token);
        }
        for format in FileFormat::ALL {
            let metadata = sample(format);
            assert_eq!(
                FileFormat::from_extension(&format!(".{}", format.extension().to_uppercase())),
                Some(format)
            );
            let mut buffer = vec![];
            encode(&metadata, &mut buffer).unwrap();
            let back: FileMetadata = decode(buffer.as_slice()).unwrap();
            assert_eq!(metadata, back);
        }
        assert_eq!(
            FileFormat::ALL
                .iter()
                .filter(|f| f.conversion_target().is_some())
                .count(),
            7
        );
        assert_eq!(FileFormat::from_extension("budget.xlsx"), None);
    }
    #[test]
    fn incompatible_options_bom_or_delimiter_are_rejected() {
        let mut m = sample(FileFormat::Xlsm);
        m.details = FormatDetails::Workbook(Default::default());
        assert!(m.validate().is_err());
        m.details = FormatDetails::Word(Default::default());
        assert!(m.validate().is_err());
        let mut csv = sample(FileFormat::Csv);
        if let FormatDetails::Csv(options) = &mut csv.details {
            options.text.bom = true;
        }
        assert!(csv.validate().is_err());
        if let FormatDetails::Csv(options) = &mut csv.details {
            options.text.bom = false;
            options.delimiter = b'\n';
        }
        assert!(csv.validate().is_err());
        let mut pdf = sample(FileFormat::Pdf);
        pdf.path = "dir/deck.pptx".into();
        assert!(pdf.validate().is_err());
    }
}
