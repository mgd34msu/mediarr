//! Permissions: a bit set per user, with every permission of Overseerr and Jellyseerr at the
//! same value, and the few Mediarr adds for music above them.
//!
//! `ADMIN` holds every permission. A role is a named set of permissions offered when a user is
//! edited; what is stored is the set.

/// One permission, by its bit.
pub type Permission = i64;

pub const NONE: Permission = 0;
pub const ADMIN: Permission = 2;
pub const MANAGE_SETTINGS: Permission = 4;
pub const MANAGE_USERS: Permission = 8;
pub const MANAGE_REQUESTS: Permission = 16;
pub const REQUEST: Permission = 32;
pub const VOTE: Permission = 64;
pub const AUTO_APPROVE: Permission = 128;
pub const AUTO_APPROVE_MOVIE: Permission = 256;
pub const AUTO_APPROVE_TV: Permission = 512;
pub const REQUEST_4K: Permission = 1024;
pub const REQUEST_4K_MOVIE: Permission = 2048;
pub const REQUEST_4K_TV: Permission = 4096;
pub const REQUEST_ADVANCED: Permission = 8192;
pub const REQUEST_VIEW: Permission = 16384;
pub const AUTO_APPROVE_4K: Permission = 32768;
pub const AUTO_APPROVE_4K_MOVIE: Permission = 65536;
pub const AUTO_APPROVE_4K_TV: Permission = 131072;
pub const REQUEST_MOVIE: Permission = 262144;
pub const REQUEST_TV: Permission = 524288;
pub const MANAGE_ISSUES: Permission = 1048576;
pub const VIEW_ISSUES: Permission = 2097152;
pub const CREATE_ISSUES: Permission = 4194304;
pub const AUTO_REQUEST: Permission = 8388608;
pub const AUTO_REQUEST_MOVIE: Permission = 16777216;
pub const AUTO_REQUEST_TV: Permission = 33554432;
pub const RECENT_VIEW: Permission = 67108864;
pub const WATCHLIST_VIEW: Permission = 134217728;
pub const MANAGE_BLOCKLIST: Permission = 268435456;
pub const VIEW_BLOCKLIST: Permission = 1073741824;
/// Mediarr's own: request music.
pub const REQUEST_MUSIC: Permission = 1 << 31;
/// Mediarr's own: music requests are approved at once.
pub const AUTO_APPROVE_MUSIC: Permission = 1 << 32;

/// Whether `value` holds `permission`. `ADMIN` holds every permission, and asking for none
/// is always answered yes.
pub fn has(value: Permission, permission: Permission) -> bool {
    permission == NONE || value & ADMIN != 0 || value & permission != 0
}

/// Whether `value` holds at least one of `permissions`.
pub fn has_any(value: Permission, permissions: &[Permission]) -> bool {
    value & ADMIN != 0 || permissions.iter().any(|p| value & p != 0)
}

/// Whether `value` holds every one of `permissions`.
pub fn has_all(value: Permission, permissions: &[Permission]) -> bool {
    value & ADMIN != 0 || permissions.iter().all(|p| value & p != 0)
}

/// Every permission there is.
pub const ALL: Permission = ADMIN
    | MANAGE_SETTINGS
    | MANAGE_USERS
    | MANAGE_REQUESTS
    | REQUEST
    | VOTE
    | AUTO_APPROVE
    | AUTO_APPROVE_MOVIE
    | AUTO_APPROVE_TV
    | REQUEST_4K
    | REQUEST_4K_MOVIE
    | REQUEST_4K_TV
    | REQUEST_ADVANCED
    | REQUEST_VIEW
    | AUTO_APPROVE_4K
    | AUTO_APPROVE_4K_MOVIE
    | AUTO_APPROVE_4K_TV
    | REQUEST_MOVIE
    | REQUEST_TV
    | MANAGE_ISSUES
    | VIEW_ISSUES
    | CREATE_ISSUES
    | AUTO_REQUEST
    | AUTO_REQUEST_MOVIE
    | AUTO_REQUEST_TV
    | RECENT_VIEW
    | WATCHLIST_VIEW
    | MANAGE_BLOCKLIST
    | VIEW_BLOCKLIST
    | REQUEST_MUSIC
    | AUTO_APPROVE_MUSIC;

