//! What every address of the editor asks for: who may come, and whether it
//! belongs to one page or entry, or to the whole site.
//!
//! The door asks here before a handler runs, so nobody who works on a part of
//! the site gets further by an address that forgot about them. An address
//! without a line here is shut for everybody with a role of the site's own,
//! and a test that asks the router for all of them fails.

use super::guard::AuthUser;
use crate::http::{ApiError, AppState};
use axum::extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State};
use axum::http::request::Parts;
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::RequestExt;
use gesso_core::content::Target;
use gesso_core::reach::Reach;
use gesso_core::roles::{Permission, Role};
use gesso_db::own_roles::{self, Spot};
use gesso_db::sessions::SessionUser;
use gesso_db::DbError;
use std::collections::HashMap;
use std::sync::LazyLock;
use Permission::{
    Comment, Delete, Design, Edit, ManageAppearance, ManageSchema, ManageSettings, ManageTeam,
    Messages, Publish, Purge,
};
use Where::{Anywhere, Asks, Change, Collection, Doc, DocAll, Request as Review, Whole};
use Who::{Any, May, Owner};

/// On a request of a test: whoever is let in gets an empty answer instead of
/// what the address does.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct JustKnocks;

#[cfg(test)]
mod tests;

/// Who may come. A handler can ask for more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Who {
    /// Everybody who is signed in.
    Any,
    May(Permission),
    /// Only owners, whatever a role of the site's own holds: this decides who
    /// comes in, what others may do, or opens everything there is.
    Owner,
}

/// What it is about, for people who work on a part of the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Where {
    /// Their own account, or what the whole team sees.
    Anywhere,
    /// Belongs to the site. Shut for them.
    Whole,
    /// One page or entry. Layouts and shared sections may be read.
    Doc,
    /// One entry, and a change to its collection.
    DocAll,
    /// A collection: all of it.
    Collection,
    /// A set of suggestions: everything it touches.
    Change,
    /// A review request: what it is about.
    Request,
    /// The handler leaves out or refuses what is outside, with [`Part`].
    Asks,
}

type Line = (&'static str, &'static str, Who, Where);

/// Below `/api/auth`, for people who are signed in.
const ACCOUNT: &[Line] = &[
    ("GET POST", "/account", Any, Anywhere),
    ("GET POST", "/browsers", Any, Anywhere),
    ("POST", "/devices/revoke", Any, Anywhere),
    ("POST", "/keys/change", Any, Anywhere),
    ("POST", "/keys/enroll", Any, Anywhere),
    ("POST", "/keys/finish", Any, Anywhere),
    ("POST", "/keys/remove", Any, Anywhere),
    ("POST", "/keys/rename", Any, Anywhere),
    ("POST", "/keys/verify", Any, Anywhere),
    ("POST", "/logout", Any, Anywhere),
    ("POST", "/logout/everywhere", Any, Anywhere),
    ("POST", "/logout/others", Any, Anywhere),
    ("GET", "/me", Any, Anywhere),
    ("GET POST", "/password", Any, Anywhere),
    ("POST", "/password/begin", Any, Anywhere),
    ("GET PUT", "/password/by-mail", Owner, Whole),
    ("POST", "/sso/connect", Any, Anywhere),
    ("POST", "/sso/disconnect", Any, Anywhere),
    ("GET", "/sso/mine", Any, Anywhere),
    ("GET", "/two-factor", Any, Anywhere),
    ("POST", "/two-factor/begin", Any, Anywhere),
    ("POST", "/two-factor/codes", Any, Anywhere),
    ("POST", "/two-factor/disable", Any, Anywhere),
    ("POST", "/two-factor/enable", Any, Anywhere),
    // The team. Who may give what is asked where it is written.
    ("GET POST", "/invites", May(ManageTeam), Whole),
    ("DELETE", "/invites/{id}", May(ManageTeam), Whole),
    ("GET", "/roles", May(ManageTeam), Whole),
    ("POST", "/roles", Owner, Whole),
    ("POST", "/roles/places", May(ManageTeam), Whole),
    ("PUT DELETE", "/roles/{id}", Owner, Whole),
    ("GET PUT", "/sessions/policy", Owner, Whole),
    ("GET PUT DELETE", "/sso", Owner, Whole),
    ("DELETE", "/sso/removed/{id}", Owner, Whole),
    ("PUT", "/sso/required", Owner, Whole),
    // Lets somebody in who has no account here.
    ("GET POST", "/support", Owner, Whole),
    ("DELETE", "/support/{id}", Owner, Whole),
    ("GET PUT", "/two-factor/policy", Owner, Whole),
    ("GET", "/users", May(ManageTeam), Whole),
    ("PATCH DELETE", "/users/{id}", May(ManageTeam), Whole),
    ("POST", "/users/{id}/logout", May(ManageTeam), Whole),
    ("POST DELETE", "/users/{id}/reset", May(ManageTeam), Whole),
];

