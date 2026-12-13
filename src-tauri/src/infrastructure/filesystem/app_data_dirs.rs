use crate::error::AppError;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

const DATA_ROOT_ENV: &str = "AI_STUDIO_DATA_ROOT";
const DATA_ROOT_POINTER_FILE: &str = "data_root.json";
const MIGRATION_OWNER_FILE: &str = ".ai-studio-migration-owner.json";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DataRootPointer {
    data_root: String,
}

pub fn pointer_file_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|base| base.join("AIStudio").join(DATA_ROOT_POINTER_FILE))
}

fn read_data_root_pointer(path: &Path) -> Result<Option<PathBuf>, AppError> {
    let Some(bytes) = read_optional_config(path)? else {
        return Ok(None);
    };
    let parsed: DataRootPointer = serde_json::from_slice(&bytes).map_err(|_| {
        AppError::initialization(format!(
            "数据目录配置损坏：{}。请恢复配置或找回原数据目录，不会切换到默认库。",
            path.display()
        ))
    })?;
    let root = PathBuf::from(parsed.data_root.trim());
    if !root.is_absolute() {
        return Err(AppError::initialization(format!(
            "数据目录配置不是绝对路径：{}。不会切换到默认库。",
            path.display()
        )));
    }
    Ok(Some(root))
}

fn read_optional_config(path: &Path) -> Result<Option<Vec<u8>>, AppError> {
    // Only an actually absent directory entry stands for no configuration.
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(meta) if meta.kind() == ErrorKind::NotFound => Ok(None),
            _ => Err(AppError::initialization(format!(
                "无法读取数据配置 {}：{error}",
                path.display()
            ))),
        },
        Err(error) => Err(AppError::initialization(format!(
            "无法读取数据配置 {}：{error}",
            path.display()
        ))),
    }
}

pub fn read_persisted_data_root() -> Option<PathBuf> {
    read_data_root_pointer(&pointer_file_path()?).ok().flatten()
}

pub fn write_persisted_data_root(target: &Path) -> Result<(), AppError> {
    if !target.is_absolute() {
        return Err(AppError::invalid_input("数据目录必须是绝对路径。"));
    }
    require_database(target)?;
    let pointer =
        pointer_file_path().ok_or_else(|| AppError::filesystem("无法定位本地数据指针目录。"))?;
    atomic_json(
        &pointer,
        &DataRootPointer {
            data_root: target.to_string_lossy().into_owned(),
        },
    )
}