/// A permission as the interface lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PermissionInfo {
    /// The permission's bit.
    pub value: i64,
    /// Its name, as Overseerr writes it.
    pub name: String,
    pub label: String,
    pub description: String,
    /// The permission it is a narrower form of, shown below it.
    #[schema(required = true)]
    pub parent: Option<i64>,
}

/// A named set of permissions offered when a user is edited.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserRole {
    pub id: String,
    pub name: String,
    pub description: String,
    pub permissions: i64,
}

fn info(
    value: Permission,
    name: &str,
    label: &str,
    description: &str,
    parent: Option<Permission>,
) -> PermissionInfo {
    PermissionInfo { value, name: name.into(), label: label.into(), description: description.into(), parent }
}

/// Every permission, in the order they are offered.
pub fn catalogue() -> Vec<PermissionInfo> {
    vec![
        info(ADMIN, "ADMIN", "Admin", "Full administrator access. Holds every other permission.", None),
        info(
            MANAGE_SETTINGS,
            "MANAGE_SETTINGS",
            "Manage settings",
            "Change settings, the library, indexers, download clients and media servers.",
            None,
        ),
        info(
            MANAGE_USERS,
            "MANAGE_USERS",
            "Manage users",
            "Add, change and remove users, and give them permissions they hold themselves.",
            None,
        ),
        info(
            MANAGE_REQUESTS,
            "MANAGE_REQUESTS",
            "Manage requests",
            "Approve, decline, change and remove the requests of everyone.",
            None,
        ),
        info(
            REQUEST_VIEW,
            "REQUEST_VIEW",
            "View requests",
            "See the requests of everyone.",
            Some(MANAGE_REQUESTS),
        ),
        info(REQUEST, "REQUEST", "Request", "Request films, series and music.", None),
        info(REQUEST_MOVIE, "REQUEST_MOVIE", "Request films", "Request films.", Some(REQUEST)),
        info(REQUEST_TV, "REQUEST_TV", "Request series", "Request series.", Some(REQUEST)),
        info(REQUEST_MUSIC, "REQUEST_MUSIC", "Request music", "Request artists and albums.", Some(REQUEST)),
        info(AUTO_APPROVE, "AUTO_APPROVE", "Auto-approve", "Requests are approved at once.", None),
        info(
            AUTO_APPROVE_MOVIE,
            "AUTO_APPROVE_MOVIE",
            "Auto-approve films",
            "Film requests are approved at once.",
            Some(AUTO_APPROVE),
        ),
        info(
            AUTO_APPROVE_TV,
            "AUTO_APPROVE_TV",
            "Auto-approve series",
            "Series requests are approved at once.",
            Some(AUTO_APPROVE),
        ),
        info(
            AUTO_APPROVE_MUSIC,
            "AUTO_APPROVE_MUSIC",
            "Auto-approve music",
            "Music requests are approved at once.",
            Some(AUTO_APPROVE),
        ),
        info(REQUEST_4K, "REQUEST_4K", "Request 4K", "Request the 4K version of films and series.", None),
        info(
            REQUEST_4K_MOVIE,
            "REQUEST_4K_MOVIE",
            "Request 4K films",
            "Request the 4K version of films.",
            Some(REQUEST_4K),
        ),
        info(
            REQUEST_4K_TV,
            "REQUEST_4K_TV",
            "Request 4K series",
            "Request the 4K version of series.",
            Some(REQUEST_4K),
        ),
        info(
            AUTO_APPROVE_4K,
            "AUTO_APPROVE_4K",
            "Auto-approve 4K",
            "Requests for 4K versions are approved at once.",
            None,
        ),
        info(
            AUTO_APPROVE_4K_MOVIE,
            "AUTO_APPROVE_4K_MOVIE",
            "Auto-approve 4K films",
            "Requests for 4K films are approved at once.",
            Some(AUTO_APPROVE_4K),
        ),
        info(
            AUTO_APPROVE_4K_TV,
            "AUTO_APPROVE_4K_TV",
            "Auto-approve 4K series",
            "Requests for 4K series are approved at once.",
            Some(AUTO_APPROVE_4K),
        ),
        info(
            REQUEST_ADVANCED,
            "REQUEST_ADVANCED",
            "Advanced requests",
            "Choose the quality profile, root folder and tags of a request.",
            None,
        ),
        info(
            AUTO_REQUEST,
            "AUTO_REQUEST",
            "Auto-request",
            "What is on the user's Plex watchlist is requested by itself.",
            None,
        ),
        info(
            AUTO_REQUEST_MOVIE,
            "AUTO_REQUEST_MOVIE",
            "Auto-request films",
            "Films on the user's Plex watchlist are requested by themselves.",
            Some(AUTO_REQUEST),
        ),
        info(
            AUTO_REQUEST_TV,
            "AUTO_REQUEST_TV",
            "Auto-request series",
            "Series on the user's Plex watchlist are requested by themselves.",
            Some(AUTO_REQUEST),
        ),
        info(VOTE, "VOTE", "Vote", "Vote on requests.", None),
        info(
            RECENT_VIEW,
            "RECENT_VIEW",
            "View recently added",
            "See what was recently added to the media servers.",
            None,
        ),
        info(WATCHLIST_VIEW, "WATCHLIST_VIEW", "View watchlists", "See the watchlists of other users.", None),
        info(
            MANAGE_ISSUES,
            "MANAGE_ISSUES",
            "Manage issues",
            "Resolve, reopen and remove issues, and remove comments.",
            None,
        ),
        info(VIEW_ISSUES, "VIEW_ISSUES", "View issues", "See the issues of everyone.", Some(MANAGE_ISSUES)),
        info(
            CREATE_ISSUES,
            "CREATE_ISSUES",
            "Report issues",
            "Report problems with what is available.",
            None,
        ),
        info(
            MANAGE_BLOCKLIST,
            "MANAGE_BLOCKLIST",
            "Manage blocklist",
            "Add titles to the request blocklist and take them off.",
            None,
        ),
        info(
            VIEW_BLOCKLIST,
            "VIEW_BLOCKLIST",
            "View blocklist",
            "See the request blocklist.",
            Some(MANAGE_BLOCKLIST),
        ),
    ]
}

