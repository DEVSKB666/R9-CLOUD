//! Staff roles and permissions for the admin surfaces (desktop Owner console and Admin Web).
//!
//! The Owner is still identified by `OWNER_USER_ID` and holds every permission, so
//! routes that moved from `Owner` to `Staff<P>` behave exactly as before for the
//! desktop. Other staff are listed in `admin_members`; a role grants a fixed set of
//! permissions and every check happens here, on the server.
use crate::{
    auth::{Claims, User},
    error::{ApiError, ApiResult},
    AppState,
};
use axum::{extract::FromRequestParts, http::{request::Parts, StatusCode}};
use serde::Serialize;
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Administrator,
    ContentManager,
    Support,
    Viewer,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Administrator => "administrator",
            Role::ContentManager => "content_manager",
            Role::Support => "support",
            Role::Viewer => "viewer",
        }
    }
    /// Roles that can be stored in `admin_members` (never Owner).
    pub fn assignable(value: &str) -> Option<Role> {
        match value {
            "administrator" => Some(Role::Administrator),
            "content_manager" => Some(Role::ContentManager),
            "support" => Some(Role::Support),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
    pub fn perms(self) -> &'static [Perm] {
        use Perm::*;
        match self {
            Role::Owner => Perm::ALL,
            Role::Administrator => &[
                Read, UsersRead, UsersWrite, CatalogWrite, SourcesManage, JobsManage,
                StorageManage, AuditRead, AuditExport, SettingsWrite, SecurityManage,
                ReleasesPublish, NotificationsManage, BillingManage, AnalyticsRead,
            ],
            Role::ContentManager => &[Read, CatalogWrite, SourcesManage, JobsManage, AnalyticsRead],
            Role::Support => &[Read, UsersRead, UsersWrite, AuditRead],
            Role::Viewer => &[Read, AnalyticsRead],
        }
    }
    pub fn can(self, perm: Perm) -> bool {
        self.perms().contains(&perm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Perm {
    /// View admin dashboards, catalog, jobs, storage and monitoring.
    Read,
    UsersRead,
    /// Suspend, reactivate and sign out accounts.
    UsersWrite,
    /// Metadata, covers, categories, artists, pack lifecycle and merges.
    CatalogWrite,
    /// Drive sources, SampleDrive and archive imports.
    SourcesManage,
    /// Retry or cancel background work.
    JobsManage,
    StorageManage,
    AuditRead,
    AuditExport,
    /// Non-secret application settings, feature flags and the Drive OAuth client.
    SettingsWrite,
    /// Staff roles, other users' sessions and sign-in events.
    SecurityManage,
    ReleasesPublish,
    BackupsRestore,
    NotificationsManage,
    BillingManage,
    AnalyticsRead,
}

impl Perm {
    pub const ALL: &'static [Perm] = &[
        Perm::Read, Perm::UsersRead, Perm::UsersWrite, Perm::CatalogWrite, Perm::SourcesManage,
        Perm::JobsManage, Perm::StorageManage, Perm::AuditRead, Perm::AuditExport,
        Perm::SettingsWrite, Perm::SecurityManage, Perm::ReleasesPublish, Perm::BackupsRestore,
        Perm::NotificationsManage, Perm::BillingManage, Perm::AnalyticsRead,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Perm::Read => "admin.read",
            Perm::UsersRead => "users.read",
            Perm::UsersWrite => "users.write",
            Perm::CatalogWrite => "catalog.write",
            Perm::SourcesManage => "sources.manage",
            Perm::JobsManage => "jobs.manage",
            Perm::StorageManage => "storage.manage",
            Perm::AuditRead => "audit.read",
            Perm::AuditExport => "audit.export",
            Perm::SettingsWrite => "settings.write",
            Perm::SecurityManage => "security.manage",
            Perm::ReleasesPublish => "releases.publish",
            Perm::BackupsRestore => "backups.restore",
            Perm::NotificationsManage => "notifications.manage",
            Perm::BillingManage => "billing.manage",
            Perm::AnalyticsRead => "analytics.read",
        }
    }
    pub fn parse(value: &str) -> Option<Perm> {
        Perm::ALL.iter().copied().find(|p| p.as_str() == value)
    }
    /// Permissions that need a session verified with a second factor.
    pub fn needs_mfa(self) -> bool {
        matches!(self, Perm::SecurityManage | Perm::ReleasesPublish | Perm::BackupsRestore)
    }
}

/// Zero-sized permission markers used as `Staff<P>` type parameters.
pub trait Permission: Send + Sync + 'static {
    const PERM: Perm;
}
pub mod perm {
    use super::{Perm, Permission};
    macro_rules! markers {($($name:ident),*) => {$(
        pub struct $name;
        impl Permission for $name { const PERM: Perm = Perm::$name; }
    )*}}
    markers!(Read, UsersRead, UsersWrite, CatalogWrite, SourcesManage, JobsManage, StorageManage,
        AuditRead, AuditExport, SettingsWrite, SecurityManage, ReleasesPublish, BackupsRestore,
        NotificationsManage, BillingManage, AnalyticsRead);
}

