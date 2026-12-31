//! What a stranger may do in the demo, address by address.
//!
//! An address that is in neither list is refused, and a test asks the router
//! for all of them, so that nobody forgets to decide about a new one.

use super::words;
use crate::http::ApiError;
use axum::body::{to_bytes, Body};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Looking around and everyday writing.
const OPEN: &[(&str, &str)] = &[
    ("GET", "/"),
    ("GET POST", "/api/auth/account"),
    ("GET", "/api/auth/browsers"),
    ("POST", "/api/auth/devices/revoke"),
    ("POST", "/api/auth/logout"),
    ("POST", "/api/auth/logout/everywhere"),
    ("POST", "/api/auth/logout/others"),
    ("GET", "/api/auth/me"),
    ("GET", "/api/auth/password"),
    ("GET", "/api/auth/sso/mine"),
    ("GET", "/api/auth/status"),
    ("GET", "/api/auth/two-factor"),
    ("GET", "/api/editor/ai/key"),
    ("GET PATCH DELETE", "/api/editor/collections/{id}"),
    ("GET", "/api/editor/collections/{id}/address"),
    ("POST", "/api/editor/collections/{id}/duplicate"),
    ("POST", "/api/editor/collections/{id}/fields"),
    ("PUT", "/api/editor/collections/{id}/fields/order"),
    ("GET POST", "/api/editor/collections/{id}/items"),
    ("GET", "/api/editor/collections/{id}/items.csv"),
    ("POST", "/api/editor/collections/{id}/items/bulk"),
    ("POST", "/api/editor/collections/{id}/items/drafts"),
    ("PUT", "/api/editor/collections/{id}/items/order"),
    ("GET PUT", "/api/editor/collections/{id}/own"),
    ("GET", "/api/editor/collections/{id}/place"),
    ("GET", "/api/editor/collections/{id}/rows"),
    ("GET POST", "/api/editor/collections/{id}/templates"),
    ("GET POST", "/api/editor/collections/{id}/views"),
    ("GET", "/api/editor/api-keys"),
    ("GET", "/api/editor/connect"),
    ("GET", "/api/editor/dashboard/activity"),
    ("GET", "/api/editor/dashboard/calendar"),
    ("GET", "/api/editor/dashboard/pages"),
    ("GET", "/api/editor/dashboard/summary"),
    ("GET", "/api/editor/content.zip"),
    ("GET", "/api/editor/export.zip"),
    ("PATCH DELETE", "/api/editor/fields/{id}"),
    ("GET", "/api/editor/imports/{id}"),
    ("GET", "/api/editor/imports/{id}/entries"),
    ("GET", "/api/editor/imports/{id}/plan"),
    ("GET", "/api/editor/imports/{id}/report"),
    ("GET", "/api/editor/installations"),
    ("GET PATCH DELETE", "/api/editor/items/{id}"),
    ("GET POST", "/api/editor/items/{id}/approval"),
    ("GET", "/api/editor/items/{id}/approved"),
    ("GET", "/api/editor/items/{id}/looked"),
    ("POST", "/api/editor/items/{id}/back-to-live"),
    ("GET", "/api/editor/items/{id}/checks"),
    ("POST", "/api/editor/items/{id}/duplicate"),
    ("GET", "/api/editor/items/{id}/languages"),
    ("GET POST PUT", "/api/editor/items/{id}/languages/{lang}"),
    ("GET", "/api/editor/items/{id}/live"),
    ("DELETE", "/api/editor/items/{id}/permanent"),
    ("GET", "/api/editor/items/{id}/presence"),
    ("GET", "/api/editor/items/{id}/preview"),
    ("POST", "/api/editor/items/{id}/publish"),
    ("POST", "/api/editor/items/{id}/put-back"),
    ("GET", "/api/editor/items/{id}/references"),
    ("POST", "/api/editor/items/{id}/restore"),
    ("GET POST DELETE", "/api/editor/items/{id}/schedule"),
    ("POST", "/api/editor/items/{id}/unpublish"),
    ("GET POST", "/api/editor/items/{target}/suggestions"),
    ("GET POST", "/api/editor/items/{target}/comments"),
    (
        "POST DELETE",
        "/api/editor/items/{target}/comments/{thread}",
    ),
    (
        "POST",
        "/api/editor/items/{target}/comments/{thread}/replies",
    ),
    ("GET", "/api/editor/items/{target}/preview-links"),
    ("GET", "/api/editor/kits"),
    ("GET POST", "/api/editor/media"),
    ("GET PATCH DELETE", "/api/editor/media/{id}"),
    ("POST", "/api/editor/media/{id}/replace"),
    ("GET", "/api/editor/media/{id}/usage"),
    ("GET", "/api/editor/notifications"),
    ("GET", "/api/editor/notifications/preferences"),
    ("POST", "/api/editor/notifications/read-all"),
    ("POST", "/api/editor/notifications/{id}/read"),
    ("GET", "/api/editor/open"),
    ("GET POST", "/api/editor/pages"),
    ("GET PATCH DELETE", "/api/editor/pages/{id}"),
    ("GET POST", "/api/editor/pages/{id}/approval"),
    ("POST", "/api/editor/pages/{id}/back-to-live"),
    ("GET POST", "/api/editor/pages/{id}/bound"),
    ("GET", "/api/editor/pages/{id}/canvas"),
    ("GET", "/api/editor/pages/{id}/checks"),
    ("GET", "/api/editor/pages/{id}/comparison"),
    ("POST", "/api/editor/pages/{id}/home"),
    ("GET", "/api/editor/pages/{id}/languages"),
    ("GET POST PUT", "/api/editor/pages/{id}/languages/{lang}"),
    ("GET", "/api/editor/pages/{id}/link-targets"),
    ("GET", "/api/editor/pages/{id}/live"),
    ("DELETE", "/api/editor/pages/{id}/permanent"),
    ("GET", "/api/editor/pages/{id}/presence"),
    ("GET", "/api/editor/pages/{id}/preview"),
    ("POST", "/api/editor/pages/{id}/publish"),
    ("POST", "/api/editor/pages/{id}/put-back"),
    ("POST", "/api/editor/pages/{id}/restore"),
    ("GET POST DELETE", "/api/editor/pages/{id}/schedule"),
    ("GET POST DELETE", "/api/editor/pages/{id}/end"),
    ("GET POST DELETE", "/api/editor/items/{id}/end"),
    ("GET PUT", "/api/editor/pages/{id}/seo"),
    ("POST", "/api/editor/pages/{id}/unpublish"),
    ("GET POST", "/api/editor/pages/{target}/suggestions"),
    ("POST", "/api/editor/sites/{site}/calendar"),
    ("GET POST", "/api/editor/pages/{target}/comments"),
    (
        "POST DELETE",
        "/api/editor/pages/{target}/comments/{thread}",
    ),
    (
        "POST",
        "/api/editor/pages/{target}/comments/{thread}/replies",
    ),
    ("GET", "/api/editor/pages/{target}/preview-links"),
    ("GET", "/api/editor/people"),
    ("POST", "/api/editor/publish/rebuild"),
    ("GET", "/api/editor/publish/status"),
    ("GET PATCH DELETE", "/api/editor/releases/{id}"),
    ("POST", "/api/editor/releases/{id}/check"),
    ("GET", "/api/editor/releases/{id}/drafts"),
    ("POST", "/api/editor/releases/{id}/entries"),
    ("DELETE", "/api/editor/releases/{id}/entries/{entry}"),
    ("POST", "/api/editor/releases/{id}/publish"),
    ("POST", "/api/editor/releases/{id}/put-back"),
    ("POST", "/api/editor/releases/{id}/review"),
    ("POST DELETE", "/api/editor/releases/{id}/schedule"),
    ("GET POST", "/api/editor/reviews/{id}"),
    ("GET", "/api/editor/reviews/{id}/look/{target}"),
    ("GET", "/api/editor/sections"),
    ("GET", "/api/editor/sites"),
    ("GET", "/api/editor/sites/{id}/sections"),
    ("GET", "/api/editor/sites/{id}/sections/{name}/preview"),
    ("PATCH", "/api/editor/sites/{site_id}"),
    ("GET", "/api/editor/sites/{site_id}/analytics"),
    ("GET PUT", "/api/editor/sites/{site_id}/analytics/providers"),
    ("GET PUT", "/api/editor/sites/{site_id}/appearance"),
    ("GET", "/api/editor/sites/{site_id}/code"),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/appearance/overrides",
    ),
    ("GET", "/api/editor/sites/{site_id}/appearance/versions"),
    (
        "GET",
        "/api/editor/sites/{site_id}/appearance/versions/{id}",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/appearance/versions/{id}/restore",
    ),
    ("POST", "/api/editor/sites/{site_id}/appearance/webfont"),
    ("GET POST", "/api/editor/sites/{site_id}/collections"),
    ("PUT", "/api/editor/sites/{site_id}/collections/order"),
    ("GET PUT", "/api/editor/sites/{site_id}/design"),
    ("POST", "/api/editor/sites/{site_id}/design/preview"),
    ("GET", "/api/editor/sites/{site_id}/design/uses"),
    ("GET", "/api/editor/sites/{site_id}/addons"),
    ("GET", "/api/editor/sites/{site_id}/addon-blocks"),
    ("GET", "/api/editor/sites/{site_id}/addon-files"),
    (
        "GET",
        "/api/editor/collections/{id}/addon-files/{addon}/{format}",
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/addons/{id}/preview/{block}",
    ),
    ("GET", "/api/editor/sites/{site_id}/brand"),
    ("GET", "/api/editor/sites/{site_id}/extensions"),
    ("GET", "/api/editor/sites/{site_id}/find"),
    ("GET POST", "/api/editor/sites/{site_id}/forms"),
    ("PATCH", "/api/editor/sites/{site_id}/forms/{form_id}"),
    ("GET", "/api/editor/sites/{site_id}/items"),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/items/{target}/changes",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/items/{target}/changes/{change_id}/keep",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/items/{target}/changes/{change_id}/undo",
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/items/{target}/versions",
    ),
    (
        "GET DELETE",
        "/api/editor/sites/{site_id}/items/{target}/versions/{version_id}",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/items/{target}/versions/{version_id}/restore",
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/forms/{form_id}/words/{lang}",
    ),
    ("GET", "/api/editor/sites/{site_id}/languages/{lang}"),
    ("GET", "/api/editor/sites/{site_id}/languages/{lang}/drafts"),
    ("GET", "/api/editor/sites/{site_id}/locations"),
    ("GET", "/api/editor/sites/{site_id}/locations/added"),
    ("GET POST", "/api/editor/sites/{site_id}/locations/changes"),
    (
        "GET",
        "/api/editor/sites/{site_id}/locations/changes/look/{item}",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/locations/changes/check",
    ),
    (
        "PUT DELETE",
        "/api/editor/sites/{site_id}/locations/changes/{id}",
    ),
    ("GET", "/api/editor/sites/{site_id}/locations/one/{id}"),
    (
        "POST",
        "/api/editor/sites/{site_id}/locations/one/{id}/entries",
    ),
    ("GET POST", "/api/editor/sites/{site_id}/locations/requests"),
    ("PUT", "/api/editor/sites/{site_id}/locations/rules"),
    ("GET PUT", "/api/editor/sites/{site_id}/locations/services"),
    (
        "PUT",
        "/api/editor/sites/{site_id}/locations/services/{entry}",
    ),
    ("POST", "/api/editor/sites/{site_id}/locations/setup"),
    ("GET", "/api/editor/sites/{site_id}/locations/table.csv"),
    ("PUT DELETE", "/api/editor/sites/{site_id}/locations/trial"),
    ("GET PUT", "/api/editor/sites/{site_id}/menu"),
    ("GET PUT", "/api/editor/sites/{site_id}/menu/{lang}"),
    ("GET POST", "/api/editor/sites/{site_id}/page-templates"),
    ("DELETE", "/api/editor/sites/{site_id}/page-templates/{id}"),
    ("GET", "/api/editor/sites/{site_id}/pages"),
    ("POST", "/api/editor/sites/{site_id}/pages/bulk"),
    ("POST", "/api/editor/sites/{site_id}/pages/drafts"),
    ("GET", "/api/editor/sites/{site_id}/pages/trashed"),
    (
        "GET",
        "/api/editor/sites/{site_id}/pages/{page_id}/ai/prompts",
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/pages/{target}/changes",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/pages/{target}/changes/{change_id}/keep",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/pages/{target}/changes/{change_id}/undo",
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/pages/{target}/versions",
    ),
    (
        "GET DELETE",
        "/api/editor/sites/{site_id}/pages/{target}/versions/{version_id}",
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/pages/{target}/versions/{version_id}/restore",
    ),
    ("GET POST", "/api/editor/sites/{site_id}/parts"),
    ("GET", "/api/editor/sites/{site_id}/parts/{id}/uses"),
    ("GET", "/api/editor/sites/{site_id}/template-file"),
    ("GET", "/api/editor/sites/{site_id}/template-file/contents"),
    (
        "GET",
        "/api/editor/sites/{site_id}/template-file/{file}/pages/{at}",
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/template-file/{file}/pictures/{at}/{hash}",
    ),
    ("GET", "/api/editor/sites/{site_id}/templates"),
    ("GET", "/api/editor/sites/{site}/addresses"),
    ("GET", "/api/editor/sites/{site}/changes/{change}"),
    ("POST", "/api/editor/sites/{site}/changes/{change}/discard"),
    ("POST", "/api/editor/sites/{site}/changes/{change}/keep"),
    (
        "GET",
        "/api/editor/sites/{site}/changes/{change}/of/{subject}",
    ),
    (
        "GET",
        "/api/editor/sites/{site}/changes/{change}/of/{subject}/checks",
    ),
    ("POST", "/api/editor/sites/{site}/changes/{change}/picture"),
    ("POST", "/api/editor/sites/{site}/changes/{change}/reopen"),
    ("POST", "/api/editor/sites/{site}/changes/{change}/reply"),
    ("POST", "/api/editor/sites/{site}/changes/{change}/undo"),
    ("GET", "/api/editor/sites/{site}/desk"),
    ("GET", "/api/editor/sites/{site}/home"),
    ("GET", "/api/editor/sites/{site}/imports"),
    ("GET", "/api/editor/sites/{site}/inbox"),
    ("GET PUT", "/api/editor/sites/{site}/metrics"),
    ("GET", "/api/editor/sites/{site}/policy"),
    ("GET", "/api/editor/sites/{site}/preview-address"),
    ("GET", "/api/editor/sites/{site}/preview-links"),
    ("GET POST", "/api/editor/sites/{site}/releases"),
    ("GET POST", "/api/editor/sites/{site}/reviews"),
    ("GET", "/api/editor/sites/{site}/reviews/reviewers"),
    ("GET", "/api/editor/sites/{site}/reminders"),
    ("GET", "/api/editor/sites/{site}/seo"),
    ("GET", "/api/editor/sites/{site}/start"),
    ("GET POST", "/api/editor/sites/{site}/start/facts"),
    ("POST", "/api/editor/sites/{site}/start/undo"),
    ("GET", "/api/editor/templates"),
    ("GET", "/api/editor/templates/{id}"),
    ("GET", "/api/editor/templates/{id}/preview"),
    ("PATCH DELETE", "/api/editor/views/{id}"),
    ("GET", "/api/v1"),
    ("GET", "/api/v1/collections"),
    ("GET", "/api/v1/preview"),
    ("GET", "/api/v1/collections/{slug}/items"),
    ("GET", "/api/v1/collections/{slug}/items/{item}"),
    ("GET", "/api/v1/openapi.json"),
    ("GET", "/api/v1/pages"),
    ("GET", "/api/v1/pages/{*slug}"),
    ("GET", "/api/v1/{*rest}"),
    ("GET", "/editor"),
    ("GET", "/editor/"),
    ("GET", "/editor/{*path}"),
    ("GET", "/forms/{form_id}"),
    ("GET POST", "/graphql"),
    ("GET", "/healthz"),
    ("GET", "/media/fonts/{name}"),
    ("GET", "/media/{name}"),
    ("POST", "/metrics/{site}"),
];

