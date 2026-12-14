use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use michi_config::Config;
use michi_playback::PlaybackEngineHandle;
use rumqttc::{AsyncClient, MqttOptions, Packet, QoS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tracing::{debug, error, info, warn};

/// Typed Home Assistant MQTT playback commands routed through the server's unified
/// musical command authority (LC-DEF-01 / TC05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaPlaybackCommand {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    SetVolume(u8),
}

/// Port implemented by `michi-api`'s unified musical command authority so Home Assistant MQTT
/// NEVER bypasses module gates, queue serialization, error propagation, or projection sync.
pub trait HaPlaybackCommander: Send + Sync {
    fn execute<'a>(
        &'a self,
        cmd: HaPlaybackCommand,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HaRuntimeStatus {
    pub enabled: bool,
    pub configured: bool,
    pub connected: bool,
    pub broker: Option<String>,
    pub discovery_published: bool,
    pub last_published_at: Option<String>,
    pub last_error: Option<String>,
}

static HA_STATUS: OnceLock<RwLock<HaRuntimeStatus>> = OnceLock::new();

fn ha_status_store() -> &'static RwLock<HaRuntimeStatus> {
    HA_STATUS.get_or_init(|| {
        RwLock::new(HaRuntimeStatus {
            enabled: true,
            configured: false,
            connected: false,
            broker: None,
            discovery_published: false,
            last_published_at: None,
            last_error: None,
        })
    })
}

pub fn get_runtime_status() -> HaRuntimeStatus {
    ha_status_store().read().unwrap().clone()
}

pub fn update_runtime_status<F>(f: F)
where
    F: FnOnce(&mut HaRuntimeStatus),
{
    if let Ok(mut status) = ha_status_store().write() {
        f(&mut status);
    }
}

const DISCOVERY_PREFIX: &str = "homeassistant";
const STATE_INTERVAL_SECS: u64 = 2;

fn build_sensor_config(object_id: &str, name: &str, icon: &str) -> Value {
    json!({
        "name": name,
        "unique_id": format!("michi_{}", object_id),
        "state_topic": format!("michi/{}/state", object_id),
        "icon": icon,
    })
}

fn build_button_config(object_id: &str, name: &str, icon: &str) -> Value {
    json!({
        "name": name,
        "unique_id": format!("michi_{}", object_id),
        "command_topic": format!("michi/{}/cmd", object_id),
        "icon": icon,
        "payload_press": "",
    })
}

struct HaEntity {
    domain: &'static str,
    object_id: &'static str,
    config: Value,
}

fn entities() -> Vec<HaEntity> {
    vec![
        HaEntity {
            domain: "sensor",
            object_id: "track_title",
            config: build_sensor_config("track_title", "Michi Track Title", "mdi:music"),
        },
        HaEntity {
            domain: "sensor",
            object_id: "artist",
            config: build_sensor_config("artist", "Michi Artist", "mdi:account-music"),
        },
        HaEntity {
            domain: "sensor",
            object_id: "album",
            config: build_sensor_config("album", "Michi Album", "mdi:album"),
        },
        HaEntity {
            domain: "sensor",
            object_id: "playback_status",
            config: build_sensor_config(
                "playback_status",
                "Michi Playback Status",
                "mdi:play-pause",
            ),
        },
        HaEntity {
            domain: "sensor",
            object_id: "volume",
            config: build_sensor_config("volume", "Michi Volume", "mdi:volume-high"),
        },
        HaEntity {
            domain: "sensor",
            object_id: "track_duration",
            config: build_sensor_config(
                "track_duration",
                "Michi Track Duration",
                "mdi:timer-outline",
            ),
        },
        HaEntity {
            domain: "sensor",
            object_id: "playback_position",
            config: build_sensor_config(
                "playback_position",
                "Michi Playback Position",
                "mdi:timer-play-outline",
            ),
        },
        HaEntity {
            domain: "sensor",
            object_id: "server_status",
            config: build_sensor_config("server_status", "Michi Server Status", "mdi:server"),
        },
        HaEntity {
            domain: "button",
            object_id: "play_pause",
            config: build_button_config("play_pause", "Michi Play/Pause", "mdi:play-pause"),
        },
        HaEntity {
            domain: "button",
            object_id: "play",
            config: build_button_config("play", "Michi Play", "mdi:play"),
        },
        HaEntity {
            domain: "button",
            object_id: "pause",
            config: build_button_config("pause", "Michi Pause", "mdi:pause"),
        },
        HaEntity {
            domain: "button",
            object_id: "stop",
            config: build_button_config("stop", "Michi Stop", "mdi:stop"),
        },
        HaEntity {
            domain: "button",
            object_id: "next_track",
            config: build_button_config("next_track", "Michi Next Track", "mdi:skip-next"),
        },
        HaEntity {
            domain: "button",
            object_id: "previous_track",
            config: build_button_config(
                "previous_track",
                "Michi Previous Track",
                "mdi:skip-previous",
            ),
        },
        HaEntity {
            domain: "number",
            object_id: "volume_set",
            config: json!({
                "name": "Michi Volume Set",
                "unique_id": "michi_volume_set",
                "command_topic": "michi/volume_set/cmd",
                "state_topic": "michi/volume_set/state",
                "icon": "mdi:volume-high",
                "min": 0,
                "max": 100,
                "step": 5,
            }),
        },
    ]
}

