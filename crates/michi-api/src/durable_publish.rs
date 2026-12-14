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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveOwnedOutcome {
    Removed,
    Missing,
    RefusedUnprovenOwnership,
    RefusedSymlink,
    RefusedInodeMismatch,
    IoError(String),
}

#[derive(Debug, Clone)]
pub struct OwnedPublishedFile {
    pub path: PathBuf,
    pub device_inode: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PreparedPublishTemp {
    pub temp_path: PathBuf,
    pub dest_path: PathBuf,
    pub dest_dir: PathBuf,
    pub owned_device_inode: String,
}

/// Validates that `dest_filename` is a single safe path component inside `dest_dir`
/// (rejecting path separators, `..`, NUL, or empty names).
pub fn validate_dest_in_dir(dest_dir: &Path, dest_filename: &str) -> std::io::Result<PathBuf> {
    if dest_filename.is_empty()
        || dest_filename.contains('\0')
        || dest_filename.contains('/')
        || dest_filename.contains('\\')
        || dest_filename == "."
        || dest_filename == ".."
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid destination filename",
        ));
    }
    let mut comps = Path::new(dest_filename).components();
    match (comps.next(), comps.next()) {
        (Some(std::path::Component::Normal(_)), None) => {}
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "destination filename must be a single normal path component",
            ));
        }
    }
    let dest = dest_dir.join(dest_filename);
    if dest.parent() != Some(dest_dir) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "destination escapes authorized directory",
        ));
    }
    Ok(dest)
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

/// Phase 1 of two-phase zero-overwrite publication (LC-DEF-03 / TC03):
/// 1) Validates destination containment and rejects symlinks / pre-existing destination;
/// 2) Creates a unique exclusive `O_NOFOLLOW` temp file (NEVER blindly unlinking any pre-existing file);
/// 3) Streams & verifies SHA-256 and `sync_all()`s the temp file;
/// 4) Captures the proven `device:inode` so the caller can durably persist `PUBLISH_INTENT` BEFORE `hard_link`.
pub fn prepare_temp_for_publish(
    staged: &Path,
    dest_dir: &Path,
    dest_filename: &str,
    expected_sha256: &str,
    temp_token: &str,
) -> std::io::Result<PreparedPublishTemp> {
    let dest = validate_dest_in_dir(dest_dir, dest_filename)?;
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

    let safe_tok: String = temp_token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let temp_path = dest_dir.join(format!(".michi-pub-{safe_tok}-{nonce}.tmp"));
    // Never blindly unlink a pre-existing file; rely strictly on `create_new(true)` + `O_NOFOLLOW`.
    prepare_synced_temp_file(staged, &temp_path, expected_sha256)?;
    let Some(owned_inode) = file_device_inode(&temp_path) else {
        let _ = std::fs::remove_file(&temp_path);
        return Err(std::io::Error::other(
            "unable to determine device:inode ownership for staged temp file",
        ));
    };

    Ok(PreparedPublishTemp {
        temp_path,
        dest_path: dest,
        dest_dir: dest_dir.to_path_buf(),
        owned_device_inode: owned_inode,
    })
}

/// Phase 2 of two-phase zero-overwrite publication (LC-DEF-03 / TC03):
/// Atomically `hard_link`s the prepared temp file to its destination, unlinks the temp file,
/// and `sync_parent_dir`s fail-closed (rolling back ONLY on proven inode ownership).
pub fn finalize_prepared_publish(
    prepared: &PreparedPublishTemp,
    expected_sha256: &str,
) -> std::io::Result<OwnedPublishedFile> {
    match try_hard_link_candidate(&prepared.temp_path, &prepared.dest_path, expected_sha256) {
        Ok(HardLinkOutcome::Linked | HardLinkOutcome::IdempotentReuse) => {
            let _ = std::fs::remove_file(&prepared.temp_path);
            let owned = OwnedPublishedFile {
                path: prepared.dest_path.clone(),
                device_inode: Some(prepared.owned_device_inode.clone()),
            };
            if let Err(e) = sync_parent_dir(&prepared.dest_dir) {
                let _ = remove_owned_published_file(&owned);
                return Err(e);
            }
            Ok(owned)
        }
        Ok(HardLinkOutcome::CollisionTryNext) => {
            let _ = std::fs::remove_file(&prepared.temp_path);
            Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination file appeared concurrently before link",
            ))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&prepared.temp_path);
            Err(e)
        }
    }
}

/// Publishes a staged file into `dest_dir / dest_filename` with zero-overwrite durability:
/// 1) Creates unique exclusive `O_NOFOLLOW` temp file inside `dest_dir`, verifies SHA-256, `sync_all()`;
/// 2) Records proven `device:inode` ownership BEFORE linking;
/// 3) Atomically `hard_link`s temp -> final destination (returns `AlreadyExists` if occupied by foreign file);
/// 4) Unlinks temp file and `sync_parent_dir(dest_dir)` fail-closed.
pub fn publish_staged_file_no_clobber(
    staged: &Path,
    dest_dir: &Path,
    dest_filename: &str,
    expected_sha256: &str,
    temp_token: &str,
) -> std::io::Result<OwnedPublishedFile> {
    let prepared =
        prepare_temp_for_publish(staged, dest_dir, dest_filename, expected_sha256, temp_token)?;
    finalize_prepared_publish(&prepared, expected_sha256)
}

/// Removes a published file ONLY if its current `device:inode` is proven and matches the recorded owned inode.
/// NEVER deletes when `device_inode` is `None`, empty, a symlink, or mismatched with the filesystem.
pub fn remove_owned_published_file(owned: &OwnedPublishedFile) -> RemoveOwnedOutcome {
    let Some(expected_ino) = owned
        .device_inode
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return RemoveOwnedOutcome::RefusedUnprovenOwnership;
    };

    let meta = match std::fs::symlink_metadata(&owned.path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return RemoveOwnedOutcome::Missing;
        }
        Err(e) => return RemoveOwnedOutcome::IoError(e.to_string()),
    };
    if meta.file_type().is_symlink() {
        return RemoveOwnedOutcome::RefusedSymlink;
    }
    if file_device_inode(&owned.path).as_deref() != Some(expected_ino) {
        return RemoveOwnedOutcome::RefusedInodeMismatch;
    }
    match std::fs::remove_file(&owned.path) {
        Ok(()) => RemoveOwnedOutcome::Removed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => RemoveOwnedOutcome::Missing,
        Err(e) => RemoveOwnedOutcome::IoError(e.to_string()),
    }
}
