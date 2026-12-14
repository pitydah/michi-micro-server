//! Shared durable file staging & zero-overwrite publication primitives (LC-22, LC-05).
//!
//! Guarantees:
//! - Streaming SHA-256 verification (64 KiB chunks, never loads whole audio files into RAM).
//! - Exclusive `O_NOFOLLOW` temp file creation (`create_new(true)`) + `sync_all()`.
//! - Zero-overwrite `std::fs::hard_link` publication with explicit `device:inode` ownership.
//! - Parent directory `sync_all()` error propagation (never silently dropped).
//! - Rollback unlinks ONLY files whose current `device:inode` matches this operation's owned inode.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardLinkOutcome {
    Linked,
    IdempotentReuse,
    CollisionTryNext,
}

#[derive(Debug, Clone)]
pub struct OwnedPublishedFile {
    pub path: PathBuf,
    pub device_inode: Option<String>,
}

pub fn is_read_only_io_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
    ) || matches!(err.raw_os_error(), Some(13 | 30))
}

#[cfg(unix)]
pub fn file_device_inode(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path)
        .ok()
        .map(|m| format!("{}:{}", m.dev(), m.ino()))
}

#[cfg(not(unix))]
pub fn file_device_inode(_path: &Path) -> Option<String> {
    None
}

/// Streams a regular file in 64 KiB chunks to compute its lowercase hex SHA-256 and exact byte length.
pub fn compute_file_sha256_and_len(path: &Path) -> std::io::Result<(String, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        hasher.update(&buf[..n]);
    }
    Ok((hex::encode(hasher.finalize()), total))
}

/// Persists directory entry updates durably via `fsync` on the parent directory.
/// Propagates real I/O errors fail-closed (never silently swallows EROFS/EIO).
pub fn sync_parent_dir(dir: &Path) -> std::io::Result<()> {
    let d = std::fs::File::open(dir)?;
    match d.sync_all() {
        Ok(()) => Ok(()),
        // Some virtual filesystems / Windows handles do not support fsync on directory FDs (EINVAL).
        Err(e) if e.raw_os_error() == Some(22) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Copies `staged` into an exclusive, `O_NOFOLLOW` temp file inside the destination directory,
/// verifying SHA-256 while streaming and calling `sync_all()` before returning.
pub fn prepare_synced_temp_file(
    staged: &Path,
    temp_path: &Path,
    expected_sha256: &str,
) -> std::io::Result<()> {
    let mut src = std::fs::File::open(staged)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut dst = opts.open(temp_path)?;

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        if let Err(e) = dst.write_all(&buf[..n]) {
            drop(dst);
            let _ = std::fs::remove_file(temp_path);
            return Err(e);
        }
    }
    if let Err(e) = dst.sync_all() {
        drop(dst);
        let _ = std::fs::remove_file(temp_path);
        return Err(e);
    }
    let copied_sha = hex::encode(hasher.finalize());
    if !copied_sha.eq_ignore_ascii_case(expected_sha256) {
        drop(dst);
        let _ = std::fs::remove_file(temp_path);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "staged file digest changed during atomic publish copy",
        ));
    }
    Ok(())
}

/// Attempts zero-overwrite `hard_link` from `temp_path` to `candidate`.
/// NEVER overwrites existing files, NEVER adopts foreign same-hash files (checks `device:inode`),
/// and rejects symlinks at destination.
pub fn try_hard_link_candidate(
    temp_path: &Path,
    candidate: &Path,
    expected_sha256: &str,
) -> std::io::Result<HardLinkOutcome> {
    match std::fs::hard_link(temp_path, candidate) {
        Ok(()) => Ok(HardLinkOutcome::Linked),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if let (Some(tmp_ino), Some(cand_ino)) =
                (file_device_inode(temp_path), file_device_inode(candidate))
            {
                if tmp_ino == cand_ino {
                    if let Ok(meta) = std::fs::symlink_metadata(candidate) {
                        if !meta.file_type().is_symlink() && meta.is_file() {
                            if let Ok((existing_sha, _)) = compute_file_sha256_and_len(candidate) {
                                if existing_sha.eq_ignore_ascii_case(expected_sha256) {
                                    return Ok(HardLinkOutcome::IdempotentReuse);
                                }
                            }
                        }
                    }
                }
            }
            Ok(HardLinkOutcome::CollisionTryNext)
        }
        Err(e) => Err(e),
    }
}

/// Publishes a staged file into `dest_dir / dest_filename` with zero-overwrite durability:
/// 1) Creates exclusive `O_NOFOLLOW` temp file inside `dest_dir`, verifies SHA-256, `sync_all()`;
/// 2) Records `device:inode` ownership BEFORE linking;
/// 3) Atomically `hard_link`s temp -> final destination (returns `AlreadyExists` if occupied by foreign file);
/// 4) Unlinks temp file and `sync_parent_dir(dest_dir)` fail-closed.
pub fn publish_staged_file_no_clobber(
    staged: &Path,
    dest_dir: &Path,
    dest_filename: &str,
    expected_sha256: &str,
    temp_token: &str,
) -> std::io::Result<OwnedPublishedFile> {
    let dest = dest_dir.join(dest_filename);
    if let Ok(meta) = std::fs::symlink_metadata(&dest) {
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "refusing to publish onto a symbolic link",
            ));
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination file already exists",
        ));
    }

    let temp_path = dest_dir.join(format!(".michi-pub-{temp_token}.tmp"));
    let _ = std::fs::remove_file(&temp_path);
    prepare_synced_temp_file(staged, &temp_path, expected_sha256)?;
    let owned_inode = file_device_inode(&temp_path);

    match try_hard_link_candidate(&temp_path, &dest, expected_sha256) {
        Ok(HardLinkOutcome::Linked | HardLinkOutcome::IdempotentReuse) => {
            let _ = std::fs::remove_file(&temp_path);
            if let Err(e) = sync_parent_dir(dest_dir) {
                remove_owned_published_file(&OwnedPublishedFile {
                    path: dest.clone(),
                    device_inode: owned_inode.clone(),
                });
                return Err(e);
            }
            Ok(OwnedPublishedFile {
                path: dest,
                device_inode: owned_inode,
            })
        }
        Ok(HardLinkOutcome::CollisionTryNext) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination file appeared concurrently before link",
            ))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(e)
        }
    }
}

/// Removes a published file ONLY if its current `device:inode` matches the recorded owned inode.
/// Never deletes pre-existing or foreign files during rollback/compensation.
pub fn remove_owned_published_file(owned: &OwnedPublishedFile) {
    let Ok(meta) = std::fs::symlink_metadata(&owned.path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if let Some(ref expected_ino) = owned.device_inode {
        if file_device_inode(&owned.path).as_deref() != Some(expected_ino.as_str()) {
            return;
        }
    }
    let _ = std::fs::remove_file(&owned.path);
}