async fn publish_discovery(client: &AsyncClient) -> Result<(), String> {
    let mut err_count = 0;
    let mut last_err = String::new();
    for entity in entities() {
        let topic = format!(
            "{}/{}/michi_{}/config",
            DISCOVERY_PREFIX, entity.domain, entity.object_id
        );
        let payload = match serde_json::to_string(&entity.config) {
            Ok(p) => p,
            Err(e) => {
                let msg = format!(
                    "failed to serialize entity config for {}: {e}",
                    entity.object_id
                );
                error!("{msg}");
                err_count += 1;
                last_err = msg;
                continue;
            }
        };
        match client
            .publish(&topic, QoS::AtLeastOnce, true, payload)
            .await
        {
            Ok(_) => info!("published discovery for {}", entity.object_id),
            Err(e) => {
                let msg = format!(
                    "failed to publish discovery for {}: {}",
                    entity.object_id, e
                );
                warn!("{msg}");
                err_count += 1;
                last_err = msg;
            }
        }
    }
    if err_count > 0 {
        Err(format!(
            "Discovery publication incomplete ({err_count} errors, last: {last_err})"
        ))
    } else {
        Ok(())
    }
}

async fn publish_states(
    client: &AsyncClient,
    engine: &PlaybackEngineHandle,
    db: &SqlitePool,
) -> Result<(), String> {
    let snap = match engine.snapshot().await {
        Ok(s) => s,
        Err(e) => {
            let msg = format!("failed to get engine snapshot for HA: {e}");
            warn!("{msg}");
            return Err(msg);
        }
    };

    let (title, artist, album, track_duration_ms) = if let Some(ref track_id) = snap.track_id {
        match michi_db::get_track(db, track_id).await {
            Ok(Some(track)) => (
                track.title.unwrap_or_default(),
                track.artist.unwrap_or_default(),
                track.album.unwrap_or_default(),
                track.duration_ms.unwrap_or(0),
            ),
            _ => (String::new(), String::new(), String::new(), 0),
        }
    } else {
        (String::new(), String::new(), String::new(), 0)
    };

    let status = snap.lifecycle.as_str();
    let volume_pct = snap.volume as u32;

    let states = [
        ("track_title", title),
        ("artist", artist),
        ("album", album),
        ("playback_status", status.to_string()),
        ("volume", volume_pct.to_string()),
        ("track_duration", track_duration_ms.to_string()),
        ("playback_position", snap.position_ms.to_string()),
        ("server_status", "online".to_string()),
        ("volume_set", volume_pct.to_string()),
    ];

    let mut err_count = 0;
    let mut last_err = String::new();
    for (object_id, value) in &states {
        let topic = format!("michi/{object_id}/state");
        if let Err(e) = client
            .publish(&topic, QoS::AtLeastOnce, true, value.clone())
            .await
        {
            let msg = format!("failed to publish state for {object_id}: {e}");
            warn!("{msg}");
            err_count += 1;
            last_err = msg;
        }
    }
    if err_count > 0 {
        Err(format!(
            "State publication incomplete ({err_count} errors, last: {last_err})"
        ))
    } else {
        Ok(())
    }
}