/// Below `/api/editor`, and there once more for `/pages/{id}` and
/// `/items/{id}`.
const EITHER: &[Line] = &[
    ("GET", "/{id}/approval", Any, Doc),
    ("POST", "/{id}/approval", Any, Doc),
    ("POST", "/{id}/back-to-live", May(Edit), Doc),
    ("GET", "/{id}/checks", Any, Doc),
    ("GET", "/{target}/comments", Any, Doc),
    ("POST", "/{target}/comments", May(Comment), Doc),
    ("POST", "/{target}/comments/{thread}", May(Comment), Doc),
    ("DELETE", "/{target}/comments/{thread}", May(Publish), Doc),
    (
        "POST",
        "/{target}/comments/{thread}/replies",
        May(Comment),
        Doc,
    ),
    ("GET", "/{id}/end", Any, Doc),
    ("POST DELETE", "/{id}/end", May(Publish), Doc),
    ("GET", "/{id}/languages", Any, Doc),
    // About two of them at once: what is translated, and its translation.
    ("GET", "/{id}/languages/{lang}", Any, Asks),
    ("POST PUT", "/{id}/languages/{lang}", May(Edit), Asks),
    ("GET", "/{id}/live", Any, Doc),
    ("DELETE", "/{id}/permanent", May(Purge), Doc),
    ("GET", "/{id}/presence", Any, Doc),
    ("GET", "/{id}/preview", Any, Doc),
    ("GET", "/{target}/preview-links", May(Edit), Doc),
    ("POST", "/{target}/preview-links", May(Edit), Doc),
    ("POST", "/{id}/publish", May(Publish), Doc),
    ("POST", "/{id}/put-back", May(Publish), Doc),
    ("POST", "/{id}/restore", May(Delete), Doc),
    ("GET", "/{id}/schedule", Any, Doc),
    ("POST DELETE", "/{id}/schedule", May(Publish), Doc),
    ("GET POST", "/{target}/suggestions", May(Comment), Doc),
    ("POST", "/{id}/unpublish", May(Publish), Doc),
];

/// The history of a page or an entry, below `/sites/{site_id}`.
const HISTORY: &[Line] = &[
    ("GET", "/{target}/changes", Any, Doc),
    ("POST", "/{target}/changes", May(Edit), Doc),
    ("POST", "/{target}/changes/{change_id}/keep", May(Edit), Doc),
    ("POST", "/{target}/changes/{change_id}/undo", May(Edit), Doc),
    ("GET", "/{target}/versions", Any, Doc),
    ("POST", "/{target}/versions", May(Edit), Doc),
    ("GET", "/{target}/versions/{version_id}", Any, Doc),
    (
        "DELETE",
        "/{target}/versions/{version_id}",
        May(Delete),
        Doc,
    ),
    (
        "POST",
        "/{target}/versions/{version_id}/restore",
        May(Edit),
        Doc,
    ),
];

