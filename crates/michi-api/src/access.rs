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

/// Canonical granular authorization scopes for Michi Hub Server (MSH01/MSH02 + K22-R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccessScope {
    #[serde(rename = "catalog.read")]
    CatalogRead,
    #[serde(rename = "stream.read")]
    StreamRead,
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
        Self::StreamRead,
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
        Self::StreamRead,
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
            Self::StreamRead => "stream.read",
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
            "stream.read" => Some(Self::StreamRead),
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

    /// Explicit prerequisite scopes enforced by `validate_scope_dependencies` (R3-B03).
    pub fn required_prerequisites(&self) -> &'static [AccessScope] {
        match self {
            Self::PlaylistWrite => &[Self::PlaylistRead],
            Self::PlaybackControl => &[Self::PlaybackRead],
            Self::QueueWrite => &[Self::PlaybackRead],
            Self::OutputControl => &[Self::OutputRead],
            Self::RoomsManage => &[Self::OutputRead],
            Self::SettingsWriteSafe => &[Self::SettingsRead],
            Self::SyncWrite => &[Self::SyncRead],
            _ => &[],
        }
    }
}

/// Validates that a scope set satisfies explicit read-before-write/control dependencies.
pub fn validate_scope_dependencies(scopes: &BTreeSet<AccessScope>) -> Result<(), String> {
    for scope in scopes {
        for prereq in scope.required_prerequisites() {
            if !scopes.contains(prereq) {
                return Err(format!(
                    "scope '{}' requires prerequisite scope '{}'",
                    scope.as_str(),
                    prereq.as_str()
                ));
            }
        }
    }
    Ok(())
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

/// Fail-closed typed resource allowlist parsed from `device_access_grants.resources_json` (R3-B02).
///
/// `None` on a field means no additional per-resource narrowing beyond the principal's scopes.
/// `Some(set)` restricts access exclusively to the listed IDs (empty set = deny all).
/// Unknown keys or non-array/wildcard values ALWAYS fail closed during parsing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceAllowlist {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlists: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outputs: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rooms: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination_roots: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aircat_assets: Option<BTreeSet<String>>,
}

impl ResourceAllowlist {
    pub fn is_empty(&self) -> bool {
        self.playlists.is_none()
            && self.outputs.is_none()
            && self.rooms.is_none()
            && self.destination_roots.is_none()
            && self.aircat_assets.is_none()
    }
}

pub fn parse_resources_json(raw: &str) -> Result<ResourceAllowlist, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("invalid resources_json: {e}"))?;
    let Some(obj) = val.as_object() else {
        return Err("resources_json must be a JSON object".to_string());
    };

    let mut out = ResourceAllowlist::default();
    for (k, v) in obj {
        let Some(arr) = v.as_array() else {
            return Err(format!("resource restriction '{k}' must be a JSON array"));
        };
        let mut set = BTreeSet::new();
        for item in arr {
            let Some(s) = item.as_str() else {
                return Err(format!(
                    "resource restriction '{k}' contains non-string entry"
                ));
            };
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed == "*" || trimmed.len() > 200 {
                return Err(format!(
                    "resource restriction '{k}' contains invalid or wildcard entry"
                ));
            }
            set.insert(trimmed.to_string());
        }
        match k.as_str() {
            "playlists" => out.playlists = Some(set),
            "outputs" => out.outputs = Some(set),
            "rooms" => out.rooms = Some(set),
            "destination_roots" => out.destination_roots = Some(set),
            "aircat_assets" => out.aircat_assets = Some(set),
            unknown => {
                // R3-B02 fail-closed: unknown resource restriction MUST NOT degrade into wildcard!
                return Err(format!(
                    "unknown resource restriction key '{unknown}' cannot be enforced"
                ));
            }
        }
    }
    Ok(out)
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
    pub expired: bool,
    pub scopes: BTreeSet<AccessScope>,
    pub resources: ResourceAllowlist,
    pub preset_profile: Option<String>,
    pub expires_at: Option<String>,
}

impl AuthenticatedPrincipal {
    pub fn is_admin(&self) -> bool {
        self.auth_kind == PrincipalAuthKind::AdminUser && !self.revoked && !self.expired
    }