/// What is switched off, and the sentence that says so.
const SHUT: &[(&str, &str, &str)] = &[
    ("POST", "/api/auth/browsers", words::DOOR),
    ("POST", "/api/auth/invite/accept", words::DOOR),
    ("POST", "/api/auth/invite/begin", words::DOOR),
    ("POST", "/api/auth/invite/finish", words::DOOR),
    ("POST", "/api/auth/invite/look", words::DOOR),
    ("POST", "/api/auth/keys/change", words::DOOR),
    ("POST", "/api/auth/keys/enroll", words::DOOR),
    ("POST", "/api/auth/keys/finish", words::DOOR),
    ("POST", "/api/auth/keys/remove", words::DOOR),
    ("POST", "/api/auth/keys/rename", words::DOOR),
    ("POST", "/api/auth/keys/verify", words::DOOR),
    ("POST", "/api/auth/login/begin", words::DOOR),
    ("POST", "/api/auth/login/finish", words::DOOR),
    ("POST", "/api/auth/password", words::DOOR),
    ("POST", "/api/auth/password/begin", words::DOOR),
    ("POST", "/api/auth/password/forgot", words::DOOR),
    ("POST", "/api/auth/password/login", words::DOOR),
    ("POST", "/api/auth/password/recover", words::DOOR),
    ("POST", "/api/auth/setup", words::DOOR),
    ("POST", "/api/auth/setup/begin", words::DOOR),
    ("POST", "/api/auth/setup/finish", words::DOOR),
    ("POST", "/api/auth/sso/begin", words::DOOR),
    ("GET", "/api/auth/sso/callback", words::DOOR),
    ("POST", "/api/auth/sso/connect", words::DOOR),
    ("POST", "/api/auth/sso/disconnect", words::DOOR),
    ("POST", "/api/auth/two-factor/begin", words::DOOR),
    ("POST", "/api/auth/two-factor/codes", words::DOOR),
    ("POST", "/api/auth/two-factor/disable", words::DOOR),
    ("POST", "/api/auth/two-factor/enable", words::DOOR),
    ("GET POST", "/api/auth/invites", words::OWNER),
    ("DELETE", "/api/auth/invites/{id}", words::OWNER),
    ("GET PUT", "/api/auth/password/by-mail", words::OWNER),
    ("GET POST", "/api/auth/roles", words::OWNER),
    ("POST", "/api/auth/roles/places", words::OWNER),
    ("PUT DELETE", "/api/auth/roles/{id}", words::OWNER),
    ("GET PUT", "/api/auth/sessions/policy", words::OWNER),
    ("GET PUT DELETE", "/api/auth/sso", words::OWNER),
    ("DELETE", "/api/auth/sso/removed/{id}", words::OWNER),
    ("PUT", "/api/auth/sso/required", words::OWNER),
    ("GET PUT", "/api/auth/two-factor/policy", words::OWNER),
    ("GET", "/api/auth/users", words::OWNER),
    ("PATCH DELETE", "/api/auth/users/{id}", words::OWNER),
    ("POST", "/api/auth/users/{id}/logout", words::OWNER),
    ("POST DELETE", "/api/auth/users/{id}/reset", words::OWNER),
    ("GET", "/api/editor/audit", words::OWNER),
    ("GET", "/api/editor/audit.csv", words::OWNER),
    ("GET PUT", "/api/editor/audit/keep", words::OWNER),
    ("GET PUT", "/api/editor/switch", words::OWNER),
    ("GET PUT", "/api/editor/updates", words::OWNER),
    ("POST", "/api/editor/erase", words::OWNER),
    ("POST", "/api/editor/backups/with-key", words::OWNER),
    ("GET POST", "/api/auth/support", words::OWNER),
    ("DELETE", "/api/auth/support/{id}", words::OWNER),
    ("POST", "/api/auth/support/look", words::DOOR),
    ("POST", "/api/auth/support/enter", words::DOOR),
    ("POST", "/api/auth/move", words::DOOR),
    ("POST", "/api/auth/move/finish", words::DOOR),
    ("GET", "/api/editor/sites/{site}/promotion", words::KEYS),
    (
        "GET",
        "/api/editor/sites/{site}/promotion/{kind}/{id}",
        words::KEYS,
    ),
    ("POST", "/api/editor/sites/{site}/promotions", words::KEYS),
    ("POST", "/api/editor/promotions/{id}/publish", words::KEYS),
    ("POST", "/api/editor/promotions/{id}/undo", words::KEYS),
    ("GET POST", "/api/editor/backups", words::OWNER),
    ("POST", "/api/editor/backups/verify", words::OWNER),
    ("GET", "/api/editor/backups/{id}", words::OWNER),
    ("PUT", "/api/editor/backups/nightly", words::OWNER),
    ("POST", "/api/editor/backups/nightly/delete", words::OWNER),
    ("POST", "/api/editor/backups/restore", words::OWNER),
    ("POST", "/api/editor/backups/restore/look", words::OWNER),
    ("POST", "/api/editor/backups/restore/file", words::OWNER),
    ("GET", "/api/editor/deploy", words::OWNER),
    ("GET PUT DELETE", "/api/editor/deploy/{kind}", words::OWNER),
    ("POST", "/api/editor/deploy/{kind}/now", words::OWNER),
    (
        "GET",
        "/api/editor/forms/{form_id}/submissions.csv",
        words::OWNER,
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/brand/additions",
        words::OWNER,
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/brand/changes",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/changes/check",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/changes/{id}/again",
        words::OWNER,
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/brand/changes/{id}/back",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/brand/changes/{id}/reach",
        words::OWNER,
    ),
    (
        "POST DELETE",
        "/api/editor/sites/{site_id}/brand/home",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/home/back",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/home/check",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/home/requests",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/home/things/{id}",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/brand/home/values",
        words::OWNER,
    ),
    (
        "GET PUT",
        "/api/editor/sites/{site_id}/brand/locations",
        words::OWNER,
    ),
    (
        "DELETE",
        "/api/editor/sites/{site_id}/brand/locations/{id}",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/brand/locations/{id}/invite",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/brand/office",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/brand/preview/{location}/{kind}/{id}",
        words::OWNER,
    ),
    (
        "GET POST",
        "/api/editor/sites/{site_id}/brand/requests",
        words::OWNER,
    ),
    (
        "GET PUT",
        "/api/editor/sites/{site_id}/brand/services",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/brand/shared",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/brand/shared/{id}",
        words::OWNER,
    ),
    ("POST", "/api/brand/join", words::OWNER),
    ("POST", "/api/brand/ask", words::OWNER),
    ("POST", "/api/brand/objects", words::OWNER),
    ("POST", "/api/brand/file", words::OWNER),
    ("POST", "/api/brand/tell", words::OWNER),
    ("POST", "/api/brand/request", words::OWNER),
    ("POST", "/api/brand/values", words::OWNER),
    ("POST", "/api/brand/leave", words::OWNER),
    ("POST", "/api/brand/news", words::OWNER),
    ("POST", "/api/editor/sites/{site_id}/addons", words::OWNER),
    (
        "POST",
        "/api/editor/sites/{site_id}/addon-file/load",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/addon-file",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/addon-file/{file}/{block}",
        words::OWNER,
    ),
    (
        "DELETE",
        "/api/editor/sites/{site_id}/addons/{id}",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/addons/{id}/file",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/addons/{id}/newest",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/addons/{id}/program",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/addons/{id}/version",
        words::OWNER,
    ),
    (
        "PUT",
        "/api/editor/sites/{site_id}/extensions/{id}/config",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/extensions/{id}/disable",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/extensions/{id}/enable",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/extensions/{id}/install",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/extensions/{id}/uninstall",
        words::OWNER,
    ),
    (
        "DELETE",
        "/api/editor/sites/{site_id}/forms/{form_id}",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/forms/{form_id}/submissions",
        words::OWNER,
    ),
    (
        "GET",
        "/api/editor/sites/{site_id}/forms/{form_id}/submissions.csv",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/forms/{form_id}/submissions/delete",
        words::OWNER,
    ),
    (
        "DELETE",
        "/api/editor/sites/{site_id}/forms/{form_id}/submissions/{submission_id}",
        words::OWNER,
    ),
    ("GET", "/api/editor/sites/{site_id}/messages", words::OWNER),
    (
        "POST",
        "/api/editor/sites/{site_id}/messages/read",
        words::OWNER,
    ),
    ("GET PUT", "/api/editor/sites/{site}/mail", words::OWNER),
    ("POST", "/api/editor/sites/{site}/mail/test", words::OWNER),
    ("PUT", "/api/editor/sites/{site}/policy", words::OWNER),
    (
        "PUT",
        "/api/editor/sites/{site}/preview-address",
        words::OWNER,
    ),
    ("PUT", "/api/editor/sites/{site_id}/code", words::OWNER),
    ("GET POST", "/api/editor/webhooks", words::OWNER),
    ("GET", "/api/editor/webhooks/events", words::OWNER),
    (
        "GET PATCH DELETE",
        "/api/editor/webhooks/{id}",
        words::OWNER,
    ),
    ("GET", "/api/editor/webhooks/{id}/deliveries", words::OWNER),
    (
        "GET",
        "/api/editor/webhooks/{id}/deliveries/{delivery_id}",
        words::OWNER,
    ),
    (
        "POST",
        "/api/editor/webhooks/{id}/deliveries/{delivery_id}/redeliver",
        words::OWNER,
    ),
    ("POST", "/api/editor/webhooks/{id}/test", words::OWNER),
    ("GET", "/metrics", words::OWNER),
    ("GET", "/healthz/details", words::OWNER),
    (
        "GET",
        "/.well-known/oauth-authorization-server",
        words::APPS,
    ),
    ("GET", "/.well-known/oauth-protected-resource", words::APPS),
    (
        "GET",
        "/.well-known/oauth-protected-resource/mcp",
        words::APPS,
    ),
    ("POST", "/api/editor/api-keys", words::KEYS),
    ("GET", "/api/editor/stream", words::STREAM),
    ("POST", "/api/editor/connect/check", words::APPS),
    ("POST", "/api/editor/connect/decision", words::APPS),
    ("POST", "/api/editor/connect/keys", words::APPS),
    ("PUT", "/api/editor/connect/limits", words::APPS),
    ("GET", "/api/editor/connect/others", words::APPS),
    ("POST", "/api/editor/connect/request", words::APPS),
    ("POST", "/api/editor/connect/visit", words::DOOR),
    (
        "GET",
        "/api/auth/oidc/.well-known/openid-configuration",
        words::DOOR,
    ),
    ("GET", "/api/auth/oidc/authorize", words::DOOR),
    ("GET", "/api/auth/oidc/keys", words::DOOR),
    ("POST", "/api/auth/oidc/token", words::DOOR),
    ("POST", "/api/editor/installations", words::DOOR),
    (
        "PATCH DELETE",
        "/api/editor/installations/{id}",
        words::DOOR,
    ),
    (
        "POST DELETE",
        "/api/editor/installations/{id}/sign-in",
        words::DOOR,
    ),
    ("GET", "/api/editor/installations/{id}/state", words::DOOR),
    ("DELETE", "/api/editor/connect/{id}", words::APPS),
    ("POST GET", "/mcp", words::APPS),
    ("PUT GET", "/mcp/files/{token}", words::APPS),
    ("GET", "/oauth/authorize", words::APPS),
    ("POST GET", "/oauth/revoke", words::APPS),
    ("POST GET", "/oauth/token", words::APPS),
    ("GET", "/_preview/_guest.css", words::SHARING),
    ("GET", "/_preview/_guest.js", words::SHARING),
    ("GET", "/_preview/{token}", words::SHARING),
    ("GET", "/_preview/{token}/", words::SHARING),
    ("GET POST", "/_preview/{token}/_comments", words::SHARING),
    ("GET POST", "/_preview/{token}/_open", words::SHARING),
    ("GET", "/_preview/{token}/_page", words::SHARING),
    ("GET", "/_preview/{token}/_page/", words::SHARING),
    ("GET", "/_preview/{token}/_page/{*path}", words::SHARING),
    ("GET", "/_preview/{token}/{*path}", words::SHARING),
    (
        "POST",
        "/api/editor/items/{target}/preview-links",
        words::SHARING,
    ),
    (
        "POST",
        "/api/editor/pages/{target}/preview-links",
        words::SHARING,
    ),
    ("DELETE", "/api/editor/preview-links/{link}", words::SHARING),
    (
        "POST",
        "/api/editor/sites/{site}/preview-links",
        words::SHARING,
    ),
    ("PUT", "/api/editor/notifications/preferences", words::MAIL),
    ("PUT DELETE", "/api/editor/ai/key", words::AI),
    ("POST", "/api/editor/ai/key/test", words::AI),
    ("GET PUT DELETE", "/api/editor/ai/team", words::AI),
    ("POST", "/api/editor/ai/team/test", words::AI),
    (
        "POST",
        "/api/editor/sites/{site}/imports/feed",
        words::IMPORT,
    ),
    ("POST", "/api/editor/sites/{site_id}/ai/ask", words::AI),
    (
        "DELETE",
        "/api/editor/sites/{site_id}/ai/drafts/{change}",
        words::AI,
    ),
    ("POST", "/api/editor/import", words::IMPORT),
    ("DELETE", "/api/editor/imports/{id}", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/cancel", words::IMPORT),
    ("PUT", "/api/editor/imports/{id}/choices", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/compare", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/files", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/publish", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/resume", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/run", words::IMPORT),
    ("POST", "/api/editor/imports/{id}/undo", words::IMPORT),
    ("POST", "/api/editor/sites/{site}/imports", words::IMPORT),
    (
        "POST",
        "/api/editor/sites/{site_id}/template-file",
        words::PICTURES_ONLY,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/template-file/{file}",
        words::PICTURES_ONLY,
    ),
    (
        "POST",
        "/api/editor/sites/{site_id}/locations/table",
        words::PICTURES_ONLY,
    ),
    (
        "POST",
        "/api/editor/collections/{id}/addon-files/{addon}/{format}",
        words::PICTURES_ONLY,
    ),
    ("POST", "/forms/{form_id}", words::FORMS),
];

/// Screens that people may look at although nothing on them works here. The
/// sentence comes with what the screen loads, as `demo`.
const NOTES: &[(&str, &str)] = &[
    ("/api/auth/account", words::DOOR),
    ("/api/editor/ai/key", words::AI),
    ("/api/editor/api-keys", words::KEYS),
    ("/api/editor/connect", words::APPS),
    ("/api/editor/items/{target}/preview-links", words::SHARING),
    ("/api/editor/pages/{target}/preview-links", words::SHARING),
    ("/api/editor/sites/{site}/imports", words::IMPORT),
    ("/api/editor/notifications/preferences", words::MAIL),
];

/// Requests that change nothing although they are sent like a change, and those
/// that only end somebody's own access. They work when nothing else has room.
/// The door asks before the router knows the address.
pub(super) fn takes_no_room(path: &str) -> bool {
    match path.strip_prefix("/api/editor/") {
        Some(rest) => {
            (rest.starts_with("pages/") && rest.ends_with("/bound"))
                || (rest.starts_with("sites/") && rest.ends_with("/design/preview"))
        }
        None => {
            path == "/graphql"
                || path == "/api/auth/devices/revoke"
                || path.starts_with("/api/auth/logout")
        }
    }
}

/// `None` means open.
type Rules = HashMap<String, Vec<(&'static str, Option<&'static str>)>>;

/// Demo copies, or one playground process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Demo,
    Playground,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| {
    let open = OPEN.iter().map(|(methods, path)| (methods, path, None));
    let shut = SHUT
        .iter()
        .map(|(methods, path, why)| (methods, path, Some(*why)));
    let mut rules = Rules::new();
    for (methods, path, why) in open.chain(shut) {
        let of = rules.entry((*path).to_owned()).or_default();
        of.extend(methods.split(' ').map(|method| (method, why)));
    }
    // Nobody has a key here, because nobody can make one.
    for (method, path) in crate::manage::listed() {
        let of = rules.entry(path).or_default();
        of.push((method, Some(words::KEYS)));
    }
    rules
});

fn set_rule(rules: &mut Rules, method: &'static str, path: &str, why: Option<&'static str>) {
    let of = rules.entry(path.to_owned()).or_default();
    if let Some(slot) = of.iter_mut().find(|(name, _)| *name == method) {
        slot.1 = why;
    } else {
        of.push((method, why));
    }
}

static PLAYGROUND_RULES: LazyLock<Rules> = LazyLock::new(|| {
    let mut rules = (*RULES).clone();
    set_rule(
        &mut rules,
        "POST",
        "/api/editor/media",
        Some(words::NO_UPLOADS),
    );
    set_rule(
        &mut rules,
        "POST",
        "/api/editor/sites/{site}/changes/{change}/picture",
        Some(words::NO_UPLOADS),
    );
    set_rule(&mut rules, "POST", "/forms/{form_id}", None);
    set_rule(
        &mut rules,
        "PUT",
        "/api/editor/sites/{site_id}/analytics/providers",
        Some(words::UNDECIDED),
    );
    rules
});

fn rules_for(kind: Kind) -> &'static Rules {
    match kind {
        Kind::Demo => &RULES,
        Kind::Playground => &PLAYGROUND_RULES,
    }
}

