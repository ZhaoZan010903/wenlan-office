use iced::keyboard::{Key, Modifiers, key::Named};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    Global,
    Files,
    Markdown,
    Text,
    Pdf,
    Preview,
    Word,
    Sheet,
    Slides,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Save,
    SaveAs,
    Print,
    Close,
    Search,
    SwitchMode,
    Focus,
    Typewriter,
    Find,
    Goto,
    Undo,
    Redo,
    Ribbon,
    Collapse,
    Open,
    New,
    Copy,
    Cut,
    Paste,
    PastePlain,
    Shortcuts,
    NextTab(bool),
    Sidebar,
    OpenRow,
    Up,
    Rename,
    Recycle,
    NewFolder,
    Refresh,
    SelectRow(bool),
    Bold,
    Italic,
    Underline,
    Heading(u8),
    Code,
    Table,
    Formula,
    ClearFormat,
    Bookmark,
    NextBookmark,
    Highlight,
    Note,
    Rotate,
    PdfUnderline,
    PdfStrike,
}

pub struct Binding(pub Scope, pub &'static str, pub &'static str, pub Command);
use Command::*;
use Scope::*;

pub const BINDINGS: &[Binding] = &[
    Binding(Global, "Ctrl+K", "搜索文件", Search),
    Binding(Global, "Ctrl+W", "关闭标签", Close),
    Binding(Global, "Ctrl+Tab", "下一个标签", NextTab(true)),
    Binding(Global, "Ctrl+Shift+Tab", "上一个标签", NextTab(false)),
    Binding(Global, "Ctrl+Shift+B", "收起或展开侧栏", Sidebar),
    Binding(Global, "Ctrl+F1", "折叠工作栏", Collapse),
    Binding(Global, "F10", "工作栏键盘导航", Ribbon),
    Binding(Global, "Ctrl+S", "保存", Save),
    Binding(Global, "Ctrl+Shift+S", "另存为", SaveAs),
    Binding(Global, "Ctrl+P", "打印", Print),
    Binding(Global, "Ctrl+O", "打开文件", Open),
    Binding(Global, "Ctrl+N", "新建文档", New),
    Binding(Global, "F1", "快捷键速查", Shortcuts),
    Binding(Global, "Ctrl+C", "复制", Copy),
    Binding(Global, "Ctrl+X", "剪切", Cut),
    Binding(Global, "Ctrl+V", "粘贴", Paste),
    Binding(Global, "Ctrl+Z", "撤销", Undo),
    Binding(Global, "Ctrl+Y", "重做", Redo),
    Binding(Global, "Ctrl+Shift+Z", "重做", Redo),
    Binding(Files, "Enter", "打开选中项", OpenRow),
    Binding(Files, "Backspace", "返回上一级", Up),
    Binding(Files, "Alt+←", "返回上一级", Up),
    Binding(Files, "F2", "重命名", Rename),
    Binding(Files, "Delete", "移入回收站", Recycle),
    Binding(Files, "Ctrl+Shift+N", "新建文件夹", NewFolder),
    Binding(Files, "F5", "刷新", Refresh),
    Binding(Files, "↑", "选择上一项", SelectRow(false)),
    Binding(Files, "↓", "选择下一项", SelectRow(true)),
    Binding(Markdown, "Ctrl+/", "切换源码", SwitchMode),
    Binding(Markdown, "Ctrl+B", "加粗", Bold),
    Binding(Markdown, "Ctrl+I", "斜体", Italic),
    Binding(Markdown, "Ctrl+U", "下划线", Underline),
    Binding(Markdown, "F8", "专注", Focus),
    Binding(Markdown, "F9", "打字机", Typewriter),
    Binding(Markdown, "Ctrl+0", "普通段落", Heading(0)),
    Binding(Markdown, "Ctrl+1", "一级标题", Heading(1)),
    Binding(Markdown, "Ctrl+2", "二级标题", Heading(2)),
    Binding(Markdown, "Ctrl+3", "三级标题", Heading(3)),
    Binding(Markdown, "Ctrl+4", "四级标题", Heading(4)),
    Binding(Markdown, "Ctrl+5", "五级标题", Heading(5)),
    Binding(Markdown, "Ctrl+6", "六级标题", Heading(6)),
    Binding(Markdown, "Ctrl+Shift+K", "代码块", Code),
    Binding(Markdown, "Ctrl+T", "表格", Table),
    Binding(Markdown, "Ctrl+Shift+M", "公式", Formula),
    Binding(Markdown, "Ctrl+Shift+V", "粘贴纯文本", PastePlain),
    Binding(Markdown, "Ctrl+\\", "清除格式", ClearFormat),
    Binding(Markdown, "Ctrl+F", "查找", Find),
    Binding(Markdown, "Ctrl+H", "查找和替换", Find),
    Binding(Text, "Ctrl+F", "查找", Find),
    Binding(Text, "Ctrl+H", "查找和替换", Find),
    Binding(Text, "Ctrl+G", "跳到行", Goto),
    Binding(Text, "Ctrl+F2", "切换书签", Bookmark),
    Binding(Text, "F2", "下一个书签", NextBookmark),
    Binding(Pdf, "Ctrl+F", "查找文字", Find),
    Binding(Pdf, "Ctrl+G", "跳到页", Goto),
    Binding(Pdf, "U", "下划线", PdfUnderline),
    Binding(Pdf, "S", "删除线", PdfStrike),
    Binding(Pdf, "Alt+H", "高亮", Highlight),
    Binding(Pdf, "Alt+N", "添加便签", Note),
    Binding(Pdf, "Ctrl+Shift+R", "顺时针旋转", Rotate),
];