/// An authenticated staff member holding permission `P`.
pub struct Staff<P: Permission>(pub Claims, pub Role, pub(crate) PhantomData<P>);

impl<P: Permission> Staff<P> {
    /// For server-internal calls between handlers that already checked access.
    pub(crate) fn internal(claims: Claims, role: Role) -> Self {
        Self(claims, role, PhantomData)
    }
}

/// The staff role of `user`, if any. The configured Owner always wins.
pub async fn role_of(s: &AppState, user: &str) -> ApiResult<Option<Role>> {
    if !s.config.owner_user_id.is_empty() && user == s.config.owner_user_id {
        return Ok(Some(Role::Owner));
    }
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM admin_members WHERE user_id=$1")
        .bind(user)
        .fetch_optional(&s.db)
        .await?;
    Ok(role.as_deref().and_then(Role::assignable))
}

pub fn mfa_required() -> ApiError {
    ApiError(
        StatusCode::FORBIDDEN,
        "MFA_REQUIRED",
        "Verify this session with your authenticator app to continue".into(),
    )
}

/// Check one permission for an already-resolved staff member.
pub fn check(claims: &Claims, role: Role, perm: Perm) -> ApiResult<()> {
    if !role.can(perm) {
        return Err(ApiError::forbidden());
    }
    if perm.needs_mfa() && claims.amr != "mfa" {
        return Err(mfa_required());
    }
    Ok(())
}

impl<P: Permission> FromRequestParts<AppState> for Staff<P> {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let User(claims) = User::from_request_parts(parts, state).await?;
        let role = role_of(state, &claims.sub).await?.ok_or_else(ApiError::forbidden)?;
        if role != Role::Owner {
            // Staff other than the Owner must be active accounts.
            let status: Option<String> = sqlx::query_scalar("SELECT status FROM users WHERE id=$1")
                .bind(&claims.sub)
                .fetch_optional(&state.db)
                .await?;
            if status.as_deref() != Some("active") {
                return Err(ApiError::forbidden());
            }
        }
        check(&claims, role, P::PERM)?;
        Ok(Staff(claims, role, PhantomData))
    }
}

/// Any staff member (role resolved, no specific permission).
pub struct AnyStaff(pub Claims, pub Role);
impl FromRequestParts<AppState> for AnyStaff {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let Staff(claims, role, _) = Staff::<perm::Read>::from_request_parts(parts, state).await?;
        Ok(AnyStaff(claims, role))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn least_privilege_matrix() {
        assert!(Perm::ALL.iter().all(|p| Role::Owner.can(*p)));
        assert!(!Role::Administrator.can(Perm::BackupsRestore));
        assert!(Role::Viewer.can(Perm::Read) && !Role::Viewer.can(Perm::UsersRead));
        assert!(!Role::Viewer.can(Perm::CatalogWrite));
        assert!(Role::Support.can(Perm::UsersWrite) && !Role::Support.can(Perm::CatalogWrite));
        assert!(Role::ContentManager.can(Perm::CatalogWrite) && !Role::ContentManager.can(Perm::UsersRead));
        assert!(Role::assignable("owner").is_none());
        for role in [Role::Administrator, Role::ContentManager, Role::Support, Role::Viewer] {
            assert!(role.can(Perm::Read), "{role:?} must read the console");
        }
    }
}
