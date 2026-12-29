//! What takes effect at once and that somebody can ask for all the same.
//!
//! Such a change is the body that its direct route takes. To show what it
//! does, it is made, what visitors have then is read, and it is taken back:
//! nobody has to describe a change a second time, and what a reviewer sees is
//! what they get. An approval makes it once more, and only counts while both
//! sides are still what was shown: what is there now, and what comes of it.
//!
//! A new change of this kind is one implementation of [`AtOnce`] beside its
//! route, a [`Kind`](super::Kind), and a line in [`of_kind!`].

use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Res, WireBody};
use crate::http::AppState;
use crate::publish::Instead;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::future::{ready, Future};

/// Where a change belongs.
#[derive(Clone, Copy)]
pub(crate) struct On<'a> {
    pub site: &'a str,
    /// What the change is about. Of something new, the id it gets.
    pub target: &'a str,
}

/// The two people behind a change that was approved.
#[derive(Clone, Copy)]
pub(crate) struct By<'a> {
    /// Whoever makes it: the one who approves it.
    pub actor: Actor<'a>,
    /// Whoever asked for it, and wrote what it says.
    pub writer: &'a str,
    /// The one of the two who may make such a change alone. What goes on
    /// later goes on with their rights.
    pub backer: &'a str,
}

/// What a change is about, as it is now.
pub(crate) struct Face {
    /// What the request is called.
    pub title: String,
    /// What the reviewer reads: each value that differs is a line.
    pub shown: Value,
    /// Everything else that the change was thought up for. When it differs, the
    /// request is out of date.
    pub rests_on: Value,
}

impl Face {
    pub(crate) fn new(title: String, shown: Value) -> Self {
        Self {
            title,
            shown,
            rests_on: Value::Null,
        }
    }

    pub(crate) fn on(self, rests_on: Value) -> Self {
        Self { rests_on, ..self }
    }

    /// The same again means that nothing which counts has changed.
    pub(super) fn digest(&self) -> String {
        gesso_db::approvals::digest(&json!([self.shown, self.rests_on]))
    }
}

/// A page that shows what a change comes to, for the frame in the request.
pub(crate) fn frame(name: &str, src: String) -> Value {
    json!({ "name": name, "src": src })
}

/// A page that is online, as it will be once this request is carried out.
pub(crate) fn frame_of(request: &str, target: &str, name: &str) -> Value {
    frame(name, format!("/api/editor/reviews/{request}/look/{target}"))
}

/// One more named line. Two things can have the same name.
pub(crate) fn line(lines: &mut Map<String, Value>, name: &str, value: Value) {
    let mut key = name.to_owned();
    let mut more = 2;
    while lines.contains_key(&key) {
        key = format!("{name} ({more})");
        more += 1;
    }
    lines.insert(key, value);
}

pub(crate) trait AtOnce: WireBody + Send + Sync {
    /// What somebody needs to make this change without asking.
    const NEEDS: Permission;

    /// The id that the request is filed under. One that covers the whole site
    /// has that of the site.
    fn target(&self, site: &str, given: Option<&str>) -> Option<String> {
        let _ = site;
        given.map(str::to_owned)
    }

    /// Whether `other`, which the same person asked for about the same thing,
    /// is the same change. The newer one takes its place.
    fn replaces(&self, other: &Self) -> bool {
        let _ = other;
        true
    }

    /// Whether all of it is in this part of the site.
    fn is_inside(
        &self,
        conn: &mut SqliteConnection,
        on: On<'_>,
        reach: &Reach,
    ) -> impl Future<Output = Result<bool, DbError>> + Send {
        let _ = (conn, on, reach);
        ready(Ok(false))
    }

    /// Refuse what the direct route would not take from this person either,
    /// besides [`Self::NEEDS`].
    fn check(
        &self,
        conn: &mut SqliteConnection,
        on: On<'_>,
        user: &AuthUser,
    ) -> impl Future<Output = Res<()>> + Send {
        let _ = (conn, on, user);
        ready(Ok(()))
    }

    /// What it is about, before the change and after it. `None` when that is
    /// gone.
    fn face(
        &self,
        conn: &mut SqliteConnection,
        on: On<'_>,
    ) -> impl Future<Output = Res<Option<Face>>> + Send;

    fn make(
        self,
        conn: &mut SqliteConnection,
        state: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> impl Future<Output = Res<()>> + Send;

    /// What whoever sends it was shown besides the differences: `frames` with
    /// pages as they will be, and whatever else its own screen shows. `id` is
    /// that of the request.
    fn look(
        &self,
        conn: &mut SqliteConnection,
        on: On<'_>,
        id: &str,
    ) -> impl Future<Output = Res<Value>> + Send {
        let _ = (conn, on, id);
        ready(Ok(Value::Null))
    }

    /// Drafts that go online with it. Nobody approves one they worked on.
    fn drafts<'a>(&'a self, on: On<'a>) -> Vec<&'a str> {
        let _ = on;
        Vec::new()
    }

    /// Make a change visible that only counts for a few or from a day on, for
    /// the frames of [`Self::look`]. `instead` is what comes of the change.
    fn seen(&self, on: On<'_>, instead: &mut Instead) {
        let _ = (on, instead);
    }
}

/// Run the same code for whatever kind of change this is. `$body` is the type
/// of its body in there. `else` is for the kinds that have a way of their own in
/// the module above.
macro_rules! of_kind {
    ($kind:expr, $body:ident => $do:expr, else $other:expr) => {{
        use crate::reviews::Kind;
        macro_rules! of {
            ($type:ty) => {{
                type $body = $type;
                $do
            }};
        }
        match $kind {
            Kind::ItemEnd | Kind::PageEnd => of!(crate::publish::SetEnd),
            Kind::ItemOrder => of!(crate::content::Order),
            Kind::MenuWords => of!(crate::appearance::languages::Words),
            Kind::FormWords => of!(crate::forms::languages::InLanguage),
            Kind::SiteDetails => of!(crate::start::Facts),
            Kind::SiteDetailsUndo => of!(crate::start::Undo),
            Kind::PagesPublish => of!(crate::publish::together::Together),
            Kind::ImportUndo => of!(crate::import::jobs::TakeBack),
            Kind::LocationChange => of!(crate::locations::New),
            Kind::LocationChangeBack => of!(crate::locations::Back),
            Kind::LocationTrial => of!(crate::locations::Few),
            Kind::LocationTrialEnd => of!(crate::locations::EndTrial),
            Kind::LocationOffers => of!(crate::locations::Cells),
            Kind::LocationWhere => of!(crate::locations::WhereBody),
            Kind::LocationAnswer => of!(crate::locations::Answer),
            Kind::MediaDescribe => of!(crate::media::Description),
            Kind::CollectionUpdate => of!(crate::content::PatchCollection),
            Kind::FieldUpdate => of!(crate::content::PatchField),
            Kind::FieldOrder => of!(crate::content::FieldOrder),
            Kind::AppearanceRestore => of!(crate::appearance::history::Restore),
            _ => $other,
        }
    }};
}
pub(super) use of_kind;
