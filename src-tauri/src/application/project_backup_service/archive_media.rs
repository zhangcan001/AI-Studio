//! Streaming media I/O shared by archive verification and restoration.
use super::{MAX_ENTRY_BYTES, MAX_ZIP_BYTES, STREAM_CHUNK_BYTES};
use crate::AppError;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
};
use zip::ZipArchive;

pub(super) struct BoundedMediaCopy {
    buffer: Vec<u8>,
    remaining: u64,
    entries: usize,
}

impl BoundedMediaCopy {
    pub(super) fn new() -> Self {
        Self {
            buffer: Vec::new(),
            remaining: MAX_ZIP_BYTES,
            entries: 0,
        }
    }

    fn copy(
        &mut self,
        mut input: impl Read,
        mut output: impl Write,
        declared: u64,
    ) -> Result<(u64, String), AppError> {
        if declared > MAX_ENTRY_BYTES || declared > self.remaining {
            return Err(AppError::backup_invalid(
                "备份媒体超过单文件或总解压大小限制",
            ));
        }
        let mut hasher = Sha256::new();
        if self.buffer.is_empty() {
            self.buffer.resize(STREAM_CHUNK_BYTES, 0);
        }
        let mut remaining_in_entry = declared;
        loop {
            let read = input
                .read(&mut self.buffer)
                .map_err(|error| AppError::backup_invalid(format!("备份媒体读取失败：{error}")))?;
            if read == 0 {
                break;
            }
            // Checked subtraction enforces both the declared and combined limits
            // before a single over-budget byte can reach the staging file.
            remaining_in_entry = remaining_in_entry
                .checked_sub(read as u64)
                .ok_or_else(|| AppError::backup_invalid("备份媒体实际解压量超过声明"))?;
            self.remaining = self
                .remaining
                .checked_sub(read as u64)
                .ok_or_else(|| AppError::backup_invalid("备份媒体实际解压量超过总限制"))?;
            output
                .write_all(&self.buffer[..read])
                .map_err(|error| AppError::filesystem(format!("备份媒体落盘失败：{error}")))?;
            hasher.update(&self.buffer[..read]);
        }
        if remaining_in_entry != 0 {
            return Err(AppError::backup_invalid("备份媒体截断或解压大小与声明不符"));
        }
        self.entries += 1;
        Ok((declared, format!("{:x}", hasher.finalize())))
    }

    pub(super) fn hash_entry(
        &mut self,
        archive: &mut ZipArchive<File>,
        path: &str,
    ) -> Result<(u64, String), AppError> {
        let entry = archive
            .by_name(path)
            .map_err(|_| AppError::backup_invalid("备份媒体条目不存在"))?;
        let size = entry.size();
        self.copy(entry, io::sink(), size)
    }

    pub(super) fn write_entry(
        &mut self,
        archive: &mut ZipArchive<File>,
        path: &str,
        destination: PathBuf,
        expected_hash: &str,
        expected_size: i64,
    ) -> Result<(), AppError> {
        let entry = archive
            .by_name(path)
            .map_err(|_| AppError::backup_invalid("备份资产条目不存在"))?;
        let declared = entry.size();
        if expected_size >= 0 && declared != expected_size as u64 {
            return Err(AppError::backup_asset_hash_mismatch("备份资产大小不匹配"));
        }
        let parent = destination
            .parent()
            .ok_or_else(|| AppError::filesystem("恢复资产目录不可用"))?;
        fs::create_dir_all(parent).map_err(|error| AppError::filesystem(error.to_string()))?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(|error| AppError::filesystem(error.to_string()))?;
        let (_, actual_hash) = self.copy(entry, &mut file, declared)?;
        if !expected_hash.is_empty() && !actual_hash.eq_ignore_ascii_case(expected_hash) {
            return Err(AppError::backup_asset_hash_mismatch("备份资产校验值不匹配"));
        }
        // The caller publishes the staging tree only after all entries succeed.
        file.sync_all()
            .map_err(|error| AppError::filesystem(error.to_string()))
    }

    pub(super) fn record_stats(&self, phase: &'static str) {
        tracing::debug!(
            phase,
            media_entries = self.entries,
            media_bytes = MAX_ZIP_BYTES - self.remaining,
            buffer_bytes = self.buffer.len(),
            "backup media copy"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Error, ErrorKind};

    struct RejectWrite;
    impl Write for RejectWrite {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(Error::new(ErrorKind::StorageFull, "synthetic disk full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn large_stream_reuses_one_chunk_and_preserves_bytes_and_digest() {
        let size = (STREAM_CHUNK_BYTES * 23 + 31) as u64;
        let mut bounded = BoundedMediaCopy::new();
        let mut writer = HashWriter(Sha256::new(), 0);
        let (actual, digest) = bounded
            .copy(io::repeat(0x5a).take(size), &mut writer, size)
            .unwrap();
        assert_eq!(actual, size);
        assert_eq!(writer.1, size);
        assert_eq!(digest, format!("{:x}", writer.0.finalize()));
        assert_eq!(bounded.buffer.len(), STREAM_CHUNK_BYTES);
        assert_eq!(bounded.remaining, MAX_ZIP_BYTES - size);
        assert_eq!(bounded.entries, 1);
    }

    struct HashWriter(Sha256, u64);
    impl Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            assert!(bytes.len() <= STREAM_CHUNK_BYTES);
            self.0.update(bytes);
            self.1 += bytes.len() as u64;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn truncation_excess_total_budget_and_disk_failure_are_rejected() {
        let mut bounded = BoundedMediaCopy::new();
        assert!(bounded.copy(Cursor::new(b"abc"), io::sink(), 4).is_err());
        let mut output = Vec::new();
        assert!(bounded.copy(Cursor::new(b"abc"), &mut output, 2).is_err());
        assert!(output.is_empty());
        bounded.remaining = 2;
        bounded.copy(Cursor::new(b"ab"), io::sink(), 2).unwrap();
        assert!(bounded.copy(Cursor::new(b"a"), io::sink(), 1).is_err());
        bounded.remaining = MAX_ZIP_BYTES;
        assert!(bounded
            .copy(io::empty(), io::sink(), MAX_ENTRY_BYTES + 1)
            .is_err());
        assert!(bounded.copy(Cursor::new(b"a"), RejectWrite, 1).is_err());
        assert_eq!(bounded.entries, 1);
    }
}