/// Every address that changes something, with its method, for tests that try
/// them all.
#[cfg(test)]
pub(crate) fn changing() -> Vec<(Method, &'static str)> {
    let shut = SHUT.iter().map(|(methods, path, _)| (*methods, *path));
    let all = OPEN.iter().copied().chain(shut);
    all.flat_map(|(methods, path)| methods.split(' ').map(move |m| (m.parse().unwrap(), path)))
        .filter(|(method, _): &(Method, _)| !method.is_safe())
        .collect()
}

/// Why this is refused, if it is.
fn refusal(rules: &Rules, method: &Method, path: Option<&str>) -> Option<&'static str> {
    // The published site. Nothing else is there without a route.
    let Some(path) = path else {
        return (!method.is_safe()).then_some(words::UNDECIDED);
    };
    let method = match *method {
        Method::HEAD => "GET",
        // Asks what is allowed, and changes nothing.
        Method::OPTIONS => return None,
        ref other => other.as_str(),
    };
    let rule = rules
        .get(path)
        .and_then(|of| of.iter().find(|(name, _)| *name == method));
    rule.map_or(Some(words::UNDECIDED), |(_, why)| *why)
}

pub(crate) async fn check(State(kind): State<Kind>, request: Request, next: Next) -> Response {
    let matched = request.extensions().get::<MatchedPath>().cloned();
    let path = matched.as_ref().map(MatchedPath::as_str);
    let say = |why: &'static str| match kind {
        Kind::Demo => why,
        Kind::Playground => words::playground(why),
    };
    if let Some(why) = refusal(rules_for(kind), request.method(), path) {
        return refused(request.headers(), say(why));
    }
    let note = NOTES
        .iter()
        .find(|(of, _)| request.method() == Method::GET && path == Some(*of));
    let response = next.run(request).await;
    match note {
        Some((_, note)) if response.status() == StatusCode::OK => {
            with_note(response, say(note)).await
        }
        _ => response,
    }
}

