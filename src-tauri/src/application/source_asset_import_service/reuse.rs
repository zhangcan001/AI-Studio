//! Content-based external source reuse. No path or digest crosses IPC.
use super::*;
use std::collections::{BTreeSet, HashMap};

#[derive(Debug)]
pub struct SourceImportItem {
    pub index: usize,
    pub display_name: String,
    pub outcome: SourceImportOutcome,
}

#[derive(Debug)]
pub enum SourceImportOutcome {
    Imported(Asset),
    Reused(Asset),
    Failed { code: &'static str, message: String },
}

struct Candidate {
    index: usize,
    path: PathBuf,
    display_name: String,
    sha256: String,
    kind: &'static str,
}

impl SourceAssetImportService {
    pub async fn import_files_with_reuse(
        &self,
        project_id: &str,
        paths: Vec<(usize, PathBuf)>,
        folder: Option<&Path>,
    ) -> Result<Vec<SourceImportItem>, SourceAssetImportError> {
        if paths.len() > MAX_SOURCE_FILES {
            return Err(SourceAssetImportError::AssetPersistence {
                message: format!("最多选择 {MAX_SOURCE_FILES} 个素材。"),
            });
        }
        let root = self
            .project_repository
            .get_storage_root(project_id)
            .await
            .map_err(repository_error)?
            .ok_or_else(|| SourceAssetImportError::ProjectStorageMissing {
                project_id: project_id.to_owned(),
            })?;
        let mut prepared = Vec::new();
        let mut items = Vec::new();
        for (index, path) in paths {
            let display_name = source_display_name(&path);
            if folder.is_some_and(|folder| source_paths::within_root(folder, &path).is_err()) {
                items.push(failure(
                    index,
                    display_name,
                    "SOURCE_PATH_CHANGED",
                    "所选目录或文件路径已变化，请重新选择。",
                ));
                continue;
            }
            match digest_candidate(&path).await {
                Ok((kind, sha256)) => prepared.push(Candidate {
                    index,
                    path,
                    display_name,
                    sha256,
                    kind,
                }),
                Err(error) => items.push(failure(
                    index,
                    display_name,
                    error.code(),
                    &public_import_error(&error),
                )),
            }
        }

        // All typed dialog imports share this one gate. Compute slow source
        // hashes in advance, then make the reuse decision against fresh rows.
        let _reuse = self.content_reuse_gate.lock().await;
        let mut existing = HashMap::<String, Vec<Asset>>::new();
        let hashes: Vec<_> = prepared
            .iter()
            .map(|candidate| candidate.sha256.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        for chunk in hashes.chunks(200) {
            for asset in self
                .asset_repository
                .list_external_source_hash_matches(project_id, chunk)
                .await
                .map_err(repository_error)?
            {
                if asset.project_id == project_id && asset.source_task_id.is_none() {
                    existing
                        .entry(asset.sha256.clone())
                        .or_default()
                        .push(asset);
                }
            }
        }
        for item in prepared {
            let candidates = existing
                .get(&item.sha256)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let outcome = match candidates {
                [] => match self
                    .import_digest_verified_path(project_id, &item, folder)
                    .await
                {
                    Ok(asset) => {
                        existing
                            .entry(item.sha256.clone())
                            .or_default()
                            .push(asset.clone());
                        SourceImportOutcome::Imported(asset)
                    }
                    Err(error) => SourceImportOutcome::Failed {
                        code: error.code(),
                        message: public_import_error(&error),
                    },
                },
                [asset] if asset.asset_type.as_str() == item.kind => {
                    let still_selected = !folder
                        .is_some_and(|root| source_paths::within_root(root, &item.path).is_err())
                        && digest_candidate(&item.path)
                            .await
                            .is_ok_and(|(_, sha)| sha == item.sha256);
                    if !still_selected {
                        SourceImportOutcome::Failed {
                            code: "SOURCE_CHANGED",
                            message: "所选素材内容已变化，请重新选择。".into(),
                        }
                    } else if self.verify_reusable_file(&root, asset).await {
                        SourceImportOutcome::Reused(asset.clone())
                    } else {
                        SourceImportOutcome::Failed {
                            code: "SOURCE_REUSE_CONFLICT",
                            message: "已有同内容素材的文件缺失或已变化，请在素材库中核对。".into(),
                        }
                    }
                }
                _ => SourceImportOutcome::Failed {
                    code: "SOURCE_REUSE_CONFLICT",
                    message: "已有多个或不同类型的同内容素材，无法确认可复用项。请在素材库中核对。"
                        .into(),
                },
            };
            items.push(SourceImportItem {
                index: item.index,
                display_name: item.display_name,
                outcome,
            });
        }
        items.sort_by_key(|item| item.index);
        Ok(items)
    }

    async fn verify_reusable_file(&self, root: &Path, asset: &Asset) -> bool {
        let Ok(mut stream) = self
            .asset_store
            .open_read_stream(root, Path::new(&asset.storage_path))
            .await
        else {
            return false;
        };
        let mut hasher = Sha256::new();
        let mut size = 0u64;
        loop {
            match stream.next_chunk().await {
                Ok(Some(chunk)) => {
                    let Some(next) = size.checked_add(chunk.len() as u64) else {
                        return false;
                    };
                    if next > asset.file_size {
                        return false;
                    }
                    size = next;
                    hasher.update(&chunk);
                }
                Ok(None) => {
                    return size == asset.file_size
                        && format!("{:x}", hasher.finalize()) == asset.sha256
                }
                Err(_) => return false,
            }
        }
    }

    async fn import_digest_verified_path(
        &self,
        project_id: &str,
        item: &Candidate,
        folder: Option<&Path>,
    ) -> Result<Asset, SourceAssetImportError> {
        let fail = |reason| SourceAssetImportError::AssetPersistence { message: reason };
        if let Some(root) = folder {
            source_paths::within_root(root, &item.path).map_err(|error| fail(error.to_string()))?;
        }
        let file = open_source_file(&item.path).map_err(|error| fail(error.to_string()))?;
        if item.kind == "image" {
            let mut file = tokio::fs::File::from_std(file);
            let mut bytes = Vec::new();
            (&mut file)
                .take(MAX_SOURCE_IMAGE_BYTES + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|error| fail(error.to_string()))?;
            if bytes.len() as u64 > MAX_SOURCE_IMAGE_BYTES
                || format!("{:x}", Sha256::digest(&bytes)) != item.sha256
            {
                return Err(SourceAssetImportError::InvalidSourceImage {
                    message: "source changed after inspection".into(),
                });
            }
            return self
                .import_bytes(project_id, &item.display_name, &bytes)
                .await;
        }
        let kind = if item.kind == "video" {
            SourceMediaKind::Video
        } else {
            SourceMediaKind::Audio
        };
        self.import_media_file(
            project_id,
            &item.path,
            kind,
            file,
            Some(&item.sha256),
            AssetId::new(),
        )
        .await
    }
}

fn failure(
    index: usize,
    display_name: String,
    code: &'static str,
    message: &str,
) -> SourceImportItem {
    SourceImportItem {
        index,
        display_name,
        outcome: SourceImportOutcome::Failed {
            code,
            message: message.to_owned(),
        },
    }
}

async fn digest_candidate(path: &Path) -> Result<(&'static str, String), SourceAssetImportError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (kind, max, error): (_, _, fn(u64) -> SourceAssetImportError) = match extension.as_str() {
        "png" | "jpg" | "jpeg" | "webp" => ("image", MAX_SOURCE_IMAGE_BYTES, |actual_bytes| {
            SourceAssetImportError::SourceImageTooLarge {
                max_bytes: MAX_SOURCE_IMAGE_BYTES,
                actual_bytes,
            }
        }),
        "mp4" | "webm" | "mov" | "mkv" => ("video", MAX_SOURCE_VIDEO_BYTES, |actual_bytes| {
            SourceAssetImportError::SourceVideoTooLarge {
                max_bytes: MAX_SOURCE_VIDEO_BYTES,
                actual_bytes,
            }
        }),
        "wav" | "flac" | "mp3" | "ogg" | "opus" | "m4a" => {
            ("audio", MAX_SOURCE_AUDIO_BYTES, |actual_bytes| {
                SourceAssetImportError::SourceAudioTooLarge {
                    max_bytes: MAX_SOURCE_AUDIO_BYTES,
                    actual_bytes,
                }
            })
        }
        _ => return Err(SourceAssetImportError::UnsupportedSourceMedia { extension }),
    };
    let failed = |e: std::io::Error| SourceAssetImportError::AssetPersistence {
        message: e.to_string(),
    };
    let mut file = tokio::fs::File::from_std(open_source_file(path).map_err(failed)?);
    let mut bytes = 0u64;
    let mut buffer = vec![0u8; 64 * 1024];
    let mut hasher = Sha256::new();
    loop {
        let n = file.read(&mut buffer).await.map_err(failed)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > max {
            return Err(error(bytes));
        }
        hasher.update(&buffer[..n]);
    }
    Ok((kind, format!("{:x}", hasher.finalize())))
}
