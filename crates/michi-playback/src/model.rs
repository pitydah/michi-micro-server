use chrono::{DateTime, Utc};
use michi_core::Track;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::error::PlaybackError;
use crate::sink::AudioSink;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackLifecycle {
    #[default]
    Idle,
    Preparing,
    Buffering,
    AudioFlowing,
    Playing,
    Paused,
    Stopping,
    Stopped,
    Ended,
    Failed,
}

impl PlaybackLifecycle {
    pub fn is_playing(&self) -> bool {
        matches!(self, Self::AudioFlowing | Self::Playing)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Preparing => "preparing",
            Self::Buffering => "buffering",
            Self::AudioFlowing => "audio_flowing",
            Self::Playing => "playing",
            Self::Paused => "paused",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Ended => "ended",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "all",
            Self::One => "one",
        }
    }
}

impl std::str::FromStr for RepeatMode {
    type Err = ();
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "all" => Ok(Self::All),
            "one" | "track" => Ok(Self::One),
            _ => Ok(Self::Off),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct PcmFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bit_depth: u16,
}

impl Default for PcmFormat {
    fn default() -> Self {
        Self {
            sample_rate: 48000,
            channels: 2,
            bit_depth: 16,
        }
    }
}

impl PcmFormat {
    pub fn bytes_per_frame(&self) -> usize {
        (self.channels as usize) * (self.bit_depth as usize / 8)
    }

    pub fn bytes_for_duration_ms(&self, ms: u64) -> usize {
        ((self.sample_rate as u64 * ms * self.bytes_per_frame() as u64) / 1000) as usize
    }