/// On a refused answer to somebody who opened the address as a page. The door
/// makes the page, because it knows how long the site lasts.
#[derive(Clone, Copy)]
pub(super) struct Refused(pub(super) &'static str);

fn refused(headers: &HeaderMap, why: &'static str) -> Response {
    let mut response = ApiError::forbidden(why).into_response();
    let page = headers
        .get(header::ACCEPT)
        .is_some_and(|kinds| kinds.as_bytes().starts_with(b"text/html"));
    if page {
        response.extensions_mut().insert(Refused(why));
    }
    response
}

async fn with_note(response: Response, note: &str) -> Response {
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = to_bytes(body, 1024 * 1024).await else {
        return ApiError::internal().into_response();
    };
    let mut told = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap_or_default();
    let Some(fields) = told.as_object_mut() else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    fields.insert("demo".into(), note.into());
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(told.to_string()))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::demo::tests::{config, demo, enter, get, signed};
    use axum::middleware;
    use axum::Router;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    /// Every address of the app with the methods it takes, as the router
    /// itself says them.
    pub(crate) async fn addresses(app: Router, guest: &str) -> BTreeMap<String, String> {
        let found = Arc::new(Mutex::new(None));
        let note = found.clone();
        let app = app.layer(middleware::from_fn(move |request: Request, next: Next| {
            let path = request.extensions().get::<MatchedPath>();
            *note.lock().unwrap() = path.map(|path| path.as_str().to_owned());
            async move { next.run(request).await }
        }));
        let mut all = BTreeMap::new();
        for path in crate::http::gate::tests::addresses() {
            // A method that no address takes and that changes nothing.
            let request = signed(Method::TRACE, &path, guest);
            let request = request.body(Body::empty()).unwrap();
            let response: Response = app.clone().oneshot(request).await.unwrap();
            let Some(path) = found.lock().unwrap().take() else {
                continue;
            };
            let allow = response.headers().get(header::ALLOW);
            let allow = allow.map(|a| a.to_str().unwrap().to_owned());
            all.insert(path, allow.unwrap_or(response.status().to_string()));
        }
        all
    }

    /// A new address fails here until somebody writes down whether strangers
    /// may use it in the demo.
    #[tokio::test]
    async fn every_address_has_a_decision() {
        let tmp = tempfile::tempdir().unwrap();
        let (demo, app) = demo(tmp.path()).await;
        let guest = enter(&app).await;
        let mut config = config(tmp.path());
        config.rate_limit_burst = 100_000;
        config.site_limits.site_rate_limit_burst = 100_000;
        let pool = demo.copy_of(&guest).state.pool.clone();
        let app = crate::http::app(&config, pool);

        let mut there = BTreeSet::new();
        for (path, methods) in addresses(app, &guest).await {
            let methods = methods.split(',').map(str::trim);
            for method in methods.filter(|m| !matches!(*m, "HEAD" | "OPTIONS")) {
                there.insert(format!("{method} {path}"));
            }
        }
        assert!(there.len() > 280, "{}", there.len());
        let mut decided = BTreeSet::new();
        for (path, rules) in RULES.iter() {
            for (method, _) in rules {
                let one = format!("{method} {path}");
                assert!(decided.insert(one.clone()), "decided twice: {one}");
            }
        }
        let missing: Vec<_> = there.difference(&decided).collect();
        assert!(
            missing.is_empty(),
            "may strangers use these in the demo? Decide in demo/rules.rs: {missing:#?}"
        );
        let gone: Vec<_> = decided.difference(&there).collect();
        assert!(gone.is_empty(), "not there any more: {gone:#?}");
    }

    /// The same for the work beside the answers.
    #[test]
    fn every_worker_has_a_decision() {
        const RUNS: &[&str] = &["publish/schedule.rs"];
        const RESTS: &[&str] = &[
            "forms/mod.rs",
            "import/jobs/mod.rs",
            "deploy/mod.rs",
            "host/chores.rs",
            "backup/nightly.rs",
            "addons/hooks.rs",
            "brand/worker.rs",
            "deploy/mod.rs",
            "mail.rs",
            "webhooks/deliver.rs",
        ];
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut folders = vec![src.clone()];
        let mut found = BTreeSet::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let name = path.strip_prefix(&src).unwrap().to_string_lossy();
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                // The alarm itself, and this file, which names the calls.
                let own = ["alarm.rs", "demo/rules.rs"].contains(&&*name);
                if name.ends_with(".rs") && !name.contains("test") && !own {
                    assert!(
                        !text.contains("time::interval("),
                        "{name} looks all the time. Use an alarm"
                    );
                    if text.contains("Alarm::new(") {
                        found.insert(name.into_owned());
                    }
                }
            }
        }
        let decided = RUNS.iter().chain(RESTS).map(|name| (*name).to_owned());
        assert_eq!(
            found,
            decided.collect(),
            "does a new worker run in the demo? See lib.rs"
        );
        // Whoever moves one of them to the others starts it in the demo.
        let code = std::fs::read_to_string(src.join("lib.rs")).unwrap();
        let (_, here) = code.split_once("async fn work_inside(").unwrap();
        let (here, _) = here.split_once("\n}").unwrap();
        assert_eq!(here.matches("::run").count(), RUNS.len(), "{here}");
        for file in RESTS {
            let module = file.split(['.', '/']).next().unwrap();
            assert!(!here.contains(&format!("{module}::")), "{module} runs");
        }
    }

    #[test]
    fn what_nobody_decided_is_refused() {
        let rules = rules_for(Kind::Demo);
        assert_eq!(
            refusal(rules, &Method::GET, Some("/api/editor/new")),
            Some(words::UNDECIDED)
        );
        assert_eq!(
            refusal(rules, &Method::PUT, Some("/api/editor/pages")),
            Some(words::UNDECIDED)
        );
        assert_eq!(refusal(rules, &Method::POST, None), Some(words::UNDECIDED));
        assert_eq!(
            refusal(rules, &Method::HEAD, Some("/api/editor/pages")),
            None
        );
        assert_eq!(refusal(rules, &Method::GET, None), None);
    }

    /// What is refused is refused at the door of the demo, and the screens say
    /// so before anybody tries.
    #[tokio::test]
    async fn what_gives_access_is_switched_off_and_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let (demo, app) = demo(tmp.path()).await;
        let guest = enter(&app).await;
        let pool = demo.copy_of(&guest).state.pool.clone();
        let page: String = sqlx::query_scalar("SELECT id FROM pages LIMIT 1")
            .fetch_one(&pool)
            .await
            .unwrap();

        let ways = [
            (
                Method::POST,
                "/api/editor/connect/keys".to_owned(),
                r#"{"name":"Script","level":"look","days":30}"#,
                words::APPS,
            ),
            (
                Method::POST,
                format!("/api/editor/pages/{page}/preview-links"),
                r#"{"days":7,"comments":true,"note":null,"password":null}"#,
                words::SHARING,
            ),
            (
                Method::POST,
                "/api/auth/password".to_owned(),
                r#"{"password":"a password of my own"}"#,
                words::DOOR,
            ),
            (
                Method::POST,
                "/api/auth/keys/enroll".to_owned(),
                "{}",
                words::DOOR,
            ),
            (
                Method::PUT,
                "/api/editor/notifications/preferences".to_owned(),
                r#"{"comments":false}"#,
                words::MAIL,
            ),
            (
                Method::PUT,
                "/api/editor/ai/key".to_owned(),
                r#"{"provider":"openai","key":"a real key"}"#,
                words::AI,
            ),
            (
                Method::POST,
                "/api/auth/invites".to_owned(),
                r#"{"role":"owner"}"#,
                words::OWNER,
            ),
        ];
        for (method, path, body, why) in ways {
            let request =
                signed(method, &path, &guest).header(header::CONTENT_TYPE, "application/json");
            let answer = app
                .clone()
                .oneshot(request.body(Body::from(body)).unwrap())
                .await
                .unwrap();
            assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{path}");
            assert!(
                answer
                    .headers()
                    .contains_key(header::CONTENT_SECURITY_POLICY),
                "{path}"
            );
            let told = to_bytes(answer.into_body(), 4096).await.unwrap();
            let told: serde_json::Value = serde_json::from_slice(&told).unwrap();
            assert_eq!(told["message"], why, "{path}");
        }
        let kept: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM ai_connections) + (SELECT count(*) FROM preview_links)
                  + (SELECT count(*) FROM ai_codes) + (SELECT count(*) FROM mail_outbox)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(kept, 0);

        let site: String = sqlx::query_scalar("SELECT id FROM sites")
            .fetch_one(&pool)
            .await
            .unwrap();
        for (path, note) in NOTES {
            let path = path
                .replace("/items/{target}", "/items/none")
                .replace("{site}", &site)
                .replace("{target}", &page);
            if path.contains("/items/none") {
                continue;
            }
            let answer = get(&app, &path, &guest).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}");
            assert_eq!(answer.json()["demo"], *note, "{path}");
        }
        // A person who follows an old link reads a page, not a line of code.
        let request =
            signed(Method::GET, "/_preview/abc", &guest).header(header::ACCEPT, "text/html,*/*");
        let answer = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(answer.status(), StatusCode::FORBIDDEN);
        let told = to_bytes(answer.into_body(), 64 * 1024).await.unwrap();
        assert!(String::from_utf8_lossy(&told).contains(words::SHARING));
    }
}