// Editor-local bindings are dispatched by Preview::key_message, including slideshow-only keys.
const OFFICE_KEYS: &[(Scope, &str, &str)] = &[
    (Word, "Ctrl+F", "查找"),
    (Word, "Ctrl+H", "替换"),
    (Word, "F3 / Shift+F3", "下一项 / 上一项匹配"),
    (Word, "Ctrl+B / Ctrl+I / Ctrl+U", "加粗 / 斜体 / 下划线"),
    (Word, "F2", "编辑所选段落或单元格"),
    (Word, "Ctrl+A", "全选段落文字"),
    (Word, "Enter", "拆分段落"),
    (Word, "PgUp / PgDn", "翻页"),
    (Word, "Esc", "关闭查找"),
    (Sheet, "Ctrl+F / Ctrl+H", "按值或公式查找 / 替换"),
    (Sheet, "F3 / Shift+F3", "下一项 / 上一项匹配"),
    (Sheet, "↑ ↓ ← →", "移动活动单元格"),
    (Sheet, "Shift+方向键", "扩展选区"),
    (Sheet, "F2", "编辑单元格"),
    (Sheet, "Ctrl+B", "加粗"),
    (Sheet, "Enter / Shift+Enter", "向下 / 向上"),
    (Sheet, "Tab / Shift+Tab", "向右 / 向左"),
    (Sheet, "Delete", "清除选区"),
    (Sheet, "Esc", "取消输入或关闭查找"),
    (Sheet, "Ctrl+A", "全选输入文字"),
    (Slides, "F2", "编辑对象文字"),
    (Slides, "Ctrl+A", "全选输入文字"),
    (Slides, "F5 / Shift+F5", "从头 / 从当前页放映"),
    (Slides, "← / PgUp", "放映上一张"),
    (Slides, "→ / PgDn / Space", "放映下一张"),
    (Slides, "Home / End", "放映首张 / 末张"),
    (Slides, "L", "激光笔"),
    (Slides, "B / W", "黑屏 / 白屏"),
    (Slides, "Esc", "退出放映或文字编辑"),
];
pub fn help_rows(scope: Scope, title: &str, query: &str) -> Vec<(&'static str, &'static str)> {
    let query = query.trim().to_lowercase();
    BINDINGS
        .iter()
        .filter(|b| b.0 == scope)
        .map(|b| (b.1, b.2))
        .chain(
            OFFICE_KEYS
                .iter()
                .filter(move |e| e.0 == scope)
                .map(|e| (e.1, e.2)),
        )
        .filter(|(key, action)| {
            [title, *key, *action]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
        })
        .collect()
}