/// The roles offered when a user is edited.
pub fn roles() -> Vec<UserRole> {
    vec![
        UserRole {
            id: "requester".into(),
            name: "Requester".into(),
            description: "Requests and reports issues.".into(),
            permissions: REQUEST | CREATE_ISSUES | VIEW_ISSUES,
        },
        UserRole {
            id: "trusted".into(),
            name: "Trusted requester".into(),
            description: "Requests are approved at once, including 4K.".into(),
            permissions: REQUEST
                | REQUEST_4K
                | AUTO_APPROVE
                | AUTO_APPROVE_4K
                | CREATE_ISSUES
                | VIEW_ISSUES
                | RECENT_VIEW,
        },
        UserRole {
            id: "approver".into(),
            name: "Approver".into(),
            description: "Handles the requests and issues of everyone.".into(),
            permissions: REQUEST
                | REQUEST_4K
                | REQUEST_ADVANCED
                | AUTO_APPROVE
                | AUTO_APPROVE_4K
                | MANAGE_REQUESTS
                | REQUEST_VIEW
                | MANAGE_ISSUES
                | VIEW_ISSUES
                | CREATE_ISSUES
                | RECENT_VIEW
                | WATCHLIST_VIEW
                | MANAGE_BLOCKLIST
                | VIEW_BLOCKLIST,
        },
        UserRole {
            id: "admin".into(),
            name: "Administrator".into(),
            description: "Everything.".into(),
            permissions: ADMIN,
        },
    ]
}
