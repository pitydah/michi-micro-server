use std::fmt;
use std::path::Path;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum PathError {
    #[error("cannot canonicalize library root '{0}'")]
    CannotCanonicalizeRoot(String),

    #[error("cannot canonicalize file path '{0}'")]
    CannotCanonicalizeFile(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, ToSchema)]
#[non_exhaustive]
pub enum AudioFormat {
    #[serde(alias = "mp3")]
    Mp3,
    #[serde(alias = "flac")]
    Flac,
    #[serde(alias = "ogg")]
    Ogg,
    #[serde(alias = "opus")]
    Opus,
    #[serde(alias = "aac")]
    Aac,
    #[serde(alias = "m4a")]
    M4a,
    #[serde(alias = "wav")]
    Wav,
    #[serde(alias = "unknown")]
    Unknown,
}

impl AudioFormat {
    pub fn from_extension(ext: &str) -> Self {
        match ext.to_lowercase().as_str() {
            "mp3" => Self::Mp3,
            "flac" => Self::Flac,
            "ogg" => Self::Ogg,
            "opus" => Self::Opus,
            "aac" => Self::Aac,
            "m4a" => Self::M4a,
            "wav" => Self::Wav,
            _ => Self::Unknown,
        }
    }

    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::Mp3 => "audio/mpeg",
            Self::Flac => "audio/flac",
            Self::Ogg => "audio/ogg",
            Self::Opus => "audio/ogg",
            Self::Aac => "audio/aac",
            Self::M4a => "audio/mp4",
            Self::Wav => "audio/wav",
            Self::Unknown => "application/octet-stream",
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::Aac => "aac",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_lossless(&self) -> bool {
        matches!(self, Self::Flac | Self::Wav)
    }

    pub fn bitrate_requirement_kbps(&self) -> u32 {
        match self {
            Self::Mp3 | Self::Aac | Self::M4a => 320,
            Self::Ogg => 160,
            Self::Opus => 160,
            _ => 0,
        }
    }
}

impl fmt::Display for AudioFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AudioFormat {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self::from_extension(s))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AudioMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub duration_ms: Option<u64>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub format: AudioFormat,
    pub has_artwork: bool,
    pub replaygain_track_gain: Option<f64>,
    pub replaygain_track_peak: Option<f64>,
}