    pub fn has_scope(&self, scope: AccessScope) -> bool {
        if self.revoked || self.expired {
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
        if self.revoked || self.expired {
            return Vec::new();
        }
        self.scopes.iter().map(AccessScope::as_str).collect()
    }

    pub fn allows_playlist(&self, playlist_id: &str) -> bool {
        if self.revoked || self.expired {
            return false;
        }
        if self.is_admin() {
            return true;
        }
        match &self.resources.playlists {
            None => true,
            Some(allowed) => allowed.contains(playlist_id),
        }
    }

    pub fn allows_output(&self, output_id: &str) -> bool {
        if self.revoked || self.expired {
            return false;
        }
        if self.is_admin() {
            return true;
        }
        match &self.resources.outputs {
            None => true,
            Some(allowed) => allowed.contains(output_id),
        }
    }

    pub fn allows_room(&self, room_id: &str) -> bool {
        if self.revoked || self.expired {
            return false;
        }
        if self.is_admin() {
            return true;
        }
        match &self.resources.rooms {
            None => true,
            Some(allowed) => allowed.contains(room_id),
        }
    }

    pub fn allows_destination_root(&self, root_id: &str) -> bool {
        if self.revoked || self.expired {
            return false;
        }
        if self.is_admin() {
            return true;
        }
        match &self.resources.destination_roots {
            None => true,
            Some(allowed) => allowed.contains(root_id),
        }
    }

    pub fn allows_aircat_asset(&self, asset_id: &str) -> bool {
        if self.revoked || self.expired {
            return false;
        }
        if self.is_admin() {
            return true;
        }
        match &self.resources.aircat_assets {
            None => true,
            Some(allowed) => allowed.contains(asset_id),
        }
    }

    pub fn grant_status(&self) -> &'static str {
        if self.revoked {
            "revoked"
        } else if self.expired {
            "expired"
        } else if self.explicit_grant {
            "explicit"
        } else if self.is_admin() {
            "admin_session"
        } else {
            "default_minimal"
        }
    }
}

