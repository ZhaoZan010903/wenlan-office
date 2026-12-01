//! The approved artwork is embedded in the executable and rendered at the widget's scale.
use iced::{Element, widget::svg};
use std::path::Path;
use wenlan_model::files::{FileClass, FileFormat};

macro_rules! ui_icons {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum UiIcon { $($variant),+ }

        impl UiIcon {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];
            pub fn svg_bytes(self) -> &'static [u8] {
                match self { $(Self::$variant => include_bytes!(concat!("../../../../docs/design/icons/ui/", $name, ".svg"))),+ }
            }
            pub fn handle(self) -> svg::Handle {
                match self {
                    $(Self::$variant => {
                        static HANDLE: std::sync::OnceLock<svg::Handle> = std::sync::OnceLock::new();
                        HANDLE.get_or_init(|| svg::Handle::from_memory(self.svg_bytes())).clone()
                    }),+
                }
            }
        }
    };
}

ui_icons! {
    Paste => "paste",
    Cut => "cut",
    Copy => "copy",
    Bold => "bold",
    Italic => "italic",
    Underline => "underline",
    Strikethrough => "strikethrough",
    InlineCode => "inline-code",
    Highlight => "highlight",
    ClearFormat => "clear-format",
    Link => "link",
    Quote => "quote",
    OrderedList => "ordered-list",
    UnorderedList => "unordered-list",
    TaskList => "task-list",
    Outline => "outline",
    Source => "source",
    CodeBlock => "code-block",
    Table => "table",
    Formula => "formula",
    Mermaid => "mermaid",
    Image => "image",
    Footnote => "footnote",
    Toc => "toc",
    AlignLeft => "align-left",
    AlignCenter => "align-center",
    AlignRight => "align-right",
    InsertRow => "insert-row",
    Focus => "focus",
    Typewriter => "typewriter",
    Statistics => "statistics",
    PageWidth => "page-width",
    WidePage => "wide-page",
    ExportPdf => "export-pdf",
    ExportWord => "export-word",
    CopyHtml => "copy-html",
    History => "history",
    Wrap => "wrap",
    LineEnding => "line-ending",
    Find => "find",
    GoTo => "go-to",
    Bookmark => "bookmark",
    Previous => "previous",
    Next => "next",
    Encoding => "encoding",
    Trim => "trim",
    SortAscending => "sort-ascending",
    RemoveDuplicates => "remove-duplicates",
    Uppercase => "uppercase",
    Lowercase => "lowercase",
    FitWidth => "fit-width",
    FitPage => "fit-page",
    Note => "note",
    Comments => "comments",
    RotateLeft => "rotate-left",
    RotateRight => "rotate-right",
    MovePrevious => "move-previous",
    MoveNext => "move-next",
    InsertPage => "insert-page",
    DeletePage => "delete-page",
    Extract => "extract",
    Merge => "merge",
    Save => "save",
    Undo => "undo",
    Redo => "redo",
    Print => "print",
    Collapse => "collapse",
    Expand => "expand",
    MergeCells => "merge-cells",
    FontColor => "font-color",
    FillColor => "fill-color",
    Currency => "currency",
    Percent => "percent",
    DecimalIncrease => "decimal-increase",
    DecimalDecrease => "decimal-decrease",
    AutoSum => "auto-sum",
    FunctionLibrary => "function-library",
    SortDescending => "sort-descending",
    Filter => "filter",
    FreezeRow => "freeze-row",
    FreezeColumn => "freeze-column",
    SheetAdd => "sheet-add",
    SheetRename => "sheet-rename",
    SheetDelete => "sheet-delete",
    MacroView => "macro-view",
    FontSize => "font-size",
    Justify => "justify",
    Styles => "styles",
    PageBreak => "page-break",
    Margins => "margins",
    Orientation => "orientation",
    Ruler => "ruler",
    ZoomIn => "zoom-in",
    ZoomOut => "zoom-out",
    SlideNew => "slide-new",
    SlideDuplicate => "slide-duplicate",
    SlideDelete => "slide-delete",
    Shape => "shape",
    TextBox => "text-box",
    SlideTheme => "slide-theme",
    SlideShow => "slide-show",
    SlideShowCurrent => "slide-show-current",
    SpeakerNotes => "speaker-notes",
    TrackChanges => "track-changes",
    AcceptChange => "accept-change",
    RejectChange => "reject-change",
    CommentAdd => "comment-add",
    CommentDelete => "comment-delete",
    HeaderFooter => "header-footer",
    DeleteRow => "delete-row",
    InsertColumn => "insert-column",
    DeleteColumn => "delete-column",
    Replace => "replace",
    ChartBar => "chart-bar",
    PivotTable => "pivot-table",
    ConditionalFormat => "conditional-format",
    DataValidation => "data-validation",
    ImportCsv => "import-csv",
    ExportCsv => "export-csv",
    Transition => "transition",
    Animation => "animation",
    LaserPointer => "laser-pointer",
    Watermark => "watermark",
    LockPdf => "lock-pdf",
    ThemeDark => "theme-dark",
    ThemeWarm => "theme-warm",
    Shortcuts => "shortcuts",
    FormatPainter => "format-painter",
    FontIncrease => "font-increase",
    FontDecrease => "font-decrease",
    BorderAll => "border-all",
    AlignTop => "align-top",
    AlignMiddle => "align-middle",
    AlignBottom => "align-bottom",
    IndentIncrease => "indent-increase",
    IndentDecrease => "indent-decrease",
    ThousandsSep => "thousands-sep",
    Spotlight => "spotlight",
    ChevronDown => "chevron-down",
    OverflowMore => "overflow-more",
    AcceptNext => "accept-next",
    CellStyles => "cell-styles",
    EyeCare => "eye-care",
    ChartLine => "chart-line",
    ChartPie => "chart-pie",
    Sparkline => "sparkline",
    TextToColumns => "text-to-columns",
    NameManager => "name-manager",
    ShowFormulas => "show-formulas",
    Recalculate => "recalculate",
    ProtectSheet => "protect-sheet",
    PageSize => "page-size",
    PrintArea => "print-area",
    FitOnePage => "fit-one-page",
    PageBreakPreview => "page-break-preview",
    LineSpacing => "line-spacing",
    ColumnsLayout => "columns-layout",
    BringFront => "bring-front",
    SendBack => "send-back",
    AlignObjects => "align-objects",
    FreezePane => "freeze-pane",
}

impl UiIcon {
    pub fn view<'a, M: 'a>(self, size: f32, color: iced::Color) -> Element<'a, M> {
        svg(self.handle())
            .width(size)
            .height(size)
            .style(move |_, _| svg::Style { color: Some(color) })
            .into()
    }
}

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
