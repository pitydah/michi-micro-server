use axum::http::Method;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Authentication modality that proved the caller's identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrincipalAuthKind {
    AdminUser,
    NonAdminUser,
    PinDevice,
    HomeMember,
}

impl PrincipalAuthKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AdminUser => "admin_user",
            Self::NonAdminUser => "non_admin_user",
            Self::PinDevice => "pin_device",
            Self::HomeMember => "home_member",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "admin_user" => Some(Self::AdminUser),
            "non_admin_user" => Some(Self::NonAdminUser),
            "pin_device" => Some(Self::PinDevice),
            "home_member" => Some(Self::HomeMember),
            _ => None,
        }
    }
}

/// Canonical granular authorization scopes for Michi Hub Server (MSH01/MSH02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccessScope {
    #[serde(rename = "catalog.read")]
    CatalogRead,
    #[serde(rename = "playlist.read")]
    PlaylistRead,
    #[serde(rename = "playlist.write")]
    PlaylistWrite,
    #[serde(rename = "playback.read")]
    PlaybackRead,
    #[serde(rename = "playback.control")]
    PlaybackControl,
    #[serde(rename = "queue.write")]
    QueueWrite,
    #[serde(rename = "output.read")]
    OutputRead,
    #[serde(rename = "output.control")]
    OutputControl,
    #[serde(rename = "rooms.manage")]
    RoomsManage,
    #[serde(rename = "aircat.pull")]
    AircatPull,
    #[serde(rename = "aircat.push")]
    AircatPush,
    #[serde(rename = "sync.read")]
    SyncRead,
    #[serde(rename = "sync.write")]
    SyncWrite,
    #[serde(rename = "hub.read")]
    HubRead,
    #[serde(rename = "library.maintenance")]
    LibraryMaintenance,
    #[serde(rename = "settings.read")]
    SettingsRead,
    #[serde(rename = "settings.write.safe")]
    SettingsWriteSafe,
    #[serde(rename = "device.manage")]
    DeviceManage,
    #[serde(rename = "security.admin")]
    SecurityAdmin,
    #[serde(rename = "maintenance.admin")]
    MaintenanceAdmin,
}

impl AccessScope {
    pub const ALL: &'static [AccessScope] = &[
        Self::CatalogRead,
        Self::PlaylistRead,
        Self::PlaylistWrite,
        Self::PlaybackRead,
        Self::PlaybackControl,
        Self::QueueWrite,
        Self::OutputRead,
        Self::OutputControl,
        Self::RoomsManage,
        Self::AircatPull,
        Self::AircatPush,
        Self::SyncRead,
        Self::SyncWrite,
        Self::HubRead,
        Self::LibraryMaintenance,
        Self::SettingsRead,
        Self::SettingsWriteSafe,
        Self::DeviceManage,
        Self::SecurityAdmin,
        Self::MaintenanceAdmin,
    ];

    pub const DELEGATABLE: &'static [AccessScope] = &[
        Self::CatalogRead,
        Self::PlaylistRead,
        Self::PlaylistWrite,
        Self::PlaybackRead,
        Self::PlaybackControl,
        Self::QueueWrite,
        Self::OutputRead,
        Self::OutputControl,
        Self::RoomsManage,
        Self::AircatPull,
        Self::AircatPush,
        Self::SyncRead,
        Self::SyncWrite,
        Self::HubRead,
        Self::LibraryMaintenance,
        Self::SettingsRead,
        Self::SettingsWriteSafe,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::CatalogRead => "catalog.read",
            Self::PlaylistRead => "playlist.read",
            Self::PlaylistWrite => "playlist.write",
            Self::PlaybackRead => "playback.read",
            Self::PlaybackControl => "playback.control",
            Self::QueueWrite => "queue.write",
            Self::OutputRead => "output.read",
            Self::OutputControl => "output.control",
            Self::RoomsManage => "rooms.manage",
            Self::AircatPull => "aircat.pull",
            Self::AircatPush => "aircat.push",
            Self::SyncRead => "sync.read",
            Self::SyncWrite => "sync.write",
            Self::HubRead => "hub.read",
            Self::LibraryMaintenance => "library.maintenance",
            Self::SettingsRead => "settings.read",
            Self::SettingsWriteSafe => "settings.write.safe",
            Self::DeviceManage => "device.manage",
            Self::SecurityAdmin => "security.admin",
            Self::MaintenanceAdmin => "maintenance.admin",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "catalog.read" => Some(Self::CatalogRead),
            "playlist.read" => Some(Self::PlaylistRead),
            "playlist.write" => Some(Self::PlaylistWrite),
            "playback.read" => Some(Self::PlaybackRead),
            "playback.control" => Some(Self::PlaybackControl),
            "queue.write" => Some(Self::QueueWrite),
            "output.read" => Some(Self::OutputRead),
            "output.control" => Some(Self::OutputControl),
            "rooms.manage" => Some(Self::RoomsManage),
            "aircat.pull" => Some(Self::AircatPull),
            "aircat.push" => Some(Self::AircatPush),
            "sync.read" => Some(Self::SyncRead),
            "sync.write" => Some(Self::SyncWrite),
            "hub.read" => Some(Self::HubRead),
            "library.maintenance" => Some(Self::LibraryMaintenance),
            "settings.read" => Some(Self::SettingsRead),
            "settings.write.safe" => Some(Self::SettingsWriteSafe),
            "device.manage" => Some(Self::DeviceManage),
            "security.admin" => Some(Self::SecurityAdmin),
            "maintenance.admin" => Some(Self::MaintenanceAdmin),
            _ => None,
        }
    }

    pub fn is_admin_only(&self) -> bool {
        matches!(
            self,
            Self::DeviceManage | Self::SecurityAdmin | Self::MaintenanceAdmin
        )
    }
}