pub fn shortcut(scope: Scope, key: &Key, mods: Modifiers) -> Option<Command> {
    let key = match key.as_ref() {
        Key::Character(s) => s.to_ascii_uppercase(),
        Key::Named(n) => match n {
            Named::Tab => "Tab",
            Named::Enter => "Enter",
            Named::Backspace => "Backspace",
            Named::Delete => "Delete",
            Named::ArrowLeft => "←",
            Named::ArrowUp => "↑",
            Named::ArrowDown => "↓",
            Named::F1 => "F1",
            Named::F2 => "F2",
            Named::F5 => "F5",
            Named::F8 => "F8",
            Named::F9 => "F9",
            Named::F10 => "F10",
            _ => return None,
        }
        .to_owned(),
        _ => return None,
    };
    if mods.logo() {
        return None;
    }
    let mut chord = String::new();
    if mods.control() {
        chord.push_str("Ctrl+");
    }
    if mods.alt() {
        chord.push_str("Alt+");
    }
    if mods.shift() {
        chord.push_str("Shift+");
    }
    chord.push_str(&key);
    BINDINGS
        .iter()
        .find(|b| (b.0 == scope || b.0 == Global) && b.1 == chord)
        .map(|b| b.3)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn help_search_matches_labels_chords_and_all_eight_categories() {
        for (scope, title) in [
            (Global, "全局"),
            (Files, "文件"),
            (Word, "Word"),
            (Sheet, "Excel"),
            (Slides, "PPT"),
            (Pdf, "PDF"),
            (Markdown, "Markdown"),
            (Text, "TXT"),
        ] {
            let rows = help_rows(scope, title, "");
            assert!(!rows.is_empty());
            assert_eq!(help_rows(scope, title, title), rows);
            assert!(help_rows(scope, title, "没有这个快捷键").is_empty());
        }
        assert!(help_rows(Slides, "PPT", "激光").contains(&("L", "激光笔")));
        assert!(!help_rows(Word, "Word", "ctrl+h").is_empty());
        assert_eq!(
            shortcut(Pdf, &Key::Character("u".into()), Modifiers::empty()),
            Some(PdfUnderline)
        );
        assert_eq!(
            shortcut(Pdf, &Key::Character("s".into()), Modifiers::empty()),
            Some(PdfStrike)
        );
    }
    #[test]
    fn scoped_global_keys() {
        for scope in [Files, Markdown, Text, Pdf, Preview] {
            let mut keys = std::collections::HashSet::new();
            for b in BINDINGS.iter().filter(|b| b.0 == Global || b.0 == scope) {
                assert!(keys.insert(b.1), "duplicate {} in {scope:?}", b.1);
            }
        }
        let k = Key::Character("k".into());
        assert_eq!(
            shortcut(Markdown, &k, Modifiers::CTRL | Modifiers::SHIFT),
            Some(Code)
        );
        assert_eq!(shortcut(Text, &k, Modifiers::CTRL | Modifiers::SHIFT), None);
        for (key, expected) in [("b", Bold), ("i", Italic), ("u", Underline)] {
            let key = Key::Character(key.into());
            assert_eq!(shortcut(Markdown, &key, Modifiers::CTRL), Some(expected));
            assert_eq!(shortcut(Files, &key, Modifiers::CTRL), None);
            assert_eq!(shortcut(Text, &key, Modifiers::CTRL), None);
        }
        for scope in [Files, Markdown, Text, Pdf, Preview] {
            assert_eq!(
                shortcut(
                    scope,
                    &Key::Character("b".into()),
                    Modifiers::CTRL | Modifiers::SHIFT
                ),
                Some(Sidebar)
            );
        }
        assert_eq!(
            shortcut(Text, &Key::Named(Named::F2), Modifiers::empty()),
            Some(NextBookmark)
        );
        assert_eq!(
            shortcut(Files, &Key::Named(Named::F2), Modifiers::empty()),
            Some(Rename)
        );
    }
}