const EDITOR: &[Line] = &[
    ("GET", "/ai/key", Any, Anywhere),
    ("PUT DELETE", "/ai/key", May(Edit), Anywhere),
    ("POST", "/ai/key/test", May(Edit), Anywhere),
    ("GET PUT DELETE", "/ai/team", Owner, Whole),
    ("POST", "/ai/team/test", Owner, Whole),
    // A key acts on the whole site, as an app does.
    ("GET", "/api-keys", Any, Anywhere),
    ("POST", "/api-keys", Any, Whole),
    ("GET", "/audit", May(ManageSettings), Whole),
    ("GET", "/audit.csv", May(ManageSettings), Whole),
    ("GET PUT", "/audit/keep", May(ManageSettings), Whole),
    ("GET POST", "/backups", Owner, Whole),
    ("GET", "/backups/{id}", Owner, Whole),
    ("PUT", "/backups/nightly", Owner, Whole),
    ("POST", "/backups/nightly/delete", Owner, Whole),
    ("POST", "/backups/verify", Owner, Whole),
    ("POST", "/backups/with-key", Owner, Whole),
    ("POST", "/backups/restore", Owner, Whole),
    ("POST", "/backups/restore/look", Owner, Whole),
    ("POST", "/backups/restore/file", Owner, Whole),
    // Its fields and names belong to no entry, and pages show lists of them.
    ("GET", "/collections/{id}", Any, Anywhere),
    (
        "PATCH DELETE",
        "/collections/{id}",
        May(ManageSchema),
        Whole,
    ),
    (
        "GET POST",
        "/collections/{id}/addon-files/{addon}/{format}",
        May(Edit),
        Collection,
    ),
    ("GET", "/collections/{id}/address", Any, Collection),
    (
        "POST",
        "/collections/{id}/duplicate",
        May(ManageSchema),
        Whole,
    ),
    ("POST", "/collections/{id}/fields", May(ManageSchema), Whole),
    (
        "PUT",
        "/collections/{id}/fields/order",
        May(ManageSchema),
        Whole,
    ),
    ("GET", "/collections/{id}/items", Any, Asks),
    ("POST", "/collections/{id}/items", May(Edit), Collection),
    ("GET", "/collections/{id}/items.csv", Any, Asks),
    ("POST", "/collections/{id}/items/bulk", May(Edit), Asks),
    ("POST", "/collections/{id}/items/drafts", May(Edit), Asks),
    (
        "PUT",
        "/collections/{id}/items/order",
        May(Edit),
        Collection,
    ),
    // Your own entry among those that you can point at.
    ("GET", "/collections/{id}/own", Any, Asks),
    ("PUT", "/collections/{id}/own", May(Edit), Asks),
    ("GET", "/collections/{id}/place", Any, Asks),
    ("GET", "/collections/{id}/rows", Any, Asks),
    ("GET", "/collections/{id}/templates", Any, Anywhere),
    (
        "POST",
        "/collections/{id}/templates",
        May(ManageSchema),
        Whole,
    ),
    ("GET", "/collections/{id}/views", Any, Anywhere),
    ("POST", "/collections/{id}/views", Any, Anywhere),
    // An app on behalf of somebody reads and changes the whole site.
    ("GET", "/connect", Any, Anywhere),
    ("POST", "/connect/check", Any, Whole),
    ("POST", "/connect/decision", Any, Whole),
    ("POST", "/connect/keys", Any, Whole),
    ("PUT", "/connect/limits", May(ManageSettings), Whole),
    ("GET", "/connect/others", May(ManageTeam), Whole),
    ("POST", "/connect/request", Any, Whole),
    // Only people on the list of that installation.
    ("POST", "/connect/visit", Any, Anywhere),
    ("DELETE", "/connect/{id}", Any, Anywhere),
    ("GET", "/dashboard/activity", Any, Asks),
    ("GET", "/dashboard/calendar", Any, Asks),
    ("GET", "/dashboard/pages", Any, Asks),
    ("GET", "/dashboard/summary", Any, Asks),
    ("GET", "/deploy", May(ManageSettings), Whole),
    (
        "GET PUT DELETE",
        "/deploy/{kind}",
        May(ManageSettings),
        Whole,
    ),
    ("POST", "/deploy/{kind}/now", May(ManageSettings), Whole),
    ("POST", "/erase", Owner, Whole),
    ("GET", "/export.zip", May(Edit), Whole),
    ("GET", "/content.zip", May(ManageSettings), Whole),
    ("PATCH DELETE", "/fields/{id}", May(ManageSchema), Whole),
    (
        "GET",
        "/forms/{form_id}/submissions.csv",
        May(Messages),
        Whole,
    ),
    ("POST", "/import", May(Edit), Whole),
    ("GET DELETE", "/imports/{id}", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/cancel", May(ManageSchema), Whole),
    ("PUT", "/imports/{id}/choices", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/compare", May(ManageSchema), Whole),
    ("GET", "/imports/{id}/entries", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/files", May(ManageSchema), Whole),
    ("GET", "/imports/{id}/plan", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/publish", May(ManageSchema), Whole),
    ("GET", "/imports/{id}/report", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/resume", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/run", May(ManageSchema), Whole),
    ("POST", "/imports/{id}/undo", May(ManageSchema), Whole),
    // Owners look after the list. The others see what they are on the list of.
    ("GET", "/installations", Any, Anywhere),
    ("POST", "/installations", Owner, Whole),
    ("PATCH DELETE", "/installations/{id}", Owner, Whole),
    ("POST DELETE", "/installations/{id}/sign-in", Owner, Whole),
    ("GET", "/installations/{id}/state", Any, Anywhere),
    ("GET", "/items/{id}", Any, Doc),
    ("PATCH", "/items/{id}", May(Edit), Doc),
    ("DELETE", "/items/{id}", May(Delete), Doc),
    ("GET", "/items/{id}/approved", Any, Doc),
    ("GET", "/items/{id}/looked", Any, Doc),
    ("POST", "/items/{id}/duplicate", May(Edit), DocAll),
    ("GET", "/items/{id}/references", Any, Asks),
    ("GET", "/kits", Any, Anywhere),
    // Everybody picks from one library.
    ("GET", "/media", Any, Anywhere),
    ("POST", "/media", May(Edit), Anywhere),
    ("GET", "/media/{id}", Any, Anywhere),
    ("PATCH", "/media/{id}", May(Edit), Asks),
    ("DELETE", "/media/{id}", May(Delete), Asks),
    ("POST", "/media/{id}/replace", May(Edit), Asks),
    ("GET", "/media/{id}/usage", Any, Asks),
    ("GET", "/notifications", Any, Asks),
    ("GET PUT", "/notifications/preferences", Any, Anywhere),
    ("POST", "/notifications/read-all", Any, Anywhere),
    ("POST", "/notifications/{id}/read", Any, Anywhere),
    ("GET", "/open", Any, Asks),
    ("GET", "/pages", Any, Asks),
    ("POST", "/pages", May(Edit), Asks),
    ("GET", "/pages/{id}", Any, Doc),
    ("PATCH", "/pages/{id}", May(Edit), Doc),
    ("DELETE", "/pages/{id}", May(Delete), Doc),
    ("GET POST", "/pages/{id}/bound", Any, Doc),
    ("GET", "/pages/{id}/canvas", Any, Doc),
    ("GET", "/pages/{id}/comparison", Any, Doc),
    ("POST", "/pages/{id}/home", May(Publish), Whole),
    ("GET", "/pages/{id}/link-targets", Any, Doc),
    ("GET", "/pages/{id}/seo", Any, Doc),
    ("PUT", "/pages/{id}/seo", May(Edit), Doc),
    ("GET", "/people", May(Comment), Anywhere),
    ("DELETE", "/preview-links/{link}", May(Edit), Asks),
    // What `gesso promote` brings can be anywhere on the site.
    ("POST", "/promotions/{id}/publish", May(Publish), Whole),
    ("POST", "/promotions/{id}/undo", May(Edit), Whole),
    ("POST", "/publish/rebuild", May(Publish), Whole),
    ("GET", "/publish/status", Any, Asks),
    // Everything in it goes online together, wherever on the site it is.
    ("GET", "/releases/{id}", May(Comment), Whole),
    ("PATCH", "/releases/{id}", May(Edit), Whole),
    ("DELETE", "/releases/{id}", May(Edit), Whole),
    ("POST", "/releases/{id}/check", May(Publish), Whole),
    ("GET", "/releases/{id}/drafts", May(Edit), Whole),
    ("POST", "/releases/{id}/entries", May(Edit), Whole),
    ("DELETE", "/releases/{id}/entries/{entry}", May(Edit), Whole),
    ("POST", "/releases/{id}/publish", May(Publish), Whole),
    ("POST", "/releases/{id}/put-back", May(Publish), Whole),
    ("POST", "/releases/{id}/review", May(Comment), Whole),
    (
        "POST DELETE",
        "/releases/{id}/schedule",
        May(Publish),
        Whole,
    ),
    ("GET", "/reviews/{id}", May(Comment), Review),
    ("POST", "/reviews/{id}", Any, Review),
    ("GET", "/reviews/{id}/look/{target}", May(Comment), Review),
    ("GET", "/sections", Any, Anywhere),
    ("GET", "/sites", Any, Anywhere),
    ("GET", "/sites/{id}/sections", Any, Anywhere),
    ("GET", "/sites/{id}/sections/{name}/preview", Any, Anywhere),
    ("PATCH", "/sites/{site_id}", May(ManageSettings), Whole),
    ("POST", "/sites/{site_id}/ai/ask", May(Edit), Asks),
    (
        "DELETE",
        "/sites/{site_id}/ai/drafts/{change}",
        May(Edit),
        Change,
    ),
    ("GET", "/sites/{site_id}/analytics", Any, Whole),
    ("GET", "/sites/{site_id}/analytics/providers", Any, Whole),
    (
        "PUT",
        "/sites/{site_id}/analytics/providers",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/appearance", Any, Anywhere),
    ("GET", "/sites/{site_id}/code", Any, Anywhere),
    ("PUT", "/sites/{site_id}/code", Owner, Whole),
    (
        "PUT",
        "/sites/{site_id}/appearance",
        May(ManageAppearance),
        Whole,
    ),
    ("GET", "/sites/{site_id}/appearance/overrides", Any, Whole),
    (
        "POST",
        "/sites/{site_id}/appearance/overrides",
        May(ManageAppearance),
        Whole,
    ),
    ("GET", "/sites/{site_id}/appearance/versions", Any, Whole),
    (
        "GET",
        "/sites/{site_id}/appearance/versions/{id}",
        Any,
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/appearance/versions/{id}/restore",
        May(ManageAppearance),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/appearance/webfont",
        May(ManageAppearance),
        Whole,
    ),
    ("GET", "/sites/{site_id}/collections", Any, Asks),
    (
        "POST",
        "/sites/{site_id}/collections",
        May(ManageSchema),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/collections/order",
        May(ManageSchema),
        Whole,
    ),
    ("GET", "/sites/{site_id}/design", Any, Anywhere),
    (
        "PUT",
        "/sites/{site_id}/design",
        May(ManageAppearance),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/design/preview",
        May(ManageAppearance),
        Whole,
    ),
    ("GET", "/sites/{site_id}/design/uses", Any, Whole),
    ("GET", "/sites/{site_id}/addon-blocks", Any, Anywhere),
    (
        "POST",
        "/sites/{site_id}/addon-file",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/addon-file/load",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/addon-file/{file}/{block}",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/addon-files", May(Edit), Anywhere),
    ("GET", "/sites/{site_id}/addons", Any, Anywhere),
    (
        "POST",
        "/sites/{site_id}/addons",
        May(ManageSettings),
        Whole,
    ),
    (
        "DELETE",
        "/sites/{site_id}/addons/{id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/addons/{id}/file",
        May(Design),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/addons/{id}/newest",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/addons/{id}/preview/{block}",
        Any,
        Anywhere,
    ),
    (
        "PUT",
        "/sites/{site_id}/addons/{id}/program",
        May(ManageSettings),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/addons/{id}/version",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/brand", Any, Anywhere),
    (
        "GET POST",
        "/sites/{site_id}/brand/additions",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET POST",
        "/sites/{site_id}/brand/changes",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/changes/check",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/changes/{id}/again",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET POST",
        "/sites/{site_id}/brand/changes/{id}/back",
        May(ManageSettings),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/brand/changes/{id}/reach",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST DELETE",
        "/sites/{site_id}/brand/home",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/home/back",
        May(Publish),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/home/check",
        May(Publish),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/home/requests",
        May(Publish),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/home/things/{id}",
        May(Publish),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/brand/home/values",
        May(Publish),
        Whole,
    ),
    (
        "GET PUT",
        "/sites/{site_id}/brand/locations",
        May(ManageSettings),
        Whole,
    ),
    (
        "DELETE",
        "/sites/{site_id}/brand/locations/{id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/brand/locations/{id}/invite",
        May(ManageSettings),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/brand/office",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/brand/preview/{location}/{kind}/{id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET POST",
        "/sites/{site_id}/brand/requests",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET PUT",
        "/sites/{site_id}/brand/services",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/brand/shared",
        May(ManageSettings),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/brand/shared/{id}",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/extensions", Any, Anywhere),
    (
        "PUT",
        "/sites/{site_id}/extensions/{id}/config",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/extensions/{id}/disable",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/extensions/{id}/enable",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/extensions/{id}/install",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/extensions/{id}/uninstall",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/find", Any, Asks),
    ("GET", "/sites/{site_id}/forms", Any, Anywhere),
    ("POST", "/sites/{site_id}/forms", May(Publish), Whole),
    (
        "PATCH",
        "/sites/{site_id}/forms/{form_id}",
        May(Publish),
        Whole,
    ),
    (
        "DELETE",
        "/sites/{site_id}/forms/{form_id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/forms/{form_id}/words/{lang}",
        May(Publish),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/forms/{form_id}/submissions",
        May(Messages),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/forms/{form_id}/submissions.csv",
        May(Messages),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/forms/{form_id}/submissions/delete",
        May(Messages),
        Whole,
    ),
    (
        "DELETE",
        "/sites/{site_id}/forms/{form_id}/submissions/{submission_id}",
        May(Messages),
        Whole,
    ),
    ("GET", "/sites/{site_id}/items", Any, Asks),
    ("GET", "/sites/{site_id}/languages/{lang}", Any, Asks),
    ("GET", "/sites/{site_id}/languages/{lang}/drafts", Any, Asks),
    ("GET", "/sites/{site_id}/locations", Any, Asks),
    ("GET", "/sites/{site_id}/locations/added", Any, Whole),
    ("GET", "/sites/{site_id}/locations/changes", Any, Whole),
    (
        "GET",
        "/sites/{site_id}/locations/changes/look/{item}",
        Any,
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/locations/changes",
        May(Publish),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/locations/changes/check",
        May(Edit),
        Whole,
    ),
    (
        "PUT DELETE",
        "/sites/{site_id}/locations/changes/{id}",
        May(Publish),
        Whole,
    ),
    ("GET", "/sites/{site_id}/locations/one/{id}", Any, Asks),
    (
        "POST",
        "/sites/{site_id}/locations/one/{id}/entries",
        May(Edit),
        Asks,
    ),
    ("GET", "/sites/{site_id}/locations/requests", Any, Asks),
    (
        "POST",
        "/sites/{site_id}/locations/requests",
        May(Publish),
        Whole,
    ),
    (
        "PUT",
        "/sites/{site_id}/locations/rules",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/locations/services", Any, Asks),
    (
        "PUT",
        "/sites/{site_id}/locations/services",
        May(Edit),
        Asks,
    ),
    (
        "PUT",
        "/sites/{site_id}/locations/services/{entry}",
        May(Publish),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/locations/setup",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site_id}/locations/table.csv", Any, Whole),
    ("POST", "/sites/{site_id}/locations/table", May(Edit), Whole),
    (
        "PUT DELETE",
        "/sites/{site_id}/locations/trial",
        May(Publish),
        Whole,
    ),
    ("GET", "/sites/{site_id}/menu", Any, Anywhere),
    ("PUT", "/sites/{site_id}/menu", May(Publish), Whole),
    ("GET", "/sites/{site_id}/menu/{lang}", Any, Anywhere),
    ("PUT", "/sites/{site_id}/menu/{lang}", May(Publish), Whole),
    ("GET", "/sites/{site_id}/messages", May(Messages), Whole),
    (
        "POST",
        "/sites/{site_id}/messages/read",
        May(Messages),
        Whole,
    ),
    ("GET", "/sites/{site_id}/page-templates", Any, Anywhere),
    (
        "POST",
        "/sites/{site_id}/page-templates",
        May(Design),
        Whole,
    ),
    (
        "DELETE",
        "/sites/{site_id}/page-templates/{id}",
        May(Design),
        Whole,
    ),
    ("GET", "/sites/{site_id}/pages", Any, Asks),
    // Each action asks for its own right.
    ("POST", "/sites/{site_id}/pages/bulk", May(Edit), Asks),
    ("POST", "/sites/{site_id}/pages/drafts", May(Edit), Asks),
    ("GET", "/sites/{site_id}/pages/trashed", Any, Asks),
    (
        "GET",
        "/sites/{site_id}/pages/{page_id}/ai/prompts",
        Any,
        Doc,
    ),
    ("GET", "/sites/{site_id}/parts", Any, Anywhere),
    ("POST", "/sites/{site_id}/parts", May(Design), Whole),
    ("GET", "/sites/{site_id}/parts/{id}/uses", Any, Asks),
    (
        "GET POST",
        "/sites/{site_id}/template-file",
        May(Design),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/template-file/contents",
        May(Design),
        Whole,
    ),
    (
        "POST",
        "/sites/{site_id}/template-file/{file}",
        May(Design),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/template-file/{file}/pages/{at}",
        May(Design),
        Whole,
    ),
    (
        "GET",
        "/sites/{site_id}/template-file/{file}/pictures/{at}/{hash}",
        May(Design),
        Whole,
    ),
    ("GET", "/sites/{site_id}/templates", Any, Anywhere),
    ("GET", "/sites/{site}/addresses", Any, Asks),
    ("GET", "/sites/{site}/changes/{change}", Any, Change),
    // Whoever suggested something takes it back too, without the right to edit.
    (
        "POST",
        "/sites/{site}/changes/{change}/discard",
        May(Comment),
        Change,
    ),
    (
        "POST",
        "/sites/{site}/changes/{change}/keep",
        May(Edit),
        Change,
    ),
    (
        "GET",
        "/sites/{site}/changes/{change}/of/{subject}",
        Any,
        Change,
    ),
    (
        "GET",
        "/sites/{site}/changes/{change}/of/{subject}/checks",
        Any,
        Change,
    ),
    (
        "POST",
        "/sites/{site}/changes/{change}/picture",
        May(Edit),
        Change,
    ),
    (
        "POST",
        "/sites/{site}/changes/{change}/reopen",
        May(Edit),
        Change,
    ),
    (
        "POST",
        "/sites/{site}/changes/{change}/reply",
        May(Comment),
        Change,
    ),
    (
        "POST",
        "/sites/{site}/changes/{change}/undo",
        May(Edit),
        Change,
    ),
    ("POST", "/sites/{site}/calendar", May(Publish), Asks),
    ("GET", "/sites/{site}/desk", Any, Asks),
    ("GET", "/sites/{site}/home", Any, Asks),
    ("GET", "/sites/{site}/imports", May(ManageSchema), Whole),
    ("POST", "/sites/{site}/imports", May(ManageSchema), Whole),
    (
        "POST",
        "/sites/{site}/imports/feed",
        May(ManageSchema),
        Whole,
    ),
    ("GET", "/sites/{site}/inbox", May(Comment), Asks),
    ("GET PUT", "/sites/{site}/mail", May(ManageSettings), Whole),
    (
        "POST",
        "/sites/{site}/mail/test",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site}/metrics", Any, Whole),
    ("PUT", "/sites/{site}/metrics", May(ManageSettings), Whole),
    ("GET", "/sites/{site}/policy", Any, Anywhere),
    ("PUT", "/sites/{site}/policy", May(ManageSettings), Whole),
    ("GET", "/sites/{site}/preview-address", Any, Anywhere),
    (
        "PUT",
        "/sites/{site}/preview-address",
        May(ManageSettings),
        Whole,
    ),
    ("GET", "/sites/{site}/preview-links", May(Edit), Asks),
    ("POST", "/sites/{site}/preview-links", May(Publish), Whole),
    ("GET", "/sites/{site}/promotion", Any, Whole),
    ("GET", "/sites/{site}/promotion/{kind}/{id}", Any, Whole),
    ("POST", "/sites/{site}/promotions", May(Edit), Whole),
    ("GET", "/sites/{site}/releases", May(Comment), Whole),
    ("POST", "/sites/{site}/releases", May(Edit), Whole),
    ("GET", "/sites/{site}/reminders", Any, Whole),
    ("GET", "/sites/{site}/reviews", May(Comment), Asks),
    ("POST", "/sites/{site}/reviews", May(Edit), Asks),
    ("GET", "/sites/{site}/reviews/reviewers", May(Edit), Asks),
    ("GET", "/sites/{site}/seo", Any, Asks),
    ("GET", "/sites/{site}/start", Any, Whole),
    ("GET", "/sites/{site}/start/facts", Any, Whole),
    ("POST", "/sites/{site}/start/facts", May(Edit), Whole),
    ("POST", "/sites/{site}/start/undo", May(Edit), Whole),
    ("GET", "/stream", Any, Asks),
    ("GET PUT", "/switch", May(ManageSettings), Whole),
    ("GET", "/templates", Any, Anywhere),
    ("GET", "/templates/{id}", Any, Anywhere),
    ("GET", "/templates/{id}/preview", Any, Anywhere),
    ("GET", "/updates", May(ManageSettings), Whole),
    // It lets this server speak to another one.
    ("PUT", "/updates", Owner, Whole),
    ("PATCH DELETE", "/views/{id}", Any, Anywhere),
    ("GET POST", "/webhooks", May(ManageSettings), Whole),
    ("GET", "/webhooks/events", May(ManageSettings), Whole),
    (
        "GET PATCH DELETE",
        "/webhooks/{id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/webhooks/{id}/deliveries",
        May(ManageSettings),
        Whole,
    ),
    (
        "GET",
        "/webhooks/{id}/deliveries/{delivery_id}",
        May(ManageSettings),
        Whole,
    ),
    (
        "POST",
        "/webhooks/{id}/deliveries/{delivery_id}/redeliver",
        May(ManageSettings),
        Whole,
    ),
    ("POST", "/webhooks/{id}/test", May(ManageSettings), Whole),
];

type Doors = HashMap<String, Vec<(&'static str, Who, Where)>>;

static DOORS: LazyLock<Doors> = LazyLock::new(|| {
    let mut doors = Doors::new();
    for (mount, lines) in [
        ("/api/auth", ACCOUNT),
        ("/api/editor", EDITOR),
        ("/api/editor/pages", EITHER),
        ("/api/editor/items", EITHER),
        ("/api/editor/sites/{site_id}/pages", HISTORY),
        ("/api/editor/sites/{site_id}/items", HISTORY),
    ] {
        for (methods, path, who, place) in lines {
            let door = doors.entry(format!("{mount}{path}")).or_default();
            door.extend(methods.split(' ').map(|method| (method, *who, *place)));
        }
    }
    doors
});

/// The line for this address, or `None` when nobody wrote one.
pub(crate) fn door(method: &Method, path: &str) -> Option<(Who, Where)> {
    let method = match *method {
        Method::HEAD => "GET",
        ref other => other.as_str(),
    };
    let lines = DOORS.get(path)?.iter();
    let mut lines = lines.filter(|(name, ..)| *name == method);
    lines.next().map(|(_, who, place)| (*who, *place))
}

fn route_of(request: &Request) -> &str {
    let route = request.extensions().get::<MatchedPath>();
    route.map_or("", MatchedPath::as_str)
}

/// Whether somebody decided about this address.
pub(super) fn has_line(request: &Request) -> bool {
    door(request.method(), route_of(request)).is_some()
}

fn lets_in(who: Who, user: &SessionUser) -> bool {
    match who {
        Any => true,
        May(permission) => user.access().can(permission),
        Owner => user.role == Role::Owner,
    }
}

/// What somebody asks for, apart from the request, which cannot be shared
/// while the database is read.
pub(super) struct Knock {
    method: Method,
    route: String,
    /// The names in the address with their values, as handlers get them.
    values: Vec<(String, String)>,
}

impl Knock {
    pub(super) async fn of(request: &mut Request) -> Self {
        let values = request.extract_parts::<RawPathParams>().await;
        let owned = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
        Self {
            method: request.method().clone(),
            route: route_of(request).to_owned(),
            values: values.map_or_else(|_| Vec::new(), |all| all.iter().map(owned).collect()),
        }
    }

    /// The value of the first of these names, or of nothing that exists.
    fn id(&self, names: &[&str]) -> &str {
        let found = self
            .values
            .iter()
            .find(|(name, _)| names.contains(&name.as_str()));
        found.map_or("", |(_, value)| value)
    }
}

/// Whether this person may go on with this request.
pub(super) async fn check(
    state: &AppState,
    user: &SessionUser,
    knock: Knock,
) -> Result<(), ApiError> {
    if knock.method == Method::OPTIONS {
        return Ok(());
    }
    let Some((who, place)) = door(&knock.method, &knock.route) else {
        // Nobody decided about it, so only the roles that every site has get
        // in, by what the guard asks of them.
        return match user.role {
            Role::Custom => Err(ApiError::not_allowed()),
            _ => Ok(()),
        };
    };
    if !lets_in(who, user) {
        return Err(ApiError::not_allowed());
    }
    let reach = user.reach();
    if !reach.is_limited() {
        return Ok(());
    }
    let mut conn = match place {
        Anywhere | Asks => return Ok(()),
        Whole => return Err(ApiError::outside()),
        _ => state.pool.acquire().await.map_err(DbError::from)?,
    };
    let inside = match place {
        Collection => reach.has_collection(knock.id(&["id"])),
        Change => own_roles::has_change_in(&mut conn, &reach, knock.id(&["change"])).await?,
        Review => own_roles::has_request_in(&mut conn, &reach, knock.id(&["id"])).await?,
        _ => {
            let id = knock.id(&["target", "page_id", "id"]);
            let target = match knock.route.contains("/items/") {
                true => Target::item(id),
                false => Target::page(id),
            };
            match own_roles::spot_in(&mut conn, &target).await? {
                Some(Spot::Item { collection, .. }) if place == DocAll => {
                    reach.has_collection(&collection)
                }
                Some(Spot::Shared) if knock.method.is_safe() => true,
                Some(spot) => spot.is_in(&reach),
                None => return Err(ApiError::not_found()),
            }
        }
    };
    inside.then_some(()).ok_or(ApiError::outside())
}

/// The same question where nobody comes in with a session: a key passes on
/// what its person may do, and no more than that.
pub(crate) async fn ask(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(AuthUser(user)) = request.extensions().get::<AuthUser>().cloned() else {
        return ApiError::unauthorized().into_response();
    };
    let knock = Knock::of(&mut request).await;
    match check(&state, &user, knock).await {
        Ok(()) => next.run(request).await,
        Err(refused) => refused.into_response(),
    }
}

/// The part of the site that whoever asks works on, for handlers behind
/// [`Where::Asks`].
pub(crate) struct Part(pub Reach);

impl FromRequestParts<AppState> for Part {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, ApiError> {
        let user = parts.extensions.get::<AuthUser>();
        let AuthUser(user) = user.ok_or_else(ApiError::unauthorized)?;
        Ok(Self(user.reach()))
    }
}