/// UX preset profiles that always expand to explicit canonical scope lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetProfile {
    LibraryOnly,
    MusicControl,
    PlaylistCollab,
    Transfers,
    LimitedManage,
}

impl PresetProfile {
    pub const ALL: &'static [PresetProfile] = &[
        Self::LibraryOnly,
        Self::MusicControl,
        Self::PlaylistCollab,
        Self::Transfers,
        Self::LimitedManage,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LibraryOnly => "library_only",
            Self::MusicControl => "music_control",
            Self::PlaylistCollab => "playlist_collab",
            Self::Transfers => "transfers",
            Self::LimitedManage => "limited_manage",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "library_only" => Some(Self::LibraryOnly),
            "music_control" => Some(Self::MusicControl),
            "playlist_collab" => Some(Self::PlaylistCollab),
            "transfers" => Some(Self::Transfers),
            "limited_manage" => Some(Self::LimitedManage),
            _ => None,
        }
    }

    pub fn expand_scopes(&self) -> BTreeSet<AccessScope> {
        match self {
            Self::LibraryOnly => [
                AccessScope::HubRead,
                AccessScope::CatalogRead,
                AccessScope::PlaylistRead,
                AccessScope::PlaybackRead,
            ]
            .into_iter()
            .collect(),
            Self::MusicControl => [
                AccessScope::HubRead,
                AccessScope::CatalogRead,
                AccessScope::PlaylistRead,
                AccessScope::PlaybackRead,
                AccessScope::PlaybackControl,
                AccessScope::QueueWrite,
                AccessScope::OutputRead,
                AccessScope::OutputControl,
            ]
            .into_iter()
            .collect(),
            Self::PlaylistCollab => [
                AccessScope::HubRead,
                AccessScope::CatalogRead,
                AccessScope::PlaylistRead,
                AccessScope::PlaylistWrite,
                AccessScope::PlaybackRead,
            ]
            .into_iter()
            .collect(),
            Self::Transfers => [
                AccessScope::HubRead,
                AccessScope::CatalogRead,
                AccessScope::PlaylistRead,
                AccessScope::AircatPull,
                AccessScope::AircatPush,
                AccessScope::SyncRead,
                AccessScope::SyncWrite,
            ]
            .into_iter()
            .collect(),
            Self::LimitedManage => [
                AccessScope::HubRead,
                AccessScope::CatalogRead,
                AccessScope::PlaylistRead,
                AccessScope::PlaybackRead,
                AccessScope::OutputRead,
                AccessScope::OutputControl,
                AccessScope::RoomsManage,
                AccessScope::LibraryMaintenance,
                AccessScope::SettingsRead,
                AccessScope::SettingsWriteSafe,
            ]
            .into_iter()
            .collect(),
        }
    }
}