impl Default for AudioMetadata {
    fn default() -> Self {
        Self {
            title: None,
            artist: None,
            album: None,
            album_artist: None,
            genre: None,
            year: None,
            track_number: None,
            disc_number: None,
            duration_ms: None,
            sample_rate: None,
            bit_depth: None,
            channels: None,
            format: AudioFormat::Unknown,
            has_artwork: false,
            replaygain_track_gain: None,
            replaygain_track_peak: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, ToSchema)]
pub struct Track {
    pub id: Uuid,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_ms: Option<u64>,
    pub file_path: String,
    pub format: AudioFormat,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub artwork_id: Option<Uuid>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub content_hash: Option<String>,
    #[serde(default)]
    pub file_size: Option<u64>,
    #[serde(default)]
    pub file_mtime_ns: Option<i64>,
    pub starred: bool,
    pub rating: u8,
    pub starred_at: Option<String>,
    pub replaygain_track_gain: Option<f64>,
    pub replaygain_track_peak: Option<f64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Safe remote track projection for API responses — NEVER exposes host `file_path`,
/// internal `content_hash`, `file_size`, or `file_mtime_ns`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, ToSchema)]
pub struct SafeTrack {
    pub id: Uuid,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_ms: Option<u64>,
    pub format: AudioFormat,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub artwork_id: Option<Uuid>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub starred: bool,
    pub rating: u8,
    pub starred_at: Option<String>,
    pub replaygain_track_gain: Option<f64>,
    pub replaygain_track_peak: Option<f64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Track> for SafeTrack {
    fn from(t: Track) -> Self {
        Self {
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album,
            album_artist: t.album_artist,
            duration_ms: t.duration_ms,
            format: t.format,
            sample_rate: t.sample_rate,
            bit_depth: t.bit_depth,
            channels: t.channels,
            artwork_id: t.artwork_id,
            genre: t.genre,
            year: t.year,
            track_number: t.track_number,
            disc_number: t.disc_number,
            starred: t.starred,
            rating: t.rating,
            starred_at: t.starred_at,
            replaygain_track_gain: t.replaygain_track_gain,
            replaygain_track_peak: t.replaygain_track_peak,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

/// Minimal public track projection for unauthenticated shared playlists (`/api/shared/:code`).
/// Excludes host paths, internal hashes, filesystem timestamps, and private user ratings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, ToSchema)]
pub struct SharedTrack {
    pub id: Uuid,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_ms: Option<u64>,
    pub format: AudioFormat,
    pub artwork_id: Option<Uuid>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
}

impl From<Track> for SharedTrack {
    fn from(t: Track) -> Self {
        Self {
            id: t.id,
            title: t.title,
            artist: t.artist,
            album: t.album,
            album_artist: t.album_artist,
            duration_ms: t.duration_ms,
            format: t.format,
            artwork_id: t.artwork_id,
            genre: t.genre,
            year: t.year,
            track_number: t.track_number,
            disc_number: t.disc_number,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackIdentity {
    pub content_hash: String,
    pub file_size: u64,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreflightTrack {
    pub local_track_id: Option<Uuid>,
    pub quick_hash: Option<String>,
    pub content_hash: Option<String>,
    pub sha256_prefix: Option<String>,
    pub file_size: Option<u64>,
    pub duration_ms: Option<u64>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreflightRequest {
    pub tracks: Vec<ImportPreflightTrack>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreflightItem {
    pub local_track_id: Option<Uuid>,
    pub status: String,
    pub remote_track_id: Option<Uuid>,
    #[serde(rename = "match")]
    pub match_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitMapping {
    pub local_track_id: Uuid,
    pub status: String,
    pub remote_track_id: Uuid,
    pub checksum: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LibraryStats {
    pub tracks: i64,
    pub albums: i64,
    pub artists: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AlbumSummary {
    pub album: String,
    pub album_artist: Option<String>,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ArtistSummary {
    pub artist: Option<String>,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Playlist {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub track_count: i64,
    #[serde(default)]
    pub share_code: Option<String>,
    #[serde(default)]
    pub is_public: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlaylistCreate {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlaylistTrack {
    pub id: Uuid,
    pub playlist_id: Uuid,
    pub track_id: Uuid,
    pub position: i64,
    pub added_at: DateTime<Utc>,
}

pub fn track_id_from_path(path: &str) -> Uuid {
    let normalized = path.replace('\\', "/");
    Uuid::new_v5(&Uuid::NAMESPACE_URL, normalized.as_bytes())
}

pub fn track_id_from_library_path(library_root: &Path, file_path: &Path) -> Uuid {
    if let Ok(relative) = file_path.strip_prefix(library_root) {
        let rel_str = relative.to_string_lossy().replace('\\', "/");
        if !rel_str.is_empty() {
            return Uuid::new_v5(&Uuid::NAMESPACE_URL, rel_str.as_bytes());
        }
    }
    let full = file_path.to_string_lossy().replace('\\', "/");
    Uuid::new_v5(&Uuid::NAMESPACE_URL, full.as_bytes())
}

pub fn is_path_inside_library(library_root: &Path, file_path: &Path) -> Result<bool, PathError> {
    let canonical_root = library_root.canonicalize().map_err(|e| {
        PathError::CannotCanonicalizeRoot(format!("{}: {}", library_root.display(), e))
    })?;
    let canonical_file = file_path.canonicalize().map_err(|e| {
        PathError::CannotCanonicalizeFile(format!("{}: {}", file_path.display(), e))
    })?;
    Ok(canonical_file.starts_with(&canonical_root))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlayHistory {
    pub id: Uuid,
    pub track_id: Uuid,
    pub played_at: DateTime<Utc>,
    pub duration_ms: Option<u64>,
    pub scrobbled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, ToSchema)]
pub struct TrackUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u8>,
}

// --- Link Device ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkDevice {
    pub device_id: Uuid,
    pub alias: String,
    pub device_type: String,
    pub device_model: Option<String>,
    pub token_hash: String,
    pub permissions_json: String,
    pub created_at: DateTime<Utc>,
    pub last_seen: Option<String>,
    pub revoked: bool,
}

// --- Pairing Session DB ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairingSessionDb {
    pub pairing_id: Uuid,
    pub code: String,
    pub device_name: String,
    pub device_type: String,
    pub expires_at: String,
    pub confirmed: bool,
}

// --- Import Session DB ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportSessionDb {
    pub session_id: Uuid,
    pub device_id: Uuid,
    pub total_tracks: u32,
    pub total_playlists: u32,
    pub imported_tracks: u32,
    pub imported_playlists: u32,
    pub total_size_bytes: u64,
    pub status: String,
    pub expires_at: String,
    pub created_at: String,
}

// --- Receiver DB ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiverDb {
    pub id: Uuid,
    pub name: String,
    pub device_type: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub capabilities_json: String,
    pub online: bool,
    pub last_seen: Option<String>,
}

// --- Playback Session DB ---

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackSessionDb {
    pub id: Uuid,
    pub device_id: Uuid,
    pub queue_id: Option<Uuid>,
    pub queue_state_json: String,
    pub current_index: i32,
    pub current_track_id: Option<Uuid>,
    pub position_ms: u64,
    pub playing: bool,
    pub repeat_mode: String,
    pub shuffle: bool,
    pub volume: f64,
    pub source: String,
    pub resume_policy: String,
    pub restored: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ImportState {
    Created,
    Uploading,
    Uploaded,
    Verifying,
    Committing,
    Committed,
    Failed,
    RolledBack,
    Expired,
}

impl ImportState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Uploading => "uploading",
            Self::Uploaded => "uploaded",
            Self::Verifying => "verifying",
            Self::Committing => "committing",
            Self::Committed => "committed",
            Self::Failed => "failed",
            Self::RolledBack => "rolled_back",
            Self::Expired => "expired",
        }
    }
}

impl FromStr for ImportState {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "created" => Ok(Self::Created),
            "uploading" => Ok(Self::Uploading),
            "uploaded" => Ok(Self::Uploaded),
            "verifying" => Ok(Self::Verifying),
            "committing" => Ok(Self::Committing),
            "committed" => Ok(Self::Committed),
            "failed" => Ok(Self::Failed),
            "rolled_back" => Ok(Self::RolledBack),
            "expired" => Ok(Self::Expired),
            _ => Ok(Self::Created),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audio_format_from_extension() {
        assert_eq!(AudioFormat::from_extension("mp3"), AudioFormat::Mp3);
        assert_eq!(AudioFormat::from_extension("FLAC"), AudioFormat::Flac);
        assert_eq!(AudioFormat::from_extension("Wav"), AudioFormat::Wav);
        assert_eq!(AudioFormat::from_extension("aiff"), AudioFormat::Unknown);
        assert_eq!(AudioFormat::from_extension("aif"), AudioFormat::Unknown);
        assert_eq!(AudioFormat::from_extension("dsf"), AudioFormat::Unknown);
        assert_eq!(AudioFormat::from_extension("dff"), AudioFormat::Unknown);
        assert_eq!(AudioFormat::from_extension("ogg"), AudioFormat::Ogg);
        assert_eq!(AudioFormat::from_extension("opus"), AudioFormat::Opus);
        assert_eq!(AudioFormat::from_extension("aac"), AudioFormat::Aac);
        assert_eq!(AudioFormat::from_extension("m4a"), AudioFormat::M4a);
        assert_eq!(AudioFormat::from_extension("txt"), AudioFormat::Unknown);
    }

    #[test]
    fn test_audio_format_as_str() {
        assert_eq!(AudioFormat::Mp3.as_str(), "mp3");
        assert_eq!(AudioFormat::Flac.as_str(), "flac");
        assert_eq!(AudioFormat::Wav.as_str(), "wav");
        assert_eq!(AudioFormat::Ogg.as_str(), "ogg");
        assert_eq!(AudioFormat::Opus.as_str(), "opus");
        assert_eq!(AudioFormat::Aac.as_str(), "aac");
        assert_eq!(AudioFormat::M4a.as_str(), "m4a");
        assert_eq!(AudioFormat::Unknown.as_str(), "unknown");
    }

    #[test]
    fn test_track_id_from_path() {
        let id1 = track_id_from_path("/music/test.flac");
        let id2 = track_id_from_path("/music/test.flac");
        let id3 = track_id_from_path("/music/other.flac");
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn test_track_id_path_normalization() {
        let unix = track_id_from_path("/music/test.flac");
        let win = track_id_from_path("\\music\\test.flac");
        assert_eq!(unix, win);
    }

    #[test]
    fn test_audio_metadata_default() {
        let m = AudioMetadata::default();
        assert_eq!(m.format, AudioFormat::Unknown);
        assert!(m.title.is_none());
        assert!(!m.has_artwork);
    }

    #[test]
    fn test_audio_format_mime_type() {
        assert_eq!(AudioFormat::Mp3.mime_type(), "audio/mpeg");
        assert_eq!(AudioFormat::Flac.mime_type(), "audio/flac");
        assert_eq!(AudioFormat::Ogg.mime_type(), "audio/ogg");
        assert_eq!(AudioFormat::Opus.mime_type(), "audio/ogg");
        assert_eq!(AudioFormat::M4a.mime_type(), "audio/mp4");
        assert_eq!(AudioFormat::Aac.mime_type(), "audio/aac");
        assert_eq!(AudioFormat::Wav.mime_type(), "audio/wav");
        assert_eq!(AudioFormat::Unknown.mime_type(), "application/octet-stream");
    }

    #[test]
    fn test_track_id_from_library_path_relative() {
        let root = Path::new("/music");
        let file = Path::new("/music/Pink Floyd/Time.flac");
        let id1 = track_id_from_library_path(root, file);
        let id2 = track_id_from_library_path(root, file);
        assert_eq!(id1, id2);
    }

    #[test]
    fn test_track_id_from_library_path_same_relative_different_root() {
        let id1 = track_id_from_library_path(
            Path::new("/music"),
            Path::new("/music/Pink Floyd/Time.flac"),
        );
        let id2 = track_id_from_library_path(
            Path::new("/mnt/music"),
            Path::new("/mnt/music/Pink Floyd/Time.flac"),
        );
        assert_eq!(
            id1, id2,
            "same relative path under different roots must produce same ID"
        );
    }

    #[test]
    fn test_track_id_from_library_path_different_files() {
        let root = Path::new("/music");
        let id1 = track_id_from_library_path(root, Path::new("/music/song1.flac"));
        let id2 = track_id_from_library_path(root, Path::new("/music/song2.flac"));
        assert_ne!(id1, id2);
    }

    #[test]
    fn test_track_id_from_library_path_file_outside_root() {
        let root = Path::new("/music");
        let outside = Path::new("/other/file.flac");
        let id = track_id_from_library_path(root, outside);
        assert_ne!(id, Uuid::nil());
    }

    #[test]
    fn test_is_path_inside_library_valid() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let file_path = sub.join("test.flac");
        std::fs::write(&file_path, b"data").unwrap();
        let result = is_path_inside_library(dir.path(), &file_path);
        assert!(result.unwrap());
    }

    #[test]
    fn test_is_path_inside_library_outside() {
        let dir1 = tempfile::tempdir().unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        let outside = dir2.path().join("secret.txt");
        std::fs::write(&outside, b"data").unwrap();
        let result = is_path_inside_library(dir1.path(), &outside);
        assert!(result.is_ok());
        assert!(!result.unwrap());
    }

    #[test]
    fn test_is_path_inside_library_nonexistent_root() {
        let root = Path::new("/nonexistent_path_xyz");
        let file = Path::new("/some/file.flac");
        let result = is_path_inside_library(root, file);
        assert!(matches!(result, Err(PathError::CannotCanonicalizeRoot(_))));
    }

    #[test]
    fn test_is_path_inside_library_traversal_attempt() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("real_file.flac");
        std::fs::write(&inside, b"data").unwrap();
        let traversal = dir.path().join("../../etc/passwd");
        let result = is_path_inside_library(dir.path(), &traversal);
        assert!(result.is_err() || !result.unwrap());
    }

    #[test]
    fn test_track_update_default() {
        let u = TrackUpdate::default();
        assert!(u.title.is_none());
        assert!(u.artist.is_none());
        assert!(u.album.is_none());
        assert!(u.album_artist.is_none());
        assert!(u.duration_ms.is_none());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlaybackChain {
    pub id: Uuid,
    pub name: String,
    pub track_id: Option<Uuid>,
    pub position_ms: u64,
    pub playing: bool,
    pub shuffle: bool,
    pub repeat_mode: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChainLink {
    pub id: Uuid,
    pub chain_id: Uuid,
    pub position: i64,
    pub receiver_id: String,
    pub receiver_name: Option<String>,
    pub volume: i64,
    pub muted: bool,
    pub delay_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackChainCreate {
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackChainUpdate {
    pub name: Option<String>,
    pub track_id: Option<Uuid>,
    pub position_ms: Option<u64>,
    pub playing: Option<bool>,
    pub shuffle: Option<bool>,
    pub repeat_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainLinkCreate {
    pub receiver_id: String,
    pub volume: Option<i64>,
    pub delay_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainLinkUpdate {
    pub volume: Option<i64>,
    pub muted: Option<bool>,
    pub delay_ms: Option<i64>,
    pub position: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ResourceProfile {
    Eco,
    Balanced,
    Performance,
    Custom,
}

impl ResourceProfile {
    pub fn from_config_str_strict(s: &str) -> Result<Self, &'static str> {
        match s.to_lowercase().as_str() {
            "eco" => Ok(Self::Eco),
            "performance" => Ok(Self::Performance),
            "balanced" => Ok(Self::Balanced),
            "custom" => Ok(Self::Custom),
            _ => Err("invalid resource_profile; allowed: eco, balanced, performance, custom"),
        }
    }

    pub fn from_config_str(s: &str) -> Self {
        Self::from_config_str_strict(s).unwrap_or(Self::Balanced)
    }

    pub fn scan_concurrency(&self) -> usize {
        match self {
            Self::Eco => 1,
            Self::Balanced => 2,
            Self::Performance => 4,
            Self::Custom => 2,
        }
    }

    pub fn max_transcodes(&self) -> usize {
        match self {
            Self::Eco => 0,
            Self::Balanced => 2,
            Self::Performance => 4,
            Self::Custom => 2,
        }
    }

    pub fn db_pool_size(&self) -> u32 {
        match self {
            Self::Eco => 4,
            Self::Balanced => 8,
            Self::Performance => 16,
            Self::Custom => 8,
        }
    }
}

impl std::fmt::Display for ResourceProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Eco => write!(f, "eco"),
            Self::Balanced => write!(f, "balanced"),
            Self::Performance => write!(f, "performance"),
            Self::Custom => write!(f, "custom"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RadioStation {
    pub id: Uuid,
    pub name: String,
    pub stream_url: String,
    pub homepage: Option<String>,
    pub icon: Option<String>,
    pub codec: Option<String>,
    pub bitrate: Option<u32>,
    pub last_checked: Option<DateTime<Utc>>,
    pub enabled: bool,
    pub favorite: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceCapabilities {
    pub device_id: Uuid,
    pub device_type: String,
    pub supported_codecs: Vec<String>,
    pub max_sample_rate: u32,
    pub max_bit_depth: u32,
    pub supports_gapless: bool,
    pub supports_replaygain: bool,
    pub supports_range: bool,
    pub supports_websocket: bool,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StreamProfile {
    Original,
    LosslessCompatible,
    OpusMobile96,
    OpusMobile160,
    Mp3Compatibility192,
    Mp3Compatibility320,
    Downsample2448,
    Custom,
}
impl StreamProfile {
    pub fn from_config_str_strict(s: &str) -> Result<Self, &'static str> {
        match s.to_lowercase().as_str() {
            "original" => Ok(Self::Original),
            "lossless" => Ok(Self::LosslessCompatible),
            "opus96" => Ok(Self::OpusMobile96),
            "opus160" => Ok(Self::OpusMobile160),
            "mp3192" => Ok(Self::Mp3Compatibility192),
            "mp3320" => Ok(Self::Mp3Compatibility320),
            "downsample" => Ok(Self::Downsample2448),
            "custom" => Ok(Self::Custom),
            _ => Err("invalid stream_profile; allowed: original, lossless, opus96, opus160, mp3192, mp3320, downsample, custom"),
        }
    }

    pub fn from_config_str(s: &str) -> Self {
        Self::from_config_str_strict(s).unwrap_or(Self::Original)
    }
    pub fn needs_transcode(&self) -> bool {
        !matches!(self, Self::Original | Self::LosslessCompatible)
    }
    pub fn target_codec(&self) -> &'static str {
        match self {
            Self::Original | Self::LosslessCompatible => "original",
            Self::OpusMobile96 | Self::OpusMobile160 => "opus",
            Self::Mp3Compatibility192 | Self::Mp3Compatibility320 => "mp3",
            Self::Downsample2448 => "pcm",
            Self::Custom => "original",
        }
    }
    pub fn bitrate(&self) -> Option<u32> {
        match self {
            Self::OpusMobile96 => Some(96000),
            Self::OpusMobile160 => Some(160000),
            Self::Mp3Compatibility192 => Some(192000),
            Self::Mp3Compatibility320 => Some(320000),
            _ => None,
        }
    }
    pub fn target_sample_rate(&self, original: u32) -> u32 {
        match self {
            Self::Downsample2448 => original.min(48000),
            _ => original,
        }
    }
    pub fn target_bit_depth(&self, original: u32) -> u32 {
        match self {
            Self::Downsample2448 => original.min(24),
            _ => original,
        }
    }
}
impl std::fmt::Display for StreamProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original => write!(f, "original"),
            Self::LosslessCompatible => write!(f, "lossless"),
            Self::OpusMobile96 => write!(f, "opus96"),
            Self::OpusMobile160 => write!(f, "opus160"),
            Self::Mp3Compatibility192 => write!(f, "mp3192"),
            Self::Mp3Compatibility320 => write!(f, "mp3320"),
            Self::Downsample2448 => write!(f, "downsample"),
            Self::Custom => write!(f, "custom"),
        }
    }
}

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum RoomMode {
    Party,
    Relax,
    Custom,
}

impl RoomMode {
    pub fn from_config_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "party" => Self::Party,
            "relax" => Self::Relax,
            _ => Self::Custom,
        }
    }
}
impl std::fmt::Display for RoomMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Party => write!(f, "party"),
            Self::Relax => write!(f, "relax"),
            Self::Custom => write!(f, "custom"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomGroup {
    pub id: Uuid,
    pub name: String,
    pub mode: RoomMode,
    pub receiver_ids: Vec<String>,
    pub volumes: HashMap<String, u32>,
    pub active: bool,
    pub chain_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamSource {
    pub id: Uuid,
    pub url: String,
    pub stream_type: String,
    pub name: Option<String>,
    pub genre: Option<String>,
    pub description: Option<String>,
    pub logo_url: Option<String>,
    pub codec: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodcastEpisodeDb {
    pub id: Uuid,
    pub source_id: Uuid,
    pub title: String,
    pub audio_url: String,
    pub pub_date: Option<String>,
    pub duration_secs: Option<u64>,
    pub played: bool,
    pub position_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AudioFormatPolicy {
    LosslessOnly,
    StandardOnly,
    DirectPlay,
}

impl AudioFormatPolicy {
    pub fn from_config_str_strict(s: &str) -> Result<Self, &'static str> {
        match s.to_lowercase().as_str() {
            "lossless" => Ok(Self::LosslessOnly),
            "standard" => Ok(Self::StandardOnly),
            "direct" => Ok(Self::DirectPlay),
            _ => Err("invalid format_policy; allowed: lossless, standard, direct"),
        }
    }

    pub fn from_config_str(s: &str) -> Self {
        Self::from_config_str_strict(s).unwrap_or(Self::LosslessOnly)
    }

    pub fn requires_transcode(&self, format: &AudioFormat, profile: &ResourceProfile) -> bool {
        match self {
            Self::LosslessOnly => profile.max_transcodes() == 0 && format.is_lossless(),
            Self::StandardOnly => format.is_lossless(),
            Self::DirectPlay => false,
        }
    }
}

impl std::fmt::Display for AudioFormatPolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LosslessOnly => write!(f, "lossless"),
            Self::StandardOnly => write!(f, "standard"),
            Self::DirectPlay => write!(f, "direct"),
        }
    }
}

// ── M2: Server Domain Types ──────────────────────────────────────────────────
//
// These types implement the architectural concepts described in the Michi Link v1
// contract. They are intentionally separate from wire DTOs and from infrastructure
// crates (no Axum, no sqlx, no tokio — only std + serde + uuid).
//
// Dependency direction: michi-core → nothing internal.

// ── PlaybackTarget ───────────────────────────────────────────────────────────

/// The destination to which a [`PlaybackSession`] directs audio.
///
/// Corresponds to the `playback_target` concept in Michi Link v1.
/// Clients send high-level intents (e.g., "play on Living Room") and
/// Michi Server resolves the concrete endpoint here.
///
/// **Mobile MUST NOT need to know UDP ports, RTP SSRC, or session tokens.**
/// All transport details are owned by Micro Server + Michi Stream.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlaybackTarget {
    /// Audio is routed to the server's local audio output or HTTP streaming.
    Local,
    /// Audio is sent to a paired Michi Stream receiver identified by `receiver_id`.
    Receiver { receiver_id: Uuid },
    /// Audio is sent to all receivers belonging to a named zone.
    Room { room_id: String },
}

impl PlaybackTarget {
    /// Returns a display-friendly label for this target.
    pub fn label(&self) -> String {
        match self {
            Self::Local => "Local".into(),
            Self::Receiver { receiver_id } => format!("Receiver:{receiver_id}"),
            Self::Room { room_id } => format!("Room:{room_id}"),
        }
    }

    /// Returns `true` if this target requires an active audio endpoint session.
    pub fn requires_endpoint_session(&self) -> bool {
        matches!(self, Self::Receiver { .. } | Self::Room { .. })
    }
}

impl std::fmt::Display for PlaybackTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label())
    }
}

// ── AudioEndpoint ────────────────────────────────────────────────────────────

/// Connection state of an audio endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointConnectionState {
    /// Endpoint was discovered but not yet authenticated/paired.
    Discovered,
    /// Endpoint is paired and idle (no active session).
    Paired,
    /// Endpoint is paired and has an active playback session.
    Active,
    /// Endpoint was previously paired but is not currently reachable.
    Offline,
}

/// A hardware-agnostic audio sink that can receive audio from Micro Server.
///
/// `AudioEndpoint` separates the *device* concept from the *zone* concept.
/// A single `AudioEndpoint` is typically backed by one `Michi Stream` receiver,
/// but the abstraction allows future backends (ALSA, Snapcast, etc.).
///
/// **Do NOT use `receiver_hardware_id` directly as a UX concept.** Always go
/// through [`Zone`] for user-facing operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioEndpoint {
    /// Stable, opaque identifier for this endpoint in the server's registry.
    pub id: Uuid,
    /// Human-readable display name (e.g., "Living Room Stream").
    pub name: String,
    /// The michi_id of the underlying hardware device, if known.
    pub hardware_michi_id: Option<String>,
    /// Backend type: "michi_stream", "snapcast", "alsa", etc.
    pub backend_type: String,
    /// Current connection state of this endpoint.
    pub state: EndpointConnectionState,
    /// ID of the active playback session on this endpoint, if any.
    pub active_session_id: Option<Uuid>,
    /// Supported audio codecs derived from the physical device — NEVER invented.
    pub supported_codecs: Vec<String>,
    /// Maximum certified sample rate (Hz). Only values verified against hardware.
    pub max_sample_rate: u32,
    /// Maximum certified bit depth. Only values verified against hardware.
    pub max_bit_depth: u32,
}

impl AudioEndpoint {
    /// Returns `true` if this endpoint can accept a new session right now.
    pub fn is_available(&self) -> bool {
        matches!(self.state, EndpointConnectionState::Paired)
    }
}

// ── Zone ────────────────────────────────────────────────────────────────────

/// A user-facing musical destination that maps to one or more [`AudioEndpoint`]s.
///
/// `Zone` is the UX concept; `AudioEndpoint` is the hardware concept.
/// "Play in Living Room" addresses a `Zone`, not a receiver hardware ID.
///
/// Initially a zone maps 1:1 to a single endpoint. Multi-receiver synchronized
/// zones require physical clock sync certification before being enabled.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Zone {
    /// Stable identifier for this zone (user-visible, e.g., "living-room").
    pub id: String,
    /// Display name shown in the UI.
    pub name: String,
    /// The audio endpoint(s) belonging to this zone.
    /// Typically one endpoint; multiple require certified sync.
    pub endpoint_ids: Vec<Uuid>,
    /// Zone-level volume (0–100). Individual endpoints may have further adjustments.
    pub volume: u8,
    /// Whether this zone is currently muted.
    pub muted: bool,
}

impl Zone {
    /// Returns `true` when the zone has at least one configured endpoint.
    pub fn has_endpoints(&self) -> bool {
        !self.endpoint_ids.is_empty()
    }
}

// ── LibrarySource ────────────────────────────────────────────────────────────

/// Describes a single source of music content for the library.
///
/// Replaces the ad-hoc `Vec<PathBuf>` pattern scattered across the codebase.
/// The architecture must not depend on a single `MICHI_MUSIC_PATH` env var;
/// multiple sources of different types must be possible without structural change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySourceType {
    /// Local filesystem path accessible to the server process.
    Local,
    // Future: Smb, Nfs, Usb — not implemented, here for forward-compatibility
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibrarySource {
    /// Stable opaque identifier for this source.
    pub id: Uuid,
    /// Human-readable label (e.g., "Main Library").
    pub label: String,
    /// The type of storage backend.
    pub source_type: LibrarySourceType,
    /// The filesystem path (for `Local` sources). Internal only — never exposed via Michi Link.
    pub internal_path: std::path::PathBuf,
    /// Whether this source is currently enabled for scanning.
    pub enabled: bool,
    /// Last known scan status message.
    pub scan_status: Option<String>,
}

impl LibrarySource {
    /// Create a local filesystem library source.
    pub fn local(label: impl Into<String>, path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            source_type: LibrarySourceType::Local,
            internal_path: path.into(),
            enabled: true,
            scan_status: None,
        }
    }
}

#[cfg(test)]
mod m2_domain_tests {
    use super::*;

    #[test]
    fn playback_target_local_does_not_require_endpoint() {
        assert!(!PlaybackTarget::Local.requires_endpoint_session());
    }

    #[test]
    fn playback_target_receiver_requires_endpoint() {
        let id = Uuid::new_v4();
        assert!(PlaybackTarget::Receiver { receiver_id: id }.requires_endpoint_session());
    }

    #[test]
    fn playback_target_room_requires_endpoint() {
        assert!(PlaybackTarget::Room {
            room_id: "living-room".into()
        }
        .requires_endpoint_session());
    }

    #[test]
    fn playback_target_serialises_with_type_tag() {
        let t = PlaybackTarget::Receiver {
            receiver_id: Uuid::nil(),
        };
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains("\"type\":\"receiver\""));
        assert!(json.contains("receiver_id"));
    }

    #[test]
    fn audio_endpoint_availability() {
        let ep = AudioEndpoint {
            id: Uuid::new_v4(),
            name: "Test Stream".into(),
            hardware_michi_id: None,
            backend_type: "michi_stream".into(),
            state: EndpointConnectionState::Paired,
            active_session_id: None,
            supported_codecs: vec!["pcm_s16le".into()],
            max_sample_rate: 48_000,
            max_bit_depth: 16,
        };
        assert!(ep.is_available());
        let ep_active = AudioEndpoint {
            state: EndpointConnectionState::Active,
            ..ep.clone()
        };
        assert!(!ep_active.is_available());
    }

    #[test]
    fn zone_has_endpoints_check() {
        let mut z = Zone {
            id: "living-room".into(),
            name: "Living Room".into(),
            endpoint_ids: vec![],
            volume: 50,
            muted: false,
        };
        assert!(!z.has_endpoints());
        z.endpoint_ids.push(Uuid::new_v4());
        assert!(z.has_endpoints());
    }

    #[test]
    fn library_source_local_constructor() {
        let src = LibrarySource::local("Music", "/srv/music");
        assert_eq!(src.source_type, LibrarySourceType::Local);
        assert!(src.enabled);
        assert_eq!(src.internal_path.to_string_lossy(), "/srv/music");
    }
}
