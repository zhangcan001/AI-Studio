mod app_data_dirs;
mod asset_store;
mod project_directory_store;
mod workflow_library;
mod workflow_package_store;

pub use app_data_dirs::{
    can_cancel_pending_data_root_migration, cancel_pending_data_root_migration,
    clear_persisted_data_root, complete_pending_data_root_migration, directory_size_bytes,
    disk_space_bytes, pending_data_root, read_persisted_data_root, resolve_data_root,
    schedule_data_root_migration, write_persisted_data_root, AppDataDirs,
};
pub fn available_disk_bytes(path: &std::path::Path) -> Option<u64> {
    disk_space_bytes(path).map(|(free, _)| free)
}
pub use asset_store::FileSystemAssetStore;
pub use project_directory_store::FileSystemProjectDirectoryStore;
pub use workflow_library::FileSystemWorkflowLibrarySource;
pub use workflow_package_store::FileSystemWorkflowPackageStore;

mod workflow_draft_store;
pub use workflow_draft_store::FileSystemWorkflowDraftStore;

mod workflow_file_store;
pub use workflow_file_store::FileSystemWorkflowFileStore;