/// Typed authenticated principal attached to request extensions by `v1_auth_middleware`.
/// Derived exclusively from verified credentials and DB ACL state — NEVER from client headers or body.
#[derive(Debug, Clone)]
pub struct AuthenticatedPrincipal {
    pub principal_id: String,
    pub raw_subject_id: String,
    pub auth_kind: PrincipalAuthKind,
    pub server_identity: String,
    pub home_id: Option<String>,
    pub grant_revision: i64,
    pub explicit_grant: bool,
    pub revoked: bool,
    pub scopes: BTreeSet<AccessScope>,
    pub preset_profile: Option<String>,
    pub expires_at: Option<String>,
}

impl AuthenticatedPrincipal {
    pub fn is_admin(&self) -> bool {
        self.auth_kind == PrincipalAuthKind::AdminUser && !self.revoked
    }

    pub fn has_scope(&self, scope: AccessScope) -> bool {
        if self.revoked {
            return false;
        }
        if self.auth_kind == PrincipalAuthKind::AdminUser {
            return true;
        }
        if scope.is_admin_only() {
            return false;
        }
        self.scopes.contains(&scope)
    }

    pub fn scope_names(&self) -> Vec<&'static str> {
        if self.revoked {
            return Vec::new();
        }
        self.scopes.iter().map(AccessScope::as_str).collect()
    }
}

pub fn default_scopes_for_kind(kind: PrincipalAuthKind) -> BTreeSet<AccessScope> {
    match kind {
        PrincipalAuthKind::AdminUser => AccessScope::ALL.iter().copied().collect(),
        PrincipalAuthKind::NonAdminUser => [
            AccessScope::HubRead,
            AccessScope::CatalogRead,
            AccessScope::PlaylistRead,
            AccessScope::PlaybackRead,
        ]
        .into_iter()
        .collect(),
        PrincipalAuthKind::PinDevice => [
            AccessScope::HubRead,
            AccessScope::CatalogRead,
            AccessScope::PlaylistRead,
            AccessScope::PlaylistWrite,
            AccessScope::PlaybackRead,
            AccessScope::PlaybackControl,
            AccessScope::QueueWrite,
            AccessScope::SyncRead,
            AccessScope::SyncWrite,
        ]
        .into_iter()
        .collect(),
        PrincipalAuthKind::HomeMember => [
            AccessScope::HubRead,
            AccessScope::CatalogRead,
            AccessScope::PlaylistRead,
            AccessScope::PlaylistWrite,
            AccessScope::PlaybackRead,
            AccessScope::PlaybackControl,
            AccessScope::QueueWrite,
            AccessScope::AircatPull,
            AccessScope::SyncRead,
            AccessScope::SyncWrite,
        ]
        .into_iter()
        .collect(),
    }
}

pub fn parse_scopes_json(raw: &str) -> Result<BTreeSet<AccessScope>, String> {
    let items: Vec<String> =
        serde_json::from_str(raw).map_err(|e| format!("invalid scopes_json: {e}"))?;
    let mut set = BTreeSet::new();
    for item in items {
        let Some(scope) = AccessScope::parse(&item) else {
            return Err(format!("unknown scope in persisted grant: {item}"));
        };
        if !scope.is_admin_only() {
            set.insert(scope);
        }
    }
    Ok(set)
}

pub fn is_grant_expired(expires_at: Option<&str>) -> bool {
    let Some(raw) = expires_at else {
        return false;
    };
    match chrono::DateTime::parse_from_rfc3339(raw) {
        Ok(dt) => dt.with_timezone(&chrono::Utc) <= chrono::Utc::now(),
        // Malformed expiry timestamp fails closed.
        Err(_) => true,
    }
}