    pub fn duration_ms_for_bytes(&self, bytes: usize) -> u64 {
        let bpf = self.bytes_per_frame();
        if bpf == 0 || self.sample_rate == 0 {
            return 0;
        }
        (bytes as u64 * 1000) / (self.sample_rate as u64 * bpf as u64)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SinkKind {
    Receiver,
    RoomGroup,
    Chain,
    Local,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SinkState {
    Preparing,
    Ready,
    AudioFlowing,
    Paused,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SinkSnapshot {
    pub sink_id: String,
    pub kind: SinkKind,
    pub state: SinkState,
    pub bytes_received: u64,
    pub bytes_sent_to_transport: u64,
    pub muted: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaybackOutputDescription {
    pub target_id: String,
    pub target_name: String,
    pub kind: String,
    pub receiver_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EngineSnapshot {
    pub lifecycle: PlaybackLifecycle,
    pub generation_id: u64,
    pub track_id: Option<Uuid>,
    pub current_track: Option<Track>,
    #[serde(default)]
    pub queue_index: Option<usize>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub volume: u8,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub previous_volume: Option<u8>,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub output: Option<PlaybackOutputDescription>,
    pub sinks: Vec<SinkSnapshot>,
    pub failed_sinks: Vec<SinkSnapshot>,
    pub track_bytes_decoded: u64,
    pub track_pcm_timeline_bytes: u64,
    pub network_bytes_sent_total: u64,
    pub bytes_decoded: u64,
    pub bytes_delivered: u64,
    pub output_health: String,
    pub last_error: Option<String>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub timeline_origin: CommandOrigin,
}

impl Default for EngineSnapshot {
    fn default() -> Self {
        Self {
            lifecycle: PlaybackLifecycle::Idle,
            generation_id: 0,
            track_id: None,
            current_track: None,
            queue_index: None,
            position_ms: 0,
            duration_ms: None,
            volume: 80,
            muted: false,
            previous_volume: Some(80),
            shuffle: false,
            repeat: RepeatMode::Off,
            output: None,
            sinks: Vec::new(),
            failed_sinks: Vec::new(),
            track_bytes_decoded: 0,
            track_pcm_timeline_bytes: 0,
            network_bytes_sent_total: 0,
            bytes_decoded: 0,
            bytes_delivered: 0,
            output_health: "none".to_string(),
            last_error: None,
            updated_at: Utc::now(),
            timeline_origin: CommandOrigin::Local,
        }
    }
}

impl EngineSnapshot {
    pub fn is_playing(&self) -> bool {
        self.lifecycle.is_playing()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum EngineEvent {
    LifecycleChanged {
        lifecycle: PlaybackLifecycle,
        track_id: Option<Uuid>,
    },
    TrackChanged {
        track_id: Option<Uuid>,
        index: usize,
    },
    PositionCheckpoint {
        track_id: Option<Uuid>,
        position_ms: u64,
    },
    Paused {
        track_id: Option<Uuid>,
        position_ms: u64,
    },
    Stopped,
    Seeked {
        track_id: Option<Uuid>,
        position_ms: u64,
    },
    Ended {
        track_id: Option<Uuid>,
    },
    Failed {
        error: String,
    },
    VolumeChanged {
        volume: u8,
    },
    ShuffleChanged {
        shuffle: bool,
    },
    RepeatChanged {
        repeat: RepeatMode,
    },
    QueueChanged {
        len: usize,
    },
    OutputChanged {
        output_health: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CommandOrigin {
    Local,
    Remote {
        origin_device_id: String,
        event_id: Uuid,
        sequence: Option<u64>,
        epoch: Option<u64>,
        #[serde(default)]
        boot_id: Option<Uuid>,
        #[serde(default)]
        lamport: Option<u64>,
    },
}

impl Default for CommandOrigin {
    fn default() -> Self {
        Self::Local
    }
}

impl CommandOrigin {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackedEngineEvent {
    pub event: EngineEvent,
    pub origin: CommandOrigin,
}

impl std::ops::Deref for TrackedEngineEvent {
    type Target = EngineEvent;
    fn deref(&self) -> &Self::Target {
        &self.event
    }
}

pub enum EngineCommand {
    Play {
        track: Box<Track>,
        sinks: Vec<Box<dyn AudioSink>>,
        output_desc: PlaybackOutputDescription,
        position_ms: u64,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    LoadTrack {
        track: Box<Track>,
        position_ms: u64,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    JumpToIndex {
        index: usize,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Pause {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Resume {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Seek {
        position_ms: u64,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Next {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Previous {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Stop {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    SetVolume {
        volume: u8,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    Mute {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<u8, PlaybackError>>,
    },
    Unmute {
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<u8, PlaybackError>>,
    },
    SetShuffle {
        shuffle: bool,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    SetRepeat {
        repeat: RepeatMode,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    SetQueue {
        tracks: Vec<Track>,
        current_index: usize,
        current_track_id: Option<Uuid>,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    SetQueueAndJump {
        tracks: Vec<Track>,
        index: usize,
        position_ms: u64,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    SetQueueAndSeek {
        tracks: Vec<Track>,
        current_index: usize,
        current_track_id: Option<Uuid>,
        position_ms: u64,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    InsertQueueItems {
        tracks: Vec<Track>,
        insert_index: usize,
        inserted_count: usize,
        current_index: usize,
        current_track_id: Option<Uuid>,
        place_next_in_play_order: bool,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    RemoveQueueItem {
        removed_index: usize,
        removed_track_id: Uuid,
        remaining_tracks: Vec<Track>,
        origin: CommandOrigin,
        respond_to: oneshot::Sender<Result<(), PlaybackError>>,
    },
    GetSnapshot {
        respond_to: oneshot::Sender<EngineSnapshot>,
    },
    Shutdown {
        respond_to: oneshot::Sender<()>,
    },
}

impl EngineCommand {
    pub fn origin(&self) -> CommandOrigin {
        match self {
            EngineCommand::Play { origin, .. }
            | EngineCommand::LoadTrack { origin, .. }
            | EngineCommand::JumpToIndex { origin, .. }
            | EngineCommand::Pause { origin, .. }
            | EngineCommand::Resume { origin, .. }
            | EngineCommand::Seek { origin, .. }
            | EngineCommand::Next { origin, .. }
            | EngineCommand::Previous { origin, .. }
            | EngineCommand::Stop { origin, .. }
            | EngineCommand::SetVolume { origin, .. }
            | EngineCommand::Mute { origin, .. }
            | EngineCommand::Unmute { origin, .. }
            | EngineCommand::SetShuffle { origin, .. }
            | EngineCommand::SetRepeat { origin, .. }
            | EngineCommand::SetQueue { origin, .. }
            | EngineCommand::SetQueueAndJump { origin, .. }
            | EngineCommand::SetQueueAndSeek { origin, .. }
            | EngineCommand::InsertQueueItems { origin, .. }
            | EngineCommand::RemoveQueueItem { origin, .. } => origin.clone(),
            EngineCommand::GetSnapshot { .. } | EngineCommand::Shutdown { .. } => {
                CommandOrigin::Local
            }
        }
    }
}