/// Parses an incoming Home Assistant MQTT command topic/payload and delegates strictly to the
/// unified musical command authority (LC-DEF-01 / TC05). Returns `Ok(())` ONLY when the authority
/// confirms the transition; callers must NOT publish updated state on `Err`.
pub async fn dispatch_ha_command(
    topic: &str,
    payload: &str,
    commander: &dyn HaPlaybackCommander,
) -> Result<(), String> {
    let cmd = topic.trim_start_matches("michi/").trim_end_matches("/cmd");

    info!("received HA MQTT command: {} (payload: '{}')", cmd, payload);

    let parsed = match cmd {
        "play_pause" => HaPlaybackCommand::PlayPause,
        "play" => HaPlaybackCommand::Play,
        "pause" => HaPlaybackCommand::Pause,
        "stop" => HaPlaybackCommand::Stop,
        "next_track" | "next" => HaPlaybackCommand::Next,
        "previous_track" | "previous" => HaPlaybackCommand::Previous,
        "volume_set" => {
            if let Ok(val) = payload.trim().parse::<f64>() {
                if !val.is_finite() || !(0.0..=100.0).contains(&val) {
                    warn!("HA volume_set out of range: {}", payload);
                    return Err(format!("invalid volume_set payload: {payload}"));
                }
                HaPlaybackCommand::SetVolume((val.round() as u8).min(100))
            } else {
                warn!("HA volume_set invalid payload: {}", payload);
                return Err(format!("invalid volume_set payload: {payload}"));
            }
        }
        _ => {
            warn!("unknown HA command: {}", cmd);
            return Err(format!("unknown HA command: {cmd}"));
        }
    };

    if let Err(e) = commander.execute(parsed).await {
        warn!("HA command '{cmd}' rejected by playback authority: {e}");
        return Err(e);
    }
    Ok(())
}

async fn mqtt_connect(
    host: &str,
    port: u16,
    user: &Option<String>,
    pass: &Option<String>,
    client_id: &str,
) -> Result<(AsyncClient, rumqttc::EventLoop), rumqttc::ClientError> {
    let mut mqtt_opts = MqttOptions::new(client_id, host, port);
    mqtt_opts.set_keep_alive(Duration::from_secs(30));
    mqtt_opts.set_clean_session(true);
    if let (Some(u), Some(p)) = (user, pass) {
        mqtt_opts.set_credentials(u, p);
    }

    let (client, eventloop) = AsyncClient::new(mqtt_opts, 100);
    Ok((client, eventloop))
}

#[derive(Debug, Default, Clone)]
pub struct MqttAckTracker {
    discovery_pkids: std::collections::HashSet<u16>,
    state_pkids: std::collections::HashSet<u16>,
    discovery_in_flight: bool,
    expected_discovery_count: usize,
    acked_discovery_count: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AckOutcome {
    DiscoveryProgress { acked: usize, total: usize },
    DiscoveryCompleted,
    StateAcknowledged,
    Unclassified,
}

impl MqttAckTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_discovery_batch_start(&mut self, expected_count: usize) {
        self.discovery_pkids.clear();
        self.state_pkids.clear();
        self.acked_discovery_count = 0;
        self.expected_discovery_count = expected_count;
        self.discovery_in_flight = expected_count > 0;
    }

    pub fn on_outgoing_publish(&mut self, pkid: u16) {
        if self.discovery_in_flight
            && (self.discovery_pkids.len() + self.acked_discovery_count)
                < self.expected_discovery_count
        {
            self.discovery_pkids.insert(pkid);
        } else {
            self.state_pkids.insert(pkid);
        }
    }

    pub fn on_puback(&mut self, pkid: u16) -> AckOutcome {
        if self.discovery_pkids.remove(&pkid) {
            self.acked_discovery_count += 1;
            if self.acked_discovery_count >= self.expected_discovery_count
                && self.discovery_pkids.is_empty()
            {
                self.discovery_in_flight = false;
                AckOutcome::DiscoveryCompleted
            } else {
                AckOutcome::DiscoveryProgress {
                    acked: self.acked_discovery_count,
                    total: self.expected_discovery_count,
                }
            }
        } else if self.state_pkids.remove(&pkid) {
            AckOutcome::StateAcknowledged
        } else {
            AckOutcome::Unclassified
        }
    }

