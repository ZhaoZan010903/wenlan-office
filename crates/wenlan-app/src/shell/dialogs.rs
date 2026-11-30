use super::*;
use wenlan_app::local::{DialogKind, SaveTarget, Selection};

pub(super) type OnSelection = Box<dyn FnOnce(&mut Shell, Selection) -> Result<Task<Msg>>>;

impl Shell {
    fn ask(&mut self, kind: DialogKind, selected: OnSelection) -> Result<Task<Msg>> {
        if self.on_selection.is_some() {
            return Ok(Task::none());
        }
        self.focus(false)?;
        self.on_selection = Some(selected);
        let result = self.dialogs.choose(self.desktop.hwnd, kind);
        Ok(Task::perform(
            async move {
                Delivery::new(
                    result
                        .await
                        .map_err(|e| format!("无法使用系统文件窗口\n{e:#}")),
                )
            },
            Msg::DialogFinished,
        ))
    }

    pub(super) fn pick_path(
        &mut self,
        kind: DialogKind,
        selected: impl FnOnce(&mut Shell, PathBuf) -> Result<Task<Msg>> + 'static,
    ) -> Result<Task<Msg>> {
        self.ask(
            kind,
            Box::new(move |shell, reply| match reply {
                Selection::Path(path) => selected(shell, path),
                Selection::Save(_) => bail!("系统窗口返回了错误的文件类型"),
            }),
        )
    }

    pub(super) fn pick_save(
        &mut self,
        suggested: String,
        selected: impl FnOnce(&mut Shell, SaveTarget) -> Result<Task<Msg>> + 'static,
    ) -> Result<Task<Msg>> {
        self.ask(
            DialogKind::Save(suggested),
            Box::new(move |shell, reply| match reply {
                Selection::Save(target) => selected(shell, target),
                Selection::Path(_) => bail!("系统窗口未确认保存位置"),
            }),
        )
    }

    pub(super) fn dialog_finished(
        &mut self,
        reply: Delivery<JobResult<Option<Selection>>>,
    ) -> Result<Task<Msg>> {
        let Some(result) = reply.take() else {
            return Ok(Task::none());
        };
        let Some(selected) = self.on_selection.take() else {
            return Ok(Task::none());
        };
        self.focus(self.writer_present() && self.modal.is_none())?;
        let next = match result {
            Ok(Some(item)) => selected(self, item),
            Ok(None) => {
                self.desktop.pending_images = None;
                self.closing = false;
                self.interactions.close_queue.clear();
                return Ok(Task::none());
            }
            Err(error) => Err(anyhow::Error::msg(error)),
        };
        if next.is_err() {
            self.desktop.pending_images = None;
            self.closing = false;
            self.interactions.close_queue.clear();
        }
        next
    }
}