/// Route-level authorization policy evaluated by `v1_auth_middleware`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutePolicy {
    AdminOnly,
    AnyAuthenticated,
    RequireScope(AccessScope),
    Deny,
}

/// Default-deny authorization policy table mapping `(HTTP Method, path)` to the exact required scope.
pub fn route_policy_for(method: &Method, path: &str) -> RoutePolicy {
    // Public claim/svg paths under /api/v1/pair/qr/ are served via public router,
    // never admin-only even if matched defensively here.
    if path.starts_with("/api/v1/pair/qr/") && (path.ends_with("/claim") || path.ends_with("/svg"))
    {
        return RoutePolicy::AnyAuthenticated;
    }

    // 1. Self-service access introspection and scope requests
    if path == "/api/v1/access/me" && method == Method::GET {
        return RoutePolicy::AnyAuthenticated;
    }
    if path == "/api/v1/access/requests" && method == Method::POST {
        return RoutePolicy::AnyAuthenticated;
    }

    // 2. Strict Admin-only namespaces (security, identity, backup, maintenance, integrations, admin ACL)
    if path.starts_with("/api/v1/admin/")
        || path.starts_with("/api/v1/aircat/enrollment-qr")
        || path.starts_with("/api/v1/audit")
        || path.starts_with("/api/v1/backup")
        || path.starts_with("/api/v1/config")
        || path.starts_with("/api/v1/devices")
        || path.starts_with("/api/v1/diagnostics")
        || path.starts_with("/api/v1/health/")
        || path.starts_with("/api/v1/import")
        || path.starts_with("/api/v1/integrations")
        || path.starts_with("/api/v1/jobs")
        || path.starts_with("/api/v1/link/")
        || path.starts_with("/api/v1/modules")
        || path.starts_with("/api/v1/pair/sessions")
        || path.starts_with("/api/v1/pair/qr")
        || path.starts_with("/api/v1/setup")
        || path.starts_with("/api/v1/sources")
        || path.starts_with("/api/v1/webhook")
        || path.starts_with("/api/v1/transcode")
        || path.starts_with("/api/v1/update")
        || path.starts_with("/api/v1/sync/devices")
        || path.starts_with("/api/v1/sync/pair/")
    {
        return RoutePolicy::AdminOnly;
    }

    // /api/v1/home/* is admin-only EXCEPT /api/v1/home/dashboard (hub.read)
    if path == "/api/v1/home/dashboard" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::HubRead);
    }
    if path.starts_with("/api/v1/home") {
        return RoutePolicy::AdminOnly;
    }

    // /api/v1/settings/safe (delegated CAS settings) vs full admin /api/v1/settings
    if path == "/api/v1/settings/safe" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::SettingsRead),
            Method::PUT => RoutePolicy::RequireScope(AccessScope::SettingsWriteSafe),
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/settings") {
        return RoutePolicy::AdminOnly;
    }

    // 3. Hub summary, policy probe, activity projection
    if path == "/api/v1/hub/summary" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::HubRead);
    }
    if path == "/api/v1/policy/lan" && method == Method::POST {
        return RoutePolicy::RequireScope(AccessScope::HubRead);
    }
    if path == "/api/v1/activity/my" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::HubRead);
    }

    // 4. Library maintenance vs catalog read
    if path == "/api/v1/library/scan" && method == Method::POST {
        return RoutePolicy::RequireScope(AccessScope::LibraryMaintenance);
    }
    if path == "/api/v1/library/duplicates" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::LibraryMaintenance);
    }
    if matches!(path, "/api/v1/library/stats" | "/api/v1/library/health") && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::CatalogRead);
    }

    // 5. AirCat pull & push vs raw track download (no /download bypass!)
    if path.starts_with("/api/v1/aircat/push") {
        return match *method {
            Method::GET | Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::AircatPush)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/aircat/manifest"
        || path == "/api/v1/aircat/status"
        || path.starts_with("/api/v1/aircat/download/")
    {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::AircatPull)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/v1/aircat/authorize" && method == Method::POST {
        return RoutePolicy::RequireScope(AccessScope::AircatPull);
    }
    if (path.starts_with("/api/v1/download/")
        || (path.starts_with("/api/v1/tracks/") && path.ends_with("/download")))
        && method == Method::GET
    {
        return RoutePolicy::RequireScope(AccessScope::AircatPull);
    }

    // 6. Catalog, streaming, search, albums, artwork, insights, history, favorites, bookmarks
    if path == "/api/v1/tracks"
        || path.starts_with("/api/v1/tracks/")
        || path == "/api/v1/albums"
        || path.starts_with("/api/v1/albums/")
        || path == "/api/v1/search"
        || path == "/api/v1/search/advanced"
        || path.starts_with("/api/v1/stream/")
        || path.starts_with("/api/v1/hls/")
        || path.starts_with("/api/v1/artwork/")
        || path.starts_with("/api/v1/artists/")
        || path == "/api/v1/starred"
        || path == "/api/v1/history/stats"
        || path == "/api/v1/history/export"
    {
        if path == "/api/v1/stream/handoff/offer" && method == Method::POST {
            return RoutePolicy::RequireScope(AccessScope::PlaybackControl);
        }
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::CatalogRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/v1/history" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::CatalogRead),
            Method::DELETE => RoutePolicy::RequireScope(AccessScope::PlaylistWrite),
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/star/") || path.starts_with("/api/v1/rate/") {
        return match *method {
            Method::POST | Method::DELETE => RoutePolicy::RequireScope(AccessScope::PlaylistWrite),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/bookmarks" || path.starts_with("/api/v1/bookmarks/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::CatalogRead),
            Method::POST | Method::DELETE => RoutePolicy::RequireScope(AccessScope::PlaylistWrite),
            _ => RoutePolicy::Deny,
        };
    }

    // 7. Playlists & shares & radio & chains
    if path == "/api/v1/playlists" || path.starts_with("/api/v1/playlists/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaylistRead),
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::PlaylistWrite)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/shares" || path.starts_with("/api/v1/shares/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaylistRead),
            Method::POST | Method::DELETE => RoutePolicy::RequireScope(AccessScope::PlaylistWrite),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/radio/stations" || path.starts_with("/api/v1/radio/stations/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::CatalogRead),
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::PlaylistWrite)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/chains" || path.starts_with("/api/v1/chains/") {
        if path.ends_with("/play") || path.ends_with("/stop") || path.ends_with("/volume") {
            return if method == Method::POST {
                RoutePolicy::RequireScope(AccessScope::PlaybackControl)
            } else {
                RoutePolicy::Deny
            };
        }
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaybackRead),
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::PlaybackControl)
            }
            _ => RoutePolicy::Deny,
        };
    }

    // 8. Playback, queue, events, sessions, players
    if path == "/api/v1/playback/output" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaybackRead),
            Method::PUT | Method::POST => RoutePolicy::RequireScope(AccessScope::PlaybackControl),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/playback/state"
        || path.starts_with("/api/v1/playback/session/")
        || path == "/api/v1/sessions/active"
        || path == "/api/v1/events"
        || path == "/api/v1/events/sse"
    {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::PlaybackRead)
        } else if path == "/api/v1/playback/session/restore" && method == Method::POST {
            RoutePolicy::RequireScope(AccessScope::PlaybackControl)
        } else {
            RoutePolicy::Deny
        };
    }
    if path.starts_with("/api/v1/playback/")
        || path.starts_with("/api/v1/playback-transfer/")
        || path.starts_with("/api/v1/player/")
    {
        return if method == Method::POST {
            RoutePolicy::RequireScope(AccessScope::PlaybackControl)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/v1/players" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaybackRead),
            Method::POST => RoutePolicy::RequireScope(AccessScope::PlaybackControl),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/queue" || path == "/api/v1/queue/saved" || path == "/api/v1/queues" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaybackRead),
            Method::POST if path == "/api/v1/queues" => {
                RoutePolicy::RequireScope(AccessScope::QueueWrite)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/queue/") {
        return match *method {
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::QueueWrite)
            }
            _ => RoutePolicy::Deny,
        };
    }

    // 9. Receivers & Rooms (strictly separate admin pair/takeover/delete/test_pcm from delegated output/rooms)
    if path == "/api/v1/discovery/whisker" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::OutputRead);
    }
    if path == "/api/v1/receivers" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::OutputRead);
    }
    if path.starts_with("/api/v1/receivers/pair/")
        || path == "/api/v1/receivers/discover/pair"
        || path.ends_with("/auth")
        || path.ends_with("/takeover")
        || path.ends_with("/stream/test_pcm")
    {
        return RoutePolicy::AdminOnly;
    }
    if path == "/api/v1/receivers/groups" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::POST => RoutePolicy::RequireScope(AccessScope::RoomsManage),
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/receivers/groups/") && path.ends_with("/sync") {
        return if method == Method::POST {
            RoutePolicy::RequireScope(AccessScope::RoomsManage)
        } else {
            RoutePolicy::Deny
        };
    }
    if path.starts_with("/api/v1/receivers/") {
        if path.ends_with("/session/start")
            || path.ends_with("/session/stop")
            || path.ends_with("/volume")
            || path.ends_with("/heartbeat")
        {
            return if method == Method::POST {
                RoutePolicy::RequireScope(AccessScope::OutputControl)
            } else {
                RoutePolicy::Deny
            };
        }
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::DELETE => RoutePolicy::AdminOnly,
            _ => RoutePolicy::Deny,
        };
    }

    if path == "/api/v1/rooms" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::POST => RoutePolicy::RequireScope(AccessScope::RoomsManage),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/v1/rooms/status" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::OutputRead);
    }
    if path == "/api/v1/rooms/groups" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::POST => RoutePolicy::RequireScope(AccessScope::RoomsManage),
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/rooms/groups/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::RoomsManage)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path.starts_with("/api/v1/rooms/") {
        if path.ends_with("/play") || path.ends_with("/volume") || path.ends_with("/mute") {
            return if method == Method::POST {
                RoutePolicy::RequireScope(AccessScope::OutputControl)
            } else {
                RoutePolicy::Deny
            };
        }
        return RoutePolicy::Deny;
    }

    // 10. Sync & Change Journal
    if path == "/api/v1/changes" && method == Method::GET {
        return RoutePolicy::RequireScope(AccessScope::SyncRead);
    }
    if path == "/api/v1/sync/capabilities"
        || path == "/api/v1/sync/manifest"
        || path == "/api/v1/sync/manifest/delta"
        || (path.starts_with("/api/v1/sync/upload/") && path.ends_with("/status"))
    {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::SyncRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/v1/sync/state"
        || path == "/api/v1/sync/playlist"
        || path == "/api/v1/sync/upload/init"
        || path == "/api/v1/sync/upload/file"
        || (path.starts_with("/api/v1/sync/upload/") && path.ends_with("/chunk"))
    {
        return if method == Method::POST {
            RoutePolicy::RequireScope(AccessScope::SyncWrite)
        } else {
            RoutePolicy::Deny
        };
    }

    // Default deny for any unmapped route or method.
    RoutePolicy::Deny
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_deny_for_unknown_route() {
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/unregistered/secret"),
            RoutePolicy::Deny
        );
        assert_eq!(
            route_policy_for(&Method::DELETE, "/api/v1/tracks"),
            RoutePolicy::Deny
        );
    }

    #[test]
    fn test_admin_routes_strictly_protected() {
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/receivers/pair/start"),
            RoutePolicy::AdminOnly
        );
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/receivers/abc/takeover"),
            RoutePolicy::AdminOnly
        );
        assert_eq!(
            route_policy_for(&Method::DELETE, "/api/v1/receivers/abc"),
            RoutePolicy::AdminOnly
        );
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/integrations/listenbrainz"),
            RoutePolicy::AdminOnly
        );
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/admin/access/grants"),
            RoutePolicy::AdminOnly
        );
    }

    #[test]
    fn test_download_requires_aircat_pull() {
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/download/123"),
            RoutePolicy::RequireScope(AccessScope::AircatPull)
        );
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/tracks/123/download"),
            RoutePolicy::RequireScope(AccessScope::AircatPull)
        );
    }
}
