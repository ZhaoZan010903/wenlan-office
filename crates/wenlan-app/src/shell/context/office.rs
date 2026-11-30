use super::*;
use wenlan_app::office::{
    FindEvent, Message as O, SheetCmd as S, SheetEvent as SE, SlideCmd as D, SlideEvent as DE,
    WordCmd as W, WordEvent as WE,
};

impl Shell {
    pub(super) fn office_context_items(
        &self,
        target: &Target,
        group: Option<Group>,
        id: TabId,
    ) -> Vec<Item> {
        let office = |l, k, i, m| Item::new(l, k, i, Msg::Office(id, m));
        let word = |l, k, i, c| office(l, k, i, O::Word(WE::Cmd(c)));
        let sheet = |l, k, i, c| office(l, k, i, O::Sheet(SE::Cmd(c)));
        let deck = |l, k, i, c| office(l, k, i, O::Slide(DE::Cmd(c)));
        let global = |l, k, i, c| Item::new(l, k, i, Msg::Command(c));
        if let Some(group) = group {
            return match group {
                Group::Review => vec![
                    word("批注与修订", "", glyph::NOTE, W::Review),
                    word("添加批注", "", glyph::NOTE, W::Comment(None)),
                    word("跟踪修订", "", glyph::HISTORY, W::Track),
                    word(
                        "接受全部修订",
                        "",
                        glyph::CHECK,
                        W::Resolve(wenlan_ooxml::docx::Decision::Accept),
                    ),
                    word(
                        "拒绝全部修订",
                        "",
                        glyph::CLOSE,
                        W::Resolve(wenlan_ooxml::docx::Decision::Reject),
                    ),
                ],
                Group::Table => vec![
                    word("下方插入行", "", glyph::TABLE, W::TableRow(true)),
                    word("删除行", "", glyph::CLOSE, W::TableRow(false)),
                    word("右侧插入列", "", glyph::TABLE, W::TableColumn(true)),
                    word("删除列", "", glyph::CLOSE, W::TableColumn(false)),
                    word("插入表格", "", glyph::TABLE, W::Table),
                    word("单元格左对齐", "", glyph::PARAGRAPH, W::Align("left")),
                    word("单元格居中", "", glyph::PARAGRAPH, W::Align("center")),
                    word("单元格右对齐", "", glyph::PARAGRAPH, W::Align("right")),
                ],
                Group::Sort => vec![
                    sheet("升序", "", glyph::MOVE, S::SortUp),
                    sheet("降序", "", glyph::MOVE, S::SortDown),
                    sheet("按选中值筛选", "", glyph::FIND, S::Filter),
                ],
                Group::GridStructure => vec![
                    sheet(
                        "插入行",
                        "",
                        glyph::INSERT,
                        S::Axis {
                            column: false,
                            insert: true,
                        },
                    ),
                    sheet(
                        "插入列",
                        "",
                        glyph::INSERT,
                        S::Axis {
                            column: true,
                            insert: true,
                        },
                    ),
                    sheet(
                        "删除行",
                        "",
                        glyph::DELETE,
                        S::Axis {
                            column: false,
                            insert: false,
                        },
                    ),
                    sheet(
                        "删除列",
                        "",
                        glyph::DELETE,
                        S::Axis {
                            column: true,
                            insert: false,
                        },
                    ),
                ],
                _ => vec![],
            };
        }
        let Target::Office(_, hit) = target else {
            return match self.scope() {
                Scope::Word => vec![
                    word("插入表格", "", glyph::TABLE, W::Table),
                    Item::sub("审阅", glyph::NOTE, Group::Review),
                    office(
                        "查找与替换",
                        "Ctrl+H",
                        glyph::FIND,
                        O::Find(FindEvent::Open(true)),
                    ),
                ],
                Scope::Slides => vec![
                    deck("新建幻灯片", "", glyph::INSERT, D::New),
                    deck("从当前页放映", "Shift+F5", glyph::OPEN, D::Show(false)),
                ],
                Scope::Sheet => vec![
                    sheet("新建工作表", "", glyph::INSERT, S::Add),
                    sheet("图表与透视表", "", glyph::TABLE, S::Inspect),
                ],
                _ => vec![],
            };
        };
        let clipboard = || {
            vec![
                global("剪切", "Ctrl+X", glyph::CUT, Command::Cut),
                global("复制", "Ctrl+C", glyph::COPY, Command::Copy),
                global("粘贴", "Ctrl+V", glyph::PASTE, Command::Paste),
            ]
        };
        match hit {
            ContextTarget::Word(t) => {
                let mut menu = clipboard();
                menu.push(office(
                    "查找与替换",
                    "Ctrl+H",
                    glyph::FIND,
                    O::Find(FindEvent::Open(true)),
                ));
                if t.cell.is_some() {
                    menu.push(Item::sub("表格", glyph::TABLE, Group::Table));
                } else {
                    menu.push(word("插入表格", "", glyph::TABLE, W::Table));
                }
                menu.push(Item::sub("批注与修订", glyph::NOTE, Group::Review));
                menu
            }
            ContextTarget::Grid(_) => {
                let mut menu = clipboard();
                menu.extend([
                    office("仅粘贴值", "", glyph::PASTE, O::PasteValues),
                    office("清除内容", "Del", glyph::DELETE, O::Cut),
                    sheet("清除格式", "", glyph::STYLE, S::ClearStyle),
                    Item::sub("插入与删除", glyph::TABLE, Group::GridStructure),
                    Item::sub("排序和筛选", glyph::MOVE, Group::Sort),
                    office(
                        "查找与替换",
                        "Ctrl+H",
                        glyph::FIND,
                        O::Find(FindEvent::Open(true)),
                    ),
                ]);
                menu
            }
            ContextTarget::SheetTab(_) => vec![
                sheet("新建工作表", "", glyph::INSERT, S::Add),
                sheet("重命名工作表", "", glyph::EDIT, S::Rename),
                sheet("删除工作表", "", glyph::DELETE, S::Delete),
                sheet("图表与透视表", "", glyph::TABLE, S::Inspect),
            ],
            ContextTarget::SlideThumb(i) => {
                let total = self
                    .index(id)
                    .and_then(|n| match &self.tabs[n].body {
                        Body::Office(p) => Some(p.page_count()),
                        _ => None,
                    })
                    .unwrap_or(1);
                let mut menu = vec![
                    deck("新建幻灯片", "", glyph::INSERT, D::New),
                    deck("复制幻灯片", "", glyph::COPY, D::Duplicate),
                ];
                if *i > 0 {
                    menu.push(office(
                        "移到最前",
                        "",
                        glyph::MOVE,
                        O::Slide(DE::Reorder(*i, 0)),
                    ));
                }
                if i + 1 < total {
                    menu.push(office(
                        "移到最后",
                        "",
                        glyph::MOVE,
                        O::Slide(DE::Reorder(*i, total - 1)),
                    ));
                }
                if total > 1 {
                    menu.push(deck("删除幻灯片", "", glyph::DELETE, D::Delete));
                }
                menu.push(deck(
                    "从当前页放映",
                    "Shift+F5",
                    glyph::OPEN,
                    D::Show(false),
                ));
                menu
            }
            ContextTarget::Shape(obj) => {
                let mut menu = Vec::new();
                if let Some(obj) = obj {
                    menu.push(office(
                        "编辑对象文字",
                        "F2",
                        glyph::EDIT,
                        O::Slide(DE::Edit(*obj)),
                    ));
                    menu.push(deck("删除对象", "", glyph::DELETE, D::RemoveShape));
                }
                menu.extend([
                    deck("插入文本框", "", glyph::TEXT, D::TextBox),
                    deck("插入矩形", "", glyph::INSERT, D::Shape),
                    deck("从当前页放映", "Shift+F5", glyph::OPEN, D::Show(false)),
                ]);
                menu
            }
        }
    }
}
