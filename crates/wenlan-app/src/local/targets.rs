use super::*;
use std::io;
use wenlan_model::files::FileFormat;
use wenlan_storage::files::{OriginalChanged, valid_name};

pub fn file_name_with_extension(name: &str, extension: &str) -> Result<String> {
    let format = FileFormat::from_extension(extension).context("未知的文件格式")?;
    let extension = format.extension();
    ensure!(!name.trim().is_empty(), "请输入文件名");
    valid_name(name).context("文件名包含无效字符、保留名称，或以空格或点结尾")?;
    ensure!(
        !name.eq_ignore_ascii_case(&format!(".{extension}")),
        "请输入扩展名前的文件名"
    );
    let output = match Path::new(name).extension() {
        None => format!("{name}.{extension}"),
        Some(ext) if ext.eq_ignore_ascii_case(extension) => name.to_owned(),
        Some(_) => anyhow::bail!("所选文件类型与输入的文件名不一致，请使用 .{extension} 后缀"),
    };
    valid_name(&output).context("包含扩展名的文件名过长")?;
    Ok(output)
}

pub fn path_with_extension(path: &Path, extension: &str) -> Result<PathBuf> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("请输入文件名")?;
    Ok(path.with_file_name(file_name_with_extension(name, extension)?))
}

impl Local {
    pub fn save_to_target(&self, target: &SaveTarget, data: impl Read) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        let intent = center.prepare_selected_target(target, data)?;
        let id = center.publish(intent)?;
        center.open_recent(id)
    }

    pub fn save_bound_to_target(
        &mut self,
        binding: &mut DiskBinding,
        target: &SaveTarget,
        data: impl Read,
    ) -> Result<()> {
        self.store_draft(binding, data)?;
        let file = self
            .load_draft(binding)?
            .context("找不到本次修改，请重新保存")?;
        let center = self.db.file_center()?;
        let intent = center.prepare_selected_binding(
            target,
            binding.file.id,
            binding.doc,
            binding.revision,
            file,
        )?;
        center.publish(intent)?;
        self.acknowledge_publication(binding)
    }

    pub fn create_untitled(
        &self,
        directory: &Path,
        extension: &str,
        data: &[u8],
    ) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        let base = file_name_with_extension("未命名", extension)?;
        for number in 1u64.. {
            let name = if number == 1 {
                base.clone()
            } else {
                file_name_with_extension(&format!("未命名 ({number})"), extension)?
            };
            let path = directory.join(name);
            let intent = match center.prepare_new(&path, None, data) {
                Ok(intent) => intent,
                Err(e) if already_exists(&e) => continue,
                Err(e) => return Err(e),
            };
            match center.publish(intent) {
                Ok(id) => return center.open_recent(id),
                Err(e) if already_exists(&e) || e.is::<OriginalChanged>() => {
                    center.discard_pending(intent)?;
                }
                Err(e) => return Err(e),
            }
        }
        anyhow::bail!("无法分配新的未命名文件名")
    }
}

fn already_exists(e: &anyhow::Error) -> bool {
    e.downcast_ref::<io::Error>()
        .is_some_and(|io| io.kind() == io::ErrorKind::AlreadyExists)
}
