use super::*;
use wenlan_app::{
    office::{Message as O, WordCmd, WordEvent},
    pdf_view::CopyTool,
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Comment(Option<i64>),
    Bands,
    Watermark,
    Encrypt,
}
pub(super) struct Form {
    id: TabId,
    pub kind: Kind,
    pub fields: Vec<String>,
    pub error: Option<String>,
}
impl Form {
    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Comment(None) => "添加批注",
            Kind::Comment(Some(_)) => "编辑批注",
            Kind::Bands => "页眉和页脚",
            Kind::Watermark => "添加文字水印",
            Kind::Encrypt => "加密另存为",
        }
    }
    pub fn labels(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Comment(_) => &["批注内容"],
            Kind::Bands => &["页眉", "页脚"],
            Kind::Watermark => &[
                "水印文字",
                "不透明度（2–100%）",
                "旋转角度（°）",
                "字号（6–300 磅）",
            ],
            Kind::Encrypt => &["打开密码", "所有者密码（可选）"],
        }
    }
    pub fn private(&self) -> bool {
        matches!(self.kind, Kind::Encrypt)
    }
    fn message(&self) -> Result<Msg> {
        let id = self.id;
        let word = |cmd| Msg::Office(id, O::Word(WordEvent::Cmd(cmd)));
        Ok(match self.kind {
            Kind::Bands => word(WordCmd::SetBands(
                self.fields[0].clone(),
                self.fields[1].clone(),
            )),
            Kind::Comment(cid) => {
                anyhow::ensure!(!self.fields[0].trim().is_empty(), "请输入批注内容");
                word(WordCmd::SaveComment(cid, self.fields[0].clone()))
            }
            Kind::Encrypt => {
                anyhow::ensure!(!self.fields[0].is_empty(), "请输入打开密码");
                Msg::Pdf(
                    id,
                    PdfMessage::ApplyTool(CopyTool::Encrypt {
                        user: self.fields[0].clone(),
                        owner: self.fields[1].clone(),
                    }),
                )
            }
            Kind::Watermark => {
                let text = self.fields[0].trim();
                anyhow::ensure!(
                    (1..=256).contains(&text.chars().count()),
                    "请输入 1 至 256 个字符的水印文字"
                );
                let opacity = self.fields[1]
                    .trim()
                    .trim_end_matches('%')
                    .parse::<f64>()
                    .context("请输入不透明度百分比")?;
                let angle_deg = self.fields[2]
                    .trim()
                    .parse::<f64>()
                    .context("请输入旋转角度")?;
                anyhow::ensure!(
                    (2.0..=100.0).contains(&opacity) && angle_deg.is_finite(),
                    "请检查不透明度和角度"
                );
                let font_size = self.fields[3]
                    .trim()
                    .parse::<f64>()
                    .context("请输入水印字号")?;
                anyhow::ensure!(
                    (6.0..=300.0).contains(&font_size),
                    "字号须在 6 至 300 磅之间"
                );
                Msg::Pdf(
                    id,
                    PdfMessage::ApplyTool(CopyTool::Watermark(wenlan_pdf::WatermarkOptions {
                        text: text.into(),
                        opacity: opacity / 100.,
                        angle_deg,
                        font_size,
                        ..Default::default()
                    })),
                )
            }
        })
    }
}
pub(super) const FIELD_IDS: [&str; 4] = [
    "wenlan-modal-input",
    "wenlan-modal-second",
    "wenlan-modal-third",
    "wenlan-modal-fourth",
];
impl Shell {
    pub(super) fn show_editor_form(&mut self, id: TabId, kind: Kind) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
        let fields = match (&self.tabs[i].body, kind) {
            (Body::Office(p), Kind::Bands) => {
                let (h, f) = p.word_bands().context("请选择 Word 文档")?;
                vec![h, f]
            }
            (Body::Office(p), Kind::Comment(cid)) => {
                anyhow::ensure!(cid.is_some() || !p.in_table(), "请选择要批注的正文段落");
                vec![match cid {
                    Some(id) => p.word_comment(id).context("批注已移除")?,
                    None => String::new(),
                }]
            }
            (Body::Pdf(_), Kind::Watermark) => {
                vec!["内部资料".into(), "22".into(), "45".into(), "48".into()]
            }
            (Body::Pdf(_), Kind::Encrypt) => vec![String::new(), String::new()],
            _ => return Ok(Task::none()),
        };
        self.show_modal(Modal::Editor(Form {
            id,
            kind,
            fields,
            error: None,
        }))
    }
    pub(super) fn submit_editor_form(&mut self, mut form: Form) -> Result<Task<Msg>> {
        match form.message() {
            Ok(message) => self.dispatch(message),
            Err(e) => {
                form.error = Some(e.to_string());
                self.show_modal(Modal::Editor(form))
            }
        }
    }
}