/// R3-B01 (K22-DEF-01): Conservative minimal defaults when no explicit grant exists in DB.
/// NEVER grants write, playback control, queue mutation, sync, stream bytes, or AirCat by default.
pub fn default_scopes_for_kind(kind: PrincipalAuthKind) -> BTreeSet<AccessScope> {
    match kind {
        PrincipalAuthKind::AdminUser => AccessScope::ALL.iter().copied().collect(),
        PrincipalAuthKind::NonAdminUser
        | PrincipalAuthKind::PinDevice
        | PrincipalAuthKind::HomeMember => [
            AccessScope::HubRead,
            AccessScope::CatalogRead,
            AccessScope::PlaylistRead,
            AccessScope::PlaybackRead,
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
    RequireAllScopes(&'static [AccessScope]),
    Deny,
}

/// Default-deny authorization policy table mapping `(HTTP Method, path)` to the exact required scope(s).
pub fn route_policy_for(method: &Method, path: &str) -> RoutePolicy {
    // Reject non-normalized paths fail-closed (no traversal or double-slash middleware bypass).
    if !path.starts_with('/')
        || path.contains("//")
        || path.contains("/../")
        || path.contains("/./")
        || path.ends_with("/..")
        || path.ends_with("/.")
        || path.contains('\\')
        || path.to_ascii_lowercase().contains("%2e")
        || path.to_ascii_lowercase().contains("%2f")
    {
        return RoutePolicy::Deny;
    }

    // Public claim/svg paths under /api/v1/pair/qr/ are served via public router,
    // never admin-only even if matched defensively here.
    if path.starts_with("/api/v1/pair/qr/") && (path.ends_with("/claim") || path.ends_with("/svg"))
    {
        return RoutePolicy::AnyAuthenticated;
    }

    // 1. Self-service access introspection and own scope requests
    if path == "/api/v1/access/me" && method == Method::GET {
        return RoutePolicy::AnyAuthenticated;
    }
    if path == "/api/v1/access/requests" && matches!(*method, Method::GET | Method::POST) {
        return RoutePolicy::AnyAuthenticated;
    }

    // 2. Strict Admin-only namespaces (security, identity, backup, maintenance, integrations, admin ACL, policy)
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
        || path == "/api/v1/policy/lan"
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

    // 3. Hub summary & caller activity projection
    if path == "/api/v1/hub/summary" && method == Method::GET {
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

    // 5. AirCat pull & push vs raw track download & audio streaming (strictly separated from catalog.read!)
    if path.starts_with("/api/v1/aircat/push") {
        return match *method {
            Method::GET | Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::AircatPush)
            }
            _ => RoutePolicy::Deny,
        };
    }
    // R4-A01: Observing AirCat readiness/status requires a verified Home or Admin session with
    // read-only `hub.read` (enforced with Home/Admin auth-kind check in v1_auth_middleware),
    // strictly separated from `aircat.pull` transfer authority.
    if path == "/api/v1/aircat/status" {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::HubRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/v1/aircat/manifest" || path.starts_with("/api/v1/aircat/download/") {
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

    // Audio byte streaming strictly requires `stream.read` (NEVER granted by `catalog.read` alone — R3-ADV-02)
    if path == "/api/v1/stream/handoff/offer" {
        return if method == Method::POST {
            RoutePolicy::RequireAllScopes(&[
                AccessScope::PlaybackControl,
                AccessScope::OutputControl,
            ])
        } else {
            RoutePolicy::Deny
        };
    }
    if path.starts_with("/api/v1/stream/") || path.starts_with("/api/v1/hls/") {
        return if method == Method::GET || method == Method::HEAD {
            RoutePolicy::RequireScope(AccessScope::StreamRead)
        } else {
            RoutePolicy::Deny
        };
    }

    // 6. Catalog metadata, search, albums, artwork, insights, history, favorites, bookmarks
    if path == "/api/v1/tracks"
        || path.starts_with("/api/v1/tracks/")
        || path == "/api/v1/albums"
        || path.starts_with("/api/v1/albums/")
        || path == "/api/v1/search"
        || path == "/api/v1/search/advanced"
        || path.starts_with("/api/v1/artwork/")
        || path.starts_with("/api/v1/artists/")
        || path == "/api/v1/starred"
        || path == "/api/v1/history/stats"
        || path == "/api/v1/history/export"
    {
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
    if path.starts_with("/api/v1/playlists/") && path.ends_with("/play") {
        return if method == Method::POST {
            RoutePolicy::RequireAllScopes(&[
                AccessScope::PlaylistRead,
                AccessScope::PlaybackControl,
                AccessScope::QueueWrite,
            ])
        } else {
            RoutePolicy::Deny
        };
    }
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
        if path.ends_with("/volume") {
            return if method == Method::POST {
                RoutePolicy::RequireScope(AccessScope::OutputControl)
            } else {
                RoutePolicy::Deny
            };
        }
        if path.ends_with("/play") || path.ends_with("/stop") {
            return if method == Method::POST {
                RoutePolicy::RequireAllScopes(&[
                    AccessScope::PlaybackControl,
                    AccessScope::OutputControl,
                ])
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
            Method::GET => RoutePolicy::RequireScope(AccessScope::OutputRead),
            Method::PUT | Method::POST => RoutePolicy::RequireScope(AccessScope::OutputControl),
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
    if path.starts_with("/api/v1/playback-transfer/") {
        return if method == Method::POST {
            RoutePolicy::RequireAllScopes(&[
                AccessScope::PlaybackControl,
                AccessScope::OutputControl,
            ])
        } else {
            RoutePolicy::Deny
        };
    }
    if path.starts_with("/api/v1/playback/") || path.starts_with("/api/v1/player/") {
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
        if path.ends_with("/play") {
            return if method == Method::POST {
                RoutePolicy::RequireAllScopes(&[
                    AccessScope::PlaybackControl,
                    AccessScope::OutputControl,
                ])
            } else {
                RoutePolicy::Deny
            };
        }
        if path.ends_with("/volume") || path.ends_with("/mute") {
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

    // 11. Legacy `/api/*` routes (LC-02): canonical default-deny policy parity with `/api/v1/*`
    // without widening scopes or relaxing R3-NEW-02/V14 admin boundaries on destructive endpoints.
    if path == "/api/status" {
        return if method == Method::GET {
            RoutePolicy::AnyAuthenticated
        } else {
            RoutePolicy::Deny
        };
    }
    if (path == "/api/library/tracks" && method == Method::DELETE)
        || (path == "/api/library/scan" && method == Method::POST)
        || (path.starts_with("/api/tracks/") && matches!(*method, Method::DELETE | Method::PUT))
        || (path == "/api/playlists/import" && method == Method::POST)
        || (path.starts_with("/api/playlists/")
            && path.ends_with("/share")
            && matches!(*method, Method::POST | Method::DELETE))
    {
        return RoutePolicy::AdminOnly;
    }
    if path == "/api/library/stats"
        || path == "/api/tracks"
        || path.starts_with("/api/tracks/")
        || path == "/api/search"
        || path == "/api/albums"
        || path.starts_with("/api/albums/")
        || path == "/api/artists"
        || path.starts_with("/api/artists/")
        || path.starts_with("/api/artwork/")
        || path == "/api/history"
    {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::CatalogRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path.starts_with("/api/stream/") || path.starts_with("/api/hls/") {
        return if method == Method::GET || method == Method::HEAD {
            RoutePolicy::RequireScope(AccessScope::StreamRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/playlists" || path.starts_with("/api/playlists/") {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaylistRead),
            Method::POST | Method::PUT | Method::DELETE => {
                RoutePolicy::RequireScope(AccessScope::PlaylistWrite)
            }
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/playback/state" {
        return match *method {
            Method::GET => RoutePolicy::RequireScope(AccessScope::PlaybackRead),
            Method::POST => RoutePolicy::RequireScope(AccessScope::PlaybackControl),
            _ => RoutePolicy::Deny,
        };
    }
    if path == "/api/playback/record" {
        return if method == Method::POST {
            RoutePolicy::RequireScope(AccessScope::PlaybackControl)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/ws" {
        return if method == Method::GET {
            RoutePolicy::RequireScope(AccessScope::PlaybackRead)
        } else {
            RoutePolicy::Deny
        };
    }
    if path == "/api/sync" {
        return if method == Method::GET {
            RoutePolicy::RequireAllScopes(&[AccessScope::SyncRead, AccessScope::SyncWrite])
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
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1//tracks"),
            RoutePolicy::Deny
        );
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/tracks/../admin/access/grants"),
            RoutePolicy::Deny
        );
    }

    #[test]
    fn test_conservative_defaults_never_grant_write_or_control() {
        for kind in [
            PrincipalAuthKind::NonAdminUser,
            PrincipalAuthKind::PinDevice,
            PrincipalAuthKind::HomeMember,
        ] {
            let defaults = default_scopes_for_kind(kind);
            assert!(!defaults.contains(&AccessScope::PlaybackControl));
            assert!(!defaults.contains(&AccessScope::QueueWrite));
            assert!(!defaults.contains(&AccessScope::PlaylistWrite));
            assert!(!defaults.contains(&AccessScope::SyncWrite));
            assert!(!defaults.contains(&AccessScope::AircatPull));
            assert!(!defaults.contains(&AccessScope::AircatPush));
            assert!(!defaults.contains(&AccessScope::StreamRead));
        }
    }

    #[test]
    fn test_resources_json_fail_closed_on_unknown_key_or_wildcard() {
        assert!(parse_resources_json("{}").is_ok());
        assert!(parse_resources_json(r#"{"playlists":["pl-1"],"outputs":["out-1"]}"#).is_ok());
        assert!(parse_resources_json(r#"{"unknown_res":["a"]}"#).is_err());
        assert!(parse_resources_json(r#"{"playlists":["*"]}"#).is_err());
        assert!(parse_resources_json("[]").is_err());
    }

    #[test]
    fn test_admin_routes_strictly_protected() {
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/policy/lan"),
            RoutePolicy::AdminOnly
        );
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
    fn test_stream_and_download_separated_from_catalog_read() {
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/stream/123"),
            RoutePolicy::RequireScope(AccessScope::StreamRead)
        );
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/hls/123/seg0.ts"),
            RoutePolicy::RequireScope(AccessScope::StreamRead)
        );
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/download/123"),
            RoutePolicy::RequireScope(AccessScope::AircatPull)
        );
        assert_eq!(
            route_policy_for(&Method::GET, "/api/v1/tracks/123/download"),
            RoutePolicy::RequireScope(AccessScope::AircatPull)
        );
    }

    #[test]
    fn test_room_play_requires_both_playback_and_output_control() {
        assert_eq!(
            route_policy_for(&Method::POST, "/api/v1/rooms/r1/play"),
            RoutePolicy::RequireAllScopes(&[
                AccessScope::PlaybackControl,
                AccessScope::OutputControl
            ])
        );
    }
}