    pub fn on_disconnect(&mut self) {
        self.discovery_pkids.clear();
        self.state_pkids.clear();
        self.discovery_in_flight = false;
        self.acked_discovery_count = 0;
        self.expected_discovery_count = 0;
    }

    pub fn is_discovery_in_flight(&self) -> bool {
        self.discovery_in_flight
    }

    pub fn acked_discovery_count(&self) -> usize {
        self.acked_discovery_count
    }

    pub fn expected_discovery_count(&self) -> usize {
        self.expected_discovery_count
    }
}

pub async fn run(
    config: Config,
    engine: PlaybackEngineHandle,
    db: SqlitePool,
    commander: Arc<dyn HaPlaybackCommander>,
) {
    let host = match std::env::var("MICHI_MQTT_HOST") {
        Ok(h) => h,
        Err(_) => {
            update_runtime_status(|s| {
                s.configured = false;
                s.connected = false;
                s.broker = None;
            });
            error!("MICHI_MQTT_HOST not set, HA integration disabled");
            return;
        }
    };
    let port: u16 = std::env::var("MICHI_MQTT_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1883);
    let user = std::env::var("MICHI_MQTT_USER").ok();
    let pass = std::env::var("MICHI_MQTT_PASS").ok();
    let client_id = format!("michi_micro_{}", &config.server_id.to_string()[..8]);
    let broker_str = format!("{host}:{port}");

    update_runtime_status(|s| {
        s.configured = true;
        s.connected = false;
        s.discovery_published = false;
        s.broker = Some(broker_str.clone());
        s.last_error = None;
    });

    loop {
        info!("connecting to MQTT broker at {host}:{port}");

        let (client, mut eventloop) =
            match mqtt_connect(&host, port, &user, &pass, &client_id).await {
                Ok(c) => c,
                Err(e) => {
                    update_runtime_status(|s| {
                        s.connected = false;
                        s.discovery_published = false;
                        s.last_error = Some(e.to_string());
                    });
                    error!("failed to create MQTT client: {e}");
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };

        for cmd in &[
            "play_pause",
            "play",
            "pause",
            "stop",
            "next_track",
            "previous_track",
            "volume_set",
        ] {
            let topic = format!("michi/{cmd}/cmd");
            if let Err(e) = client.subscribe(&topic, QoS::AtLeastOnce).await {
                warn!("failed to subscribe to {topic}: {e}");
            }
        }

        info!("HA integration client initialized; waiting for broker ConnAck");
        let mut last_state_publish = tokio::time::Instant::now();
        let mut ack_tracker = MqttAckTracker::new();

        loop {
            let timeout = Duration::from_secs(STATE_INTERVAL_SECS)
                .checked_sub(last_state_publish.elapsed())
                .unwrap_or(Duration::ZERO);

            match tokio::time::timeout(timeout, eventloop.poll()).await {
                Ok(Ok(notification)) => match notification {
                    rumqttc::Event::Incoming(Packet::Publish(publish)) => {
                        let topic = publish.topic;
                        let payload = String::from_utf8_lossy(&publish.payload).to_string();
                        info!(
                            "received MQTT message on {}: {}",
                            &topic,
                            payload.chars().take(100).collect::<String>()
                        );
                        if topic.starts_with("michi/") {
                            match dispatch_ha_command(&topic, &payload, commander.as_ref()).await {
                                Ok(()) => {
                                    // Publish updated MQTT states ONLY after the unified authority confirms execution.
                                    if let Err(e) = publish_states(&client, &engine, &db).await {
                                        warn!(
                                            "failed to enqueue updated states after MQTT command: {e}"
                                        );
                                    }
                                    last_state_publish = tokio::time::Instant::now();
                                }
                                Err(e) => {
                                    warn!(
                                        "skipping post-command MQTT state publish because command failed: {e}"
                                    );
                                }
                            }
                        }
                    }
                    rumqttc::Event::Incoming(Packet::ConnAck(_)) => {
                        info!("MQTT connected/reconnected");
                        let expected = entities().len();
                        ack_tracker.on_discovery_batch_start(expected);

                        update_runtime_status(|s| {
                            s.connected = true;
                            s.discovery_published = false; // Pending broker PUBACK confirmation
                            s.last_error = None;
                        });

                        let disc_res = publish_discovery(&client).await;
                        let state_res = publish_states(&client, &engine, &db).await;

                        if let Err(ref e) = disc_res {
                            ack_tracker.on_disconnect();
                            update_runtime_status(|s| {
                                s.discovery_published = false;
                                s.last_error = Some(e.clone());
                            });
                        }
                        if let Err(ref e) = state_res {
                            warn!("failed to enqueue initial state publication: {e}");
                        }
                    }
                    rumqttc::Event::Outgoing(rumqttc::Outgoing::Publish(pkid)) => {
                        ack_tracker.on_outgoing_publish(pkid);
                    }
                    rumqttc::Event::Incoming(Packet::PubAck(puback)) => {
                        match ack_tracker.on_puback(puback.pkid) {
                            AckOutcome::DiscoveryCompleted => {
                                info!(
                                    "All {} Home Assistant discovery entities confirmed acknowledged by broker",
                                    entities().len()
                                );
                                update_runtime_status(|s| {
                                    if s.connected {
                                        s.discovery_published = true;
                                        s.last_error = None;
                                    }
                                });
                            }
                            AckOutcome::DiscoveryProgress { acked, total } => {
                                debug!(
                                    "MQTT broker acknowledged discovery packet (pkid: {}, acked: {}/{})",
                                    puback.pkid, acked, total
                                );
                            }
                            AckOutcome::StateAcknowledged => {
                                debug!(
                                    "MQTT broker acknowledged state packet (pkid: {})",
                                    puback.pkid
                                );
                                update_runtime_status(|s| {
                                    if s.connected {
                                        s.last_published_at = Some(chrono::Utc::now().to_rfc3339());
                                    }
                                });
                            }
                            AckOutcome::Unclassified => {
                                debug!(
                                    "MQTT broker acknowledged unclassified packet (pkid: {})",
                                    puback.pkid
                                );
                            }
                        }
                    }
                    rumqttc::Event::Incoming(Packet::Disconnect) => {
                        info!("MQTT broker disconnected");
                        ack_tracker.on_disconnect();
                        update_runtime_status(|s| {
                            s.connected = false;
                            s.discovery_published = false;
                        });
                    }
                    _ => {}
                },
                Ok(Err(e)) => {
                    ack_tracker.on_disconnect();
                    update_runtime_status(|s| {
                        s.connected = false;
                        s.discovery_published = false;
                        s.last_error = Some(format!("{e:?}"));
                    });
                    error!("MQTT error: {:?}", e);
                    break;
                }
                Err(_) => {
                    if get_runtime_status().connected {
                        if let Err(e) = publish_states(&client, &engine, &db).await {
                            warn!("failed to enqueue periodic HA state publication: {e}");
                        }
                    }
                    last_state_publish = tokio::time::Instant::now();
                }
            }
        }

        update_runtime_status(|s| {
            s.connected = false;
            s.discovery_published = false;
        });
        warn!("MQTT connection lost, reconnecting in 5 seconds...");
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_entity_count_consistency() {
        let ents = entities();
        assert_eq!(
            ents.len(),
            15,
            "Expected 15 canonical Home Assistant entities (8 sensors, 6 buttons, 1 number)"
        );
    }

    #[test]
    fn test_mqtt_ack_tracker_discovery_lifecycle() {
        let mut tracker = MqttAckTracker::new();
        assert!(!tracker.is_discovery_in_flight());

        // Start discovery batch for 3 entities
        tracker.on_discovery_batch_start(3);
        assert!(tracker.is_discovery_in_flight());
        assert_eq!(tracker.expected_discovery_count(), 3);
        assert_eq!(tracker.acked_discovery_count(), 0);

        // Outgoing discovery publishes: pkids 1, 2, 3
        tracker.on_outgoing_publish(1);
        tracker.on_outgoing_publish(2);
        tracker.on_outgoing_publish(3);

        // Outgoing state publishes: pkids 4, 5
        tracker.on_outgoing_publish(4);
        tracker.on_outgoing_publish(5);

        // State PUBACK arrives first -> must not complete discovery!
        assert_eq!(tracker.on_puback(4), AckOutcome::StateAcknowledged);
        assert!(tracker.is_discovery_in_flight());
        assert_eq!(tracker.acked_discovery_count(), 0);

        // Discovery PUBACK 1 arrives
        assert_eq!(
            tracker.on_puback(1),
            AckOutcome::DiscoveryProgress { acked: 1, total: 3 }
        );
        assert!(tracker.is_discovery_in_flight());

        // State PUBACK 5 arrives
        assert_eq!(tracker.on_puback(5), AckOutcome::StateAcknowledged);
        assert!(tracker.is_discovery_in_flight());

        // Discovery PUBACK 2 arrives
        assert_eq!(
            tracker.on_puback(2),
            AckOutcome::DiscoveryProgress { acked: 2, total: 3 }
        );
        assert!(tracker.is_discovery_in_flight());

        // Discovery PUBACK 3 arrives -> DiscoveryCompleted!
        assert_eq!(tracker.on_puback(3), AckOutcome::DiscoveryCompleted);
        assert!(!tracker.is_discovery_in_flight());
        assert_eq!(tracker.acked_discovery_count(), 3);

        // Subsequent unknown/unclassified packet
        assert_eq!(tracker.on_puback(99), AckOutcome::Unclassified);
    }

    #[test]
    fn test_mqtt_ack_tracker_disconnect_resets_state() {
        let mut tracker = MqttAckTracker::new();
        tracker.on_discovery_batch_start(5);
        tracker.on_outgoing_publish(10);
        tracker.on_outgoing_publish(11);

        tracker.on_disconnect();
        assert!(!tracker.is_discovery_in_flight());
        assert_eq!(tracker.expected_discovery_count(), 0);
        assert_eq!(tracker.acked_discovery_count(), 0);
        assert_eq!(tracker.on_puback(10), AckOutcome::Unclassified);
    }

    #[test]
    fn test_entities_count() {
        let ents = entities();
        assert!(ents.len() >= 12, "expected sensors + buttons + numbers");
    }

    #[test]
    fn test_discovery_prefix() {
        assert_eq!(DISCOVERY_PREFIX, "homeassistant");
    }

    #[test]
    fn test_entities_config_serializable() {
        for entity in entities() {
            let payload = serde_json::to_string(&entity.config);
            assert!(
                payload.is_ok(),
                "entity {} config should serialize",
                entity.object_id
            );
        }
    }

    #[tokio::test]
    async fn test_tc05_dispatch_ha_command_routes_via_authority_and_propagates_errors() {
        use std::sync::Mutex;

        struct RecordingCommander {
            received: Mutex<Vec<HaPlaybackCommand>>,
            reject_next: Mutex<bool>,
        }
        impl HaPlaybackCommander for RecordingCommander {
            fn execute<'a>(
                &'a self,
                cmd: HaPlaybackCommand,
            ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>> {
                Box::pin(async move {
                    if *self.reject_next.lock().unwrap() {
                        return Err("MODULE_DISABLED: playback disabled".to_string());
                    }
                    self.received.lock().unwrap().push(cmd);
                    Ok(())
                })
            }
        }

        let cmdr = RecordingCommander {
            received: Mutex::new(Vec::new()),
            reject_next: Mutex::new(false),
        };
        dispatch_ha_command("michi/play_pause/cmd", "", &cmdr)
            .await
            .unwrap();
        dispatch_ha_command("michi/volume_set/cmd", "73", &cmdr)
            .await
            .unwrap();
        dispatch_ha_command("michi/next_track/cmd", "", &cmdr)
            .await
            .unwrap();
        assert_eq!(
            *cmdr.received.lock().unwrap(),
            vec![
                HaPlaybackCommand::PlayPause,
                HaPlaybackCommand::SetVolume(73),
                HaPlaybackCommand::Next
            ]
        );

        // Out-of-range volume or unknown topic must be rejected
        assert!(dispatch_ha_command("michi/volume_set/cmd", "150", &cmdr)
            .await
            .is_err());
        assert!(dispatch_ha_command("michi/unknown/cmd", "", &cmdr)
            .await
            .is_err());

        // Authority rejection must propagate (caller skips false state publish)
        *cmdr.reject_next.lock().unwrap() = true;
        let err = dispatch_ha_command("michi/pause/cmd", "", &cmdr)
            .await
            .unwrap_err();
        assert!(err.contains("MODULE_DISABLED"));
    }
}
