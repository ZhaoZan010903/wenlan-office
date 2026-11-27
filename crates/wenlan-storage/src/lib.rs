//! Local transactional storage, recoverable disk writes and offline format conversion.
pub mod conversion;
pub mod database;
pub mod files;
pub mod markdown_assets;
pub mod migration;
pub mod search;

/// Opens the generation last published by migration, or the initial local
/// database for a new profile. Resource paths are relative to the database.
pub fn open_profile(profile: &std::path::Path) -> anyhow::Result<database::Database> {
    std::fs::create_dir_all(profile)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(profile.join(".migration.lock"))?;
    lock.lock_shared()?;
    let path =
        migration::active_workspace(profile)?.unwrap_or_else(|| profile.join("workspace.sqlite"));
    let mut db = database::Database::open(path)?;
    db.profile_home = dunce::canonicalize(profile)?;
    Ok(db)
}