fn atomic_json(path: &Path, value: &impl Serialize) -> Result<(), AppError> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| AppError::filesystem("配置目录不可用"))?;
    fs::create_dir_all(parent).map_err(|e| AppError::filesystem(e.to_string()))?;
    let temporary = parent.join(format!(".data-root-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|e| AppError::filesystem(e.to_string()))?;
        let bytes = serde_json::to_vec(value).map_err(|e| AppError::internal(e.to_string()))?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| AppError::filesystem(e.to_string()))?;
        drop(file);
        crate::infrastructure::settings::replace_settings_file(&temporary, path)
            .map_err(|e| AppError::filesystem(e.to_string()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MigrationPhase {
    #[default]
    Legacy,
    BeforePublish,
    Publishing,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PendingMigration {
    source: PathBuf,
    target: PathBuf,
    #[serde(default)]
    operation_id: Option<uuid::Uuid>,
    #[serde(default)]
    phase: MigrationPhase,
}

impl PendingMigration {
    fn owned_by_same_operation(&self, other: &Self) -> bool {
        self.operation_id.is_some()
            && self.operation_id == other.operation_id
            && self.source == other.source
            && self.target == other.target
    }
}
fn migration_pointer() -> Option<PathBuf> {
    pointer_file_path().map(|p| p.with_file_name("data_root_migration.json"))
}

pub fn pending_data_root() -> Option<PathBuf> {
    let request: PendingMigration =
        serde_json::from_slice(&fs::read(migration_pointer()?).ok()?).ok()?;
    Some(request.target)
}

fn validate_migration_target(source: &Path, target: &Path) -> Result<(), AppError> {
    if !target.is_absolute() || !source.is_absolute() {
        return Err(AppError::invalid_input("迁移目录必须为绝对路径"));
    }
    if target.exists() {
        return Err(AppError::invalid_input(
            "目标 AIStudioData 已存在，请选择没有同名数据目录的位置。",
        ));
    }
    let parent = target
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .ok_or_else(|| AppError::invalid_input("迁移目标目录不可用"))?;
    let source = source
        .canonicalize()
        .map_err(|_| AppError::filesystem("当前数据目录不可用"))?;
    if parent.starts_with(&source) {
        return Err(AppError::invalid_input("不能迁移到当前数据目录内部"));
    }
    Ok(())
}

static DATA_ROOT_SETTINGS: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_data_root_settings() -> Result<std::sync::MutexGuard<'static, ()>, AppError> {
    DATA_ROOT_SETTINGS
        .lock()
        .map_err(|_| AppError::filesystem("存储配置暂不可用，请重启。"))
}

pub fn schedule_data_root_migration(source: &Path, target: &Path) -> Result<(), AppError> {
    if std::env::var_os(DATA_ROOT_ENV).is_some_and(|v| !v.is_empty()) {
        return Err(AppError::invalid_input(
            "环境变量指定数据目录时不能安排迁移",
        ));
    }
    validate_migration_target(source, target)?;
    let _settings = lock_data_root_settings()?;
    if let Some(active) = pointer_file_path()
        .as_deref()
        .map(read_data_root_pointer)
        .transpose()?
        .flatten()
    {
        if !canonical_paths_match(source, &active) {
            return Err(AppError::invalid_input(
                "待重启的数据目录已经变更，请先重启。",
            ));
        }
    }
    let pointer = migration_pointer().ok_or_else(|| AppError::filesystem("无法定位迁移配置"))?;
    if read_optional_config(&pointer)?.is_some() {
        return Err(AppError::invalid_input("已有待迁移操作，请先处理原操作。"));
    }
    atomic_json(
        &pointer,
        &PendingMigration {
            source: source.to_owned(),
            target: target.to_owned(),
            operation_id: Some(uuid::Uuid::new_v4()),
            phase: MigrationPhase::BeforePublish,
        },
    )
}

/// Called only during startup, before the application opens its database or services.
pub async fn complete_pending_data_root_migration(current: &Path) -> Result<PathBuf, AppError> {
    if std::env::var_os(DATA_ROOT_ENV).is_some_and(|v| !v.is_empty()) {
        return Ok(current.to_owned());
    }
    let Some(pointer) = migration_pointer() else {
        return Ok(current.to_owned());
    };
    complete_migration_at(current, &pointer).await
}

struct OwnedMigrationStaging(PathBuf);
impl Drop for OwnedMigrationStaging {
    fn drop(&mut self) {
        let (Ok(meta), Some(parent)) = (fs::symlink_metadata(&self.0), self.0.parent()) else {
            return;
        };
        let (Ok(owned), Ok(parent)) = (self.0.canonicalize(), parent.canonicalize()) else {
            return;
        };
        if meta.is_dir()
            && !meta.file_type().is_symlink()
            && owned.parent() == Some(parent.as_path())
            && owned
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".ai-studio-migration-"))
        {
            let _ = fs::remove_dir_all(owned);
        }
    }
}

fn read_pending_migration(pointer: &Path) -> Result<Option<PendingMigration>, AppError> {
    read_optional_config(pointer)?
        .map(|bytes| {
            serde_json::from_slice(&bytes).map_err(|_| {
                AppError::initialization(format!(
                    "数据目录迁移配置损坏：{}。请核对原目录后恢复配置。",
                    pointer.display()
                ))
            })
        })
        .transpose()
}

async fn complete_migration_at(current: &Path, pointer: &Path) -> Result<PathBuf, AppError> {
    let Some(mut request) = read_pending_migration(pointer)? else {
        return Ok(current.to_owned());
    };
    if !request.source.is_absolute() || !request.target.is_absolute() {
        return Err(AppError::invalid_input("迁移目录必须为绝对路径"));
    }
    // The active pointer was already committed, but cleaning up the journal was interrupted.
    if canonical_paths_match(current, &request.target) {
        require_database(current)?;
        let _ = fs::remove_file(pointer);
        let _ = fs::remove_file(current.join(MIGRATION_OWNER_FILE));
        return Ok(current.to_owned());
    }
    if !canonical_paths_match(current, &request.source) {
        return Err(AppError::invalid_input(
            "当前数据目录与迁移记录中的源目录不一致。",
        ));
    }
    require_database(current)?;
    if fs::symlink_metadata(&request.target).is_ok() {
        let owner = read_optional_config(&request.target.join(MIGRATION_OWNER_FILE))?
            .and_then(|bytes| serde_json::from_slice::<PendingMigration>(&bytes).ok());
        if !owner
            .as_ref()
            .is_some_and(|owner| request.owned_by_same_operation(owner))
        {
            return Err(AppError::initialization(format!(
                "迁移目标 {} 已存在，但无法确认由本次迁移创建。不会覆盖或切换数据库。",
                request.target.display()
            )));
        }
        return publish_active_pointer(pointer, request).await;
    }
    validate_migration_target(current, &request.target)?;
    // An unavailable disk is not evidence that a legacy or publishing request
    // never finished. Only return to the pre-publish stage on a reachable
    // destination whose target is confirmed absent.
    if !matches!(fs::symlink_metadata(&request.target), Err(error) if error.kind() == ErrorKind::NotFound)
    {
        return Err(AppError::filesystem(
            "无法确认目标目录状态；不会切换数据库。",
        ));
    }
    if request.phase != MigrationPhase::BeforePublish || request.operation_id.is_none() {
        request.operation_id = Some(uuid::Uuid::new_v4());
        request.phase = MigrationPhase::BeforePublish;
        atomic_json(pointer, &request)?;
    }
    if let Some((free, _)) = disk_space_bytes(&request.target) {
        if free < directory_size_bytes(current).saturating_add(256 * 1024 * 1024) {
            return Err(AppError::filesystem(
                "目标磁盘空间不足。原数据未改动，请腾出空间后重新启动。",
            ));
        }
    }
    // A new owned staging directory prevents partial copies or existing destination overwrites.
    let staging = request
        .target
        .parent()
        .ok_or_else(|| AppError::filesystem("目标迁移目录路径无效"))?
        .join(format!(".ai-studio-migration-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging).map_err(|e| AppError::filesystem(e.to_string()))?;
    let _owned_staging = OwnedMigrationStaging(staging.clone());
    for name in ["projects", "workflow_library", "config", "backups"] {
        let source = current.join(name);
        if source.exists() {
            copy_migration_directory(&source, &staging.join(name))?;
        }
    }
    crate::infrastructure::database::snapshot_database_file(
        &current.join("app.db"),
        &staging.join("app.db"),
    )
    .await?;
    crate::infrastructure::database::rebase_migration_paths(
        &staging.join("app.db"),
        current,
        &request.target,
    )
    .await?;
    require_database(&staging)?;
    // Publish intent is durable *before* a copy can become visible at the
    // destination. An unplugged target after this point cannot be cancelled.
    if !matches!(fs::symlink_metadata(&request.target), Err(error) if error.kind() == ErrorKind::NotFound)
    {
        return Err(AppError::filesystem(
            "目标目录已出现或无法访问，已停止迁移以保护现有数据",
        ));
    }
    request.phase = MigrationPhase::Publishing;
    atomic_json(&staging.join(MIGRATION_OWNER_FILE), &request)?;
    atomic_json(pointer, &request)?;
    // Publish the complete owned directory in one same-volume rename.
    fs::rename(&staging, &request.target).map_err(|e| AppError::filesystem(e.to_string()))?;
    publish_active_pointer(pointer, request).await
}

fn canonical_paths_match(left: &Path, right: &Path) -> bool {
    left.canonicalize()
        .ok()
        .zip(right.canonicalize().ok())
        .is_some_and(|(left, right)| left == right)
}

async fn publish_active_pointer(
    pointer: &Path,
    request: PendingMigration,
) -> Result<PathBuf, AppError> {
    require_database(&request.target)?;
    crate::infrastructure::database::pool::validate_startup_database(
        &request.target.join("app.db"),
        true,
    )
    .await?;
    let active_pointer = pointer.with_file_name(DATA_ROOT_POINTER_FILE);
    atomic_json(
        &active_pointer,
        &DataRootPointer {
            data_root: request.target.to_string_lossy().into_owned(),
        },
    )
    .map_err(|error| AppError::initialization(format!(
        "迁移已复制到 {}，但无法写入活动配置 {}。原库和副本均保留，请修复权限后重新启动以完成切换：{}",
        request.target.display(), active_pointer.display(), error.message
    )))?;
    let _ = fs::remove_file(pointer);
    let _ = fs::remove_file(request.target.join(MIGRATION_OWNER_FILE));
    Ok(request.target)
}

fn copy_migration_directory(source: &Path, target: &Path) -> Result<(), AppError> {
    fs::create_dir(target).map_err(|e| AppError::filesystem(e.to_string()))?;
    for entry in fs::read_dir(source).map_err(|e| AppError::filesystem(e.to_string()))? {
        let entry = entry.map_err(|e| AppError::filesystem(e.to_string()))?;
        let kind = entry
            .file_type()
            .map_err(|e| AppError::filesystem(e.to_string()))?;
        if kind.is_symlink() {
            return Err(AppError::filesystem(
                "数据目录包含链接，已停止迁移以避免遗漏素材",
            ));
        }
        if kind.is_dir() {
            copy_migration_directory(&entry.path(), &target.join(entry.file_name()))?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target.join(entry.file_name()))
                .map_err(|e| AppError::filesystem(e.to_string()))?;
        }
    }
    Ok(())
}

async fn cancellable_migration_at(
    current: &Path,
    pointer: &Path,
) -> Result<Option<PendingMigration>, AppError> {
    let Some(request) = read_pending_migration(pointer)? else {
        return Ok(None);
    };
    if request.phase != MigrationPhase::BeforePublish
        || request.operation_id.is_none()
        || !canonical_paths_match(current, &request.source)
    {
        return Err(AppError::initialization(
            "无法确认迁移尚未发布。请重新连接目标磁盘后重试；不会切回原库。",
        ));
    }
    crate::infrastructure::database::pool::validate_startup_database(
        &current.join("app.db"),
        false,
    )
    .await?;
    Ok(Some(request))
}

pub async fn can_cancel_pending_data_root_migration(current: &Path) -> bool {
    let Some(pointer) = migration_pointer() else {
        return false;
    };
    matches!(
        cancellable_migration_at(current, &pointer).await,
        Ok(Some(_))
    )
}

pub async fn cancel_pending_data_root_migration(current: &Path) -> Result<(), AppError> {
    if let Some(pointer) = migration_pointer() {
        cancel_migration_at(current, &pointer).await?;
    }
    Ok(())
}

async fn cancel_migration_at(current: &Path, pointer: &Path) -> Result<(), AppError> {
    if let Some(request) = cancellable_migration_at(current, pointer).await? {
        let _settings = lock_data_root_settings()?;
        if read_pending_migration(pointer)?.as_ref() != Some(&request) {
            return Err(AppError::initialization("迁移记录已改变，请重新检查。"));
        }
        fs::remove_file(pointer)
            .map_err(|error| AppError::filesystem(format!("取消待迁移任务失败：{error}")))?;
    }
    Ok(())
}

pub async fn clear_persisted_data_root(default_root: &Path) -> Result<(), AppError> {
    if std::env::var_os(DATA_ROOT_ENV).is_some_and(|v| !v.is_empty()) {
        return Err(AppError::invalid_input(
            "环境变量指定数据目录时不能切换数据库。",
        ));
    }
    let pending = migration_pointer().ok_or_else(|| AppError::filesystem("无法定位迁移配置。"))?;
    if read_optional_config(&pending)?.is_some() {
        return Err(AppError::invalid_input("仍有待迁移操作，请先单独处理。"));
    }
    crate::infrastructure::database::pool::validate_startup_database(
        &default_root.join("app.db"),
        true,
    )
    .await
    .map_err(|_| {
        AppError::invalid_input("默认目录没有可用的旧库。请使用数据迁移，不会创建空库。")
    })?;
    let pointer =
        pointer_file_path().ok_or_else(|| AppError::filesystem("无法定位活动数据配置。"))?;
    // Persist the exact validated database rather than enabling first-run discovery
    // if its files disappear between confirmation and the next launch.
    let _settings = lock_data_root_settings()?;
    if read_optional_config(&pending)?.is_some() {
        return Err(AppError::invalid_input("迁移状态已变更，请先处理。"));
    }
    atomic_json(
        &pointer,
        &DataRootPointer {
            data_root: default_root.to_string_lossy().into_owned(),
        },
    )
}

pub struct StartupDataRoot {
    pub path: PathBuf,
    pub allow_database_creation: bool,
}

pub fn resolve_data_root(default_root: PathBuf) -> Result<StartupDataRoot, AppError> {
    let pointer = pointer_file_path();
    resolve_data_root_at(
        default_root,
        std::env::var_os(DATA_ROOT_ENV),
        pointer.as_deref(),
    )
}

fn resolve_data_root_at(
    default_root: PathBuf,
    override_value: Option<OsString>,
    pointer: Option<&Path>,
) -> Result<StartupDataRoot, AppError> {
    if let Some(value) = override_value.filter(|value| !value.is_empty()) {
        let path = resolve_data_root_from(Some(value)).ok_or_else(|| {
            AppError::initialization("AI_STUDIO_DATA_ROOT 必须是绝对路径；不会改用其他数据库。")
        })?;
        return fresh_or_existing_root(path);
    }
    let pointer = pointer.ok_or_else(|| AppError::initialization("无法定位数据目录配置。"))?;
    if let Some(path) = read_data_root_pointer(pointer)? {
        require_database(&path)?;
        return Ok(StartupDataRoot {
            path,
            allow_database_creation: false,
        });
    }
    fresh_or_existing_root(default_root)
}

fn fresh_or_existing_root(path: PathBuf) -> Result<StartupDataRoot, AppError> {
    if database_exists(&path)? {
        return Ok(StartupDataRoot {
            path,
            allow_database_creation: false,
        });
    }
    // Do not reinitialize a directory whose database is missing but project data survives.
    for name in ["app.db-wal", "app.db-shm"] {
        match fs::symlink_metadata(path.join(name)) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => return Err(missing_database(&path)),
        }
    }
    for name in ["projects", "backups"] {
        let has_data = match fs::read_dir(path.join(name)) {
            Ok(mut entries) => entries.next().is_some(),
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(_) => true,
        };
        if has_data {
            return Err(missing_database(&path));
        }
    }
    Ok(StartupDataRoot {
        path,
        allow_database_creation: true,
    })
}

fn missing_database(root: &Path) -> AppError {
    AppError::initialization(format!(
        "找不到数据目录 {} 中的 app.db。请连接原磁盘或从备份找回数据库；不会新建空库。",
        root.display()
    ))
}

fn require_database(root: &Path) -> Result<(), AppError> {
    if database_exists(root)? {
        Ok(())
    } else {
        Err(missing_database(root))
    }
}

fn database_exists(root: &Path) -> Result<bool, AppError> {
    let path = root.join("app.db");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Ok(meta) if meta.is_file() => {}
        _ => {
            return Err(AppError::initialization(format!(
                "无法访问数据库文件 {}。",
                path.display()
            )))
        }
    }
    let mut header = [0u8; 16];
    fs::File::open(&path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|e| AppError::initialization(format!("无法读取数据库 {}：{e}", path.display())))?;
    if &header != b"SQLite format 3\0" {
        return Err(AppError::initialization(format!(
            "{} 不是有效的 SQLite 数据库。",
            path.display()
        )));
    }
    Ok(true)
}

