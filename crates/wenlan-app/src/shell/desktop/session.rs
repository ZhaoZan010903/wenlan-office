//! Profile-specific desktop preferences and normal-window session snapshots.
use super::super::*;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, io::Write};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AppTheme {
    #[default]
    Light,
    Dark,
    Warm,
}
impl AppTheme {
    pub const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::Warm];
    pub fn model(self) -> wenlan_model::drawing::Theme {
        use wenlan_model::drawing::Theme;
        match self {
            Self::Light => Theme::corporate_clean_light(),
            Self::Dark => Theme::corporate_dark(),
            Self::Warm => Theme::xuan_paper_warm(),
        }
    }
}
impl std::fmt::Display for AppTheme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Light => "明亮",
            Self::Dark => "墨夜",
            Self::Warm => "宣纸",
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    pub app_theme: AppTheme,
    pub smooth_motion: bool,
    pub remember_session: bool,
    #[serde(skip)]
    pub backup_before_save: bool,
    pub markdown_theme: String,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            app_theme: AppTheme::Light,
            smooth_motion: true,
            remember_session: true,
            backup_before_save: true,
            markdown_theme: "clear".into(),
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Preference {
    Theme(AppTheme),
    SmoothMotion(bool),
    RememberSession(bool),
    BackupBeforeSave(bool),
    MarkdownTheme(String),
}
impl Preferences {
    pub fn manuscript_theme(&self) -> wenlan_model::drawing::ManuscriptTheme {
        use wenlan_model::drawing::ManuscriptTheme::*;
        match self.markdown_theme.as_str() {
            "paper" => Paper,
            "academic" => Academic,
            "night" => Night,
            _ => Clear,
        }
    }
    pub fn read(profile: &Path) -> Self {
        fs::read(profile.join("desktop.prefs"))
            .or_else(|_| fs::read(profile.join("desktop-preferences.json")))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn change(profile: &Path, edit: impl FnOnce(&mut Self)) -> Result<Self> {
        fs::create_dir_all(profile)?;
        // Merge a single edited field with concurrent preferences from other windows.
        let guard = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(profile.join("desktop-preferences.lock"))?;
        guard.lock()?;
        let mut settings = Self::read(profile);
        edit(&mut settings);
        store(profile, "desktop.prefs", &settings)?;
        Ok(settings)
    }
}
fn store(profile: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    fs::create_dir_all(profile)?;
    let mut file = tempfile::NamedTempFile::new_in(profile)?;
    serde_json::to_writer(file.as_file_mut(), value)?;
    file.as_file_mut().flush()?;
    file.as_file().sync_all()?;
    file.persist(profile.join(name)).context("保存桌面偏好")?;
    Ok(())
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(crate) struct Session {
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub maximized: bool,
    pub placement: Option<[i32; 4]>,
    pub tabs: Vec<PathBuf>,
    pub active: Option<PathBuf>,
}
impl Session {
    pub fn read(profile: &Path) -> Self {
        fs::read(profile.join("desktop-session.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, profile: &Path) -> Result<()> {
        store(profile, "desktop-session.json", self)
    }
    pub fn geometry(&self) -> (iced::window::Position, iced::Size) {
        let pos = self
            .position
            .filter(|_| self.placement.is_none())
            .filter(|point| point.iter().all(|v| v.is_finite() && v.abs() < 32768.))
            .map(|[x, y]| iced::window::Position::Specific(iced::Point::new(x, y)))
            .unwrap_or(iced::window::Position::Centered);
        let size = self
            .size
            .filter(|[w, h]| (510.0..=16384.).contains(w) && (390.0..=16384.).contains(h))
            .map(|[w, h]| iced::Size::new(w, h))
            .unwrap_or(iced::Size::new(1380., 832.));
        (pos, size)
    }
}