/// Query free and total bytes on the filesystem containing `path`.
#[cfg(windows)]
pub fn disk_space_bytes(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut existing = path;
    while !existing.exists() {
        existing = existing.parent()?;
    }
    let wide: Vec<u16> = existing
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_bytes_available = 0u64;
    let mut total_bytes = 0u64;
    let mut total_free_bytes = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_bytes_available,
            &mut total_bytes,
            &mut total_free_bytes,
        )
    };
    if ok != 0 {
        Some((free_bytes_available, total_bytes))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn disk_space_bytes(_path: &Path) -> Option<(u64, u64)> {
    None
}

pub fn directory_size_bytes(path: &Path) -> u64 {
    fn walk(dir: &Path, depth: usize) -> u64 {
        if depth > 24 {
            return 0;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut total = 0u64;
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() && !meta.file_type().is_symlink() {
                total = total.saturating_add(walk(&entry.path(), depth + 1));
            }
        }
        total
    }
    if path.is_file() {
        return fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    walk(path, 0)
}

fn resolve_data_root_from(value: Option<OsString>) -> Option<PathBuf> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppDataDirs {
    pub root: PathBuf,
    pub database: PathBuf,
    pub projects: PathBuf,
    pub workflow_library: PathBuf,
    pub workflow_staging: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    pub config: PathBuf,
}

impl AppDataDirs {
    pub fn initialize(root: PathBuf) -> Result<Self, AppError> {
        let directories = Self {
            database: root.join("app.db"),
            projects: root.join("projects"),
            workflow_library: root.join("workflow_library"),
            workflow_staging: root.join("workflow_staging"),
            cache: root.join("cache"),
            logs: root.join("logs"),
            config: root.join("config"),
            root,
        };

        for (name, path) in [
            ("root", directories.root.as_path()),
            ("projects", directories.projects.as_path()),
            ("workflow_library", directories.workflow_library.as_path()),
            ("workflow_staging", directories.workflow_staging.as_path()),
            ("cache", directories.cache.as_path()),
            ("config", directories.config.as_path()),
        ] {
            fs::create_dir_all(path)
                .map_err(|_| AppError::filesystem(format!("failed to create {name} directory")))?;
        }

        if let Err(error) = fs::create_dir_all(&directories.logs) {
            tracing::warn!(
                directory = "logs",
                error_type = std::any::type_name_of_val(&error),
                "persistent logging directory is unavailable"
            );
        }

        Ok(directories)
    }
}

#[cfg(test)]
mod tests {
    use super::{resolve_data_root_at, resolve_data_root_from, AppDataDirs};
    use std::ffi::OsString;
    use std::path::PathBuf;
    use tempfile::tempdir;

    #[test]
    fn app_data_dirs_construct_expected_paths() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let root = temporary_directory.path().join("AIStudioData");

        let directories =
            AppDataDirs::initialize(root.clone()).expect("data dirs should initialize");

        assert_eq!(directories.root, root);
        assert_eq!(directories.database, root.join("app.db"));
        assert_eq!(directories.projects, root.join("projects"));
        assert_eq!(directories.workflow_library, root.join("workflow_library"));
        assert_eq!(directories.workflow_staging, root.join("workflow_staging"));
        assert_eq!(directories.cache, root.join("cache"));
        assert_eq!(directories.logs, root.join("logs"));
        assert_eq!(directories.config, root.join("config"));
    }

    #[test]
    fn app_data_dirs_create_runtime_directories() {
        let temporary_directory = tempdir().expect("temporary directory should be created");
        let directories = AppDataDirs::initialize(temporary_directory.path().join("AIStudioData"))
            .expect("data dirs should initialize");

        assert!(directories.root.is_dir());
        assert!(directories.projects.is_dir());
        assert!(directories.workflow_library.is_dir());
        assert!(directories.workflow_staging.is_dir());
        assert!(directories.cache.is_dir());
        assert!(directories.logs.is_dir());
        assert!(directories.config.is_dir());
        assert!(!directories.database.exists());
    }

    #[test]
    fn data_root_override_accepts_only_non_empty_absolute_paths() {
        #[cfg(windows)]
        let override_root = PathBuf::from(r"C:\isolated\AIStudioData");
        #[cfg(not(windows))]
        let override_root = PathBuf::from("/isolated/AIStudioData");

        assert_eq!(
            resolve_data_root_from(Some(override_root.as_os_str().to_os_string())),
            Some(override_root.clone())
        );
        assert_eq!(resolve_data_root_from(Some(OsString::new())), None);
        assert_eq!(
            resolve_data_root_from(Some(OsString::from("relative-data-root"))),
            None
        );
        assert_eq!(resolve_data_root_from(None), None);
    }
    #[tokio::test]
    async fn configured_roots_never_fall_back_or_create_a_missing_database() {
        let temp = tempdir().unwrap();
        let default = temp.path().join("default");
        let selected = temp.path().join("selected");
        let pointer = temp.path().join(super::DATA_ROOT_POINTER_FILE);
        let resolve = || resolve_data_root_at(default.clone(), None, Some(&pointer));

        assert!(resolve().unwrap().allow_database_creation);
        let default_dirs = AppDataDirs::initialize(default.clone()).unwrap();
        let pool = crate::infrastructure::database::initialize(&default_dirs.database)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE default_marker (id INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        std::fs::write(&pointer, b"{bad").unwrap();
        assert!(resolve().is_err());
        std::fs::remove_file(&pointer).unwrap();
        std::fs::create_dir(&pointer).unwrap();
        assert!(resolve().is_err());
        std::fs::remove_dir(&pointer).unwrap();

        super::atomic_json(
            &pointer,
            &super::DataRootPointer {
                data_root: "relative".into(),
            },
        )
        .unwrap();
        assert!(resolve().is_err());
        super::atomic_json(
            &pointer,
            &super::DataRootPointer {
                data_root: selected.to_str().unwrap().into(),
            },
        )
        .unwrap();
        std::fs::create_dir(&selected).unwrap();
        assert!(resolve().is_err());
        assert!(!selected.join("app.db").exists());

        let pool = crate::infrastructure::database::initialize(&selected.join("app.db"))
            .await
            .unwrap();
        sqlx::query("CREATE TABLE selected_marker (id INTEGER)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let startup = resolve().unwrap();
        assert_eq!(startup.path, selected);
        assert!(!startup.allow_database_creation);
        let pool = crate::infrastructure::database::pool::initialize_with_creation_policy(
            &startup.path.join("app.db"),
            startup.allow_database_creation,
        )
        .await
        .unwrap();
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='selected_marker'"
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
            1
        );
        pool.close().await;
        assert_eq!(
            resolve_data_root_at(
                default.clone(),
                Some(default.as_os_str().to_owned()),
                Some(&pointer),
            )
            .unwrap()
            .path,
            default
        );
    }

    #[tokio::test]
    async fn pending_migration_copies_latest_wal_and_config_only_at_startup() {
        let temp = tempdir().unwrap();
        let source = temp.path().join("old");
        let target = temp.path().join("new");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(source.join("config")).unwrap();
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(source.join("app.db"))
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE evidence (value TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE projects (root_path TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE assets (storage_path TEXT, thumbnail_path TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::raw_sql("CREATE TABLE workflow_versions (id TEXT); CREATE TABLE recipes (id TEXT);")
            .execute(&pool)
            .await
            .unwrap();
        std::fs::create_dir_all(source.join("projects/p/assets")).unwrap();
        std::fs::write(
            source.join("projects/p/assets/video.mp4"),
            b"video evidence",
        )
        .unwrap();
        sqlx::query("INSERT INTO projects VALUES (?)")
            .bind(source.join("projects/p").to_string_lossy().as_ref())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO assets VALUES (?,NULL)")
            .bind(
                source
                    .join("projects/p/assets/video.mp4")
                    .to_string_lossy()
                    .as_ref(),
            )
            .execute(&pool)
            .await
            .unwrap();
        let pointer = temp.path().join("data_root_migration.json");
        super::atomic_json(
            &pointer,
            &super::PendingMigration {
                source: source.clone(),
                target: target.clone(),
                operation_id: None,
                phase: super::MigrationPhase::Legacy,
            },
        )
        .unwrap();
        assert!(!target.exists());
        sqlx::query("INSERT INTO evidence VALUES ('edited-after-scheduling')")
            .execute(&pool)
            .await
            .unwrap();
        std::fs::write(source.join("config/settings.json"), b"latest config").unwrap();
        // Deny active-pointer replacement after the staging folder has been published.
        let active_pointer = pointer.with_file_name(super::DATA_ROOT_POINTER_FILE);
        std::fs::create_dir(&active_pointer).unwrap();
        let error = super::complete_migration_at(&source, &pointer)
            .await
            .unwrap_err();
        assert!(error.message.contains("但无法写入活动配置"), "{error:?}");
        assert!(target.join("app.db").is_file());
        assert!(pointer.is_file());
        assert!(target.join(super::MIGRATION_OWNER_FILE).is_file());
        std::fs::remove_dir(&active_pointer).unwrap();

        let migrated = super::complete_migration_at(&source, &pointer)
            .await
            .unwrap();
        assert_eq!(
            super::read_data_root_pointer(&active_pointer).unwrap(),
            Some(target.clone())
        );
        assert!(!target.join(super::MIGRATION_OWNER_FILE).exists());
        assert_eq!(migrated, target);
        assert!(!pointer.exists());
        let copied = sqlx::sqlite::SqlitePoolOptions::new()
            .connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(target.join("app.db")))
            .await
            .unwrap();
        let value: String = sqlx::query_scalar("SELECT value FROM evidence")
            .fetch_one(&copied)
            .await
            .unwrap();
        assert_eq!(value, "edited-after-scheduling");
        let asset_path: String = sqlx::query_scalar("SELECT storage_path FROM assets")
            .fetch_one(&copied)
            .await
            .unwrap();
        assert_eq!(
            std::path::PathBuf::from(asset_path),
            target.join("projects/p/assets/video.mp4")
        );
        assert_eq!(
            std::fs::read(target.join("projects/p/assets/video.mp4")).unwrap(),
            b"video evidence"
        );
        let original: String = sqlx::query_scalar("SELECT root_path FROM projects")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            std::path::PathBuf::from(original),
            source.join("projects/p")
        );

        assert_eq!(
            std::fs::read(target.join("config/settings.json")).unwrap(),
            b"latest config"
        );
        assert!(source.join("app.db").exists());
        copied.close().await;
        pool.close().await;
    }

    #[tokio::test]
    async fn unavailable_target_can_only_cancel_when_journal_proves_not_published() {
        let temp = tempdir().unwrap();
        let source = temp.path().join("source");
        let parent = temp.path().join("removable");
        let target = parent.join("AIStudioData");
        let journal = temp.path().join("data_root_migration.json");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&parent).unwrap();
        let pool = crate::infrastructure::database::initialize(&source.join("app.db"))
            .await
            .unwrap();
        pool.close().await;
        let mut request = super::PendingMigration {
            source: source.clone(),
            target: target.clone(),
            operation_id: Some(uuid::Uuid::new_v4()),
            phase: super::MigrationPhase::BeforePublish,
        };
        super::atomic_json(&journal, &request).unwrap();
        std::fs::remove_dir(&parent).unwrap();
        assert!(super::complete_migration_at(&source, &journal)
            .await
            .is_err());
        assert!(super::cancellable_migration_at(&source, &journal)
            .await
            .unwrap()
            .is_some());
        for phase in [
            super::MigrationPhase::Legacy,
            super::MigrationPhase::Publishing,
        ] {
            request.phase = phase;
            super::atomic_json(&journal, &request).unwrap();
            assert!(super::cancel_migration_at(&source, &journal).await.is_err());
            assert!(journal.is_file());
        }
        request.phase = super::MigrationPhase::BeforePublish;
        super::atomic_json(&journal, &request).unwrap();
        super::cancel_migration_at(&source, &journal).await.unwrap();
        assert_eq!(
            super::complete_migration_at(&source, &journal)
                .await
                .unwrap(),
            source
        );
        assert!(source.join("app.db").is_file());
        assert!(!target.exists());
    }

    #[test]
    fn migration_refuses_existing_or_nested_destinations_without_touching_them() {
        let temp = tempdir().unwrap();
        let source = temp.path().join("old");
        let target = temp.path().join("existing");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("app.db"), b"unrelated existing data").unwrap();
        assert!(super::validate_migration_target(&source, &target).is_err());
        assert!(super::validate_migration_target(&source, &source.join("nested")).is_err());
        assert_eq!(
            std::fs::read(target.join("app.db")).unwrap(),
            b"unrelated existing data"
        );
    }
    #[tokio::test]
    async fn failed_migration_keeps_original_pointer_and_cleans_only_owned_staging() {
        let temp = tempdir().unwrap();
        let source = temp.path().join("old");
        let target = temp.path().join("new");
        std::fs::create_dir(&source).unwrap();
        let pool = crate::infrastructure::database::initialize(&source.join("app.db"))
            .await
            .unwrap();
        pool.close().await;
        std::fs::write(source.join("projects"), b"invalid directory").unwrap();
        let pointer = temp.path().join("data_root_migration.json");
        super::atomic_json(
            &pointer,
            &super::PendingMigration {
                source: source.clone(),
                target: target.clone(),
                operation_id: None,
                phase: super::MigrationPhase::Legacy,
            },
        )
        .unwrap();
        assert!(super::complete_migration_at(&source, &pointer)
            .await
            .is_err());
        assert!(!target.exists());
        assert!(pointer.exists());
        assert!(source.join("projects").is_file());
        assert!(std::fs::read_dir(temp.path()).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".ai-studio-migration-")));
    }
}
