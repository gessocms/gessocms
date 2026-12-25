//! What a tool is, and which there are.
//!
//! To add one, write a [`Tool`] next to its code, put it into [`TOOLS`] at its
//! place in the order, and say in `tools.json` what apps are told about it.
//! The rest follows from its level: who sees it in the list, who may call it,
//! and what the consent page says a level can do.
//!
//! The dispatcher has checked these things before `run` is called: the token,
//! the limits, the level of the connection, the permissions of the person, the
//! names of the arguments, and that the required ones are there. A tool still
//! asks [`Caller::can`] for what depends on its arguments.

use super::{files, get_site, read, words, write};
use crate::auth::AuthUser;
use crate::http::AppState;
use crate::suggest::change::Who;
use crate::suggest::refusal::cut;
pub(crate) use crate::suggest::refusal::{Code, Problem, Refusal, MAX_BYTES, MAX_CHARS};
use gesso_core::roles::Permission;
use gesso_db::connections::{self, Level, Limits};
use gesso_db::{DbError, Tx};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;

/// In the order of `tools.json`, which is the order every list has.
pub(super) const TOOLS: &[&Tool] = &[
    &get_site::TOOL,
    &read::FIND,
    &read::CONTENT,
    &read::CHANGE,
    &write::CREATE,
    &write::EDIT,
    &write::SITE,
    &files::ADD,
    &write::UNDO,
    &write::PUBLISH,
];

/// What apps are told about the tools, word for word. Apps keep it, and it is
/// in the context of the model all the time: a change of this file is a change
/// for everybody who has connected one.
static TOLD: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json"));

/// The entry of a tool in `tools.json`.
pub(super) fn told(name: &str) -> &'static Value {
    let all = TOLD["tools"].as_array().into_iter().flatten();
    all.into_iter()
        .find(|tool| tool["name"] == name)
        .unwrap_or(&Value::Null)
}

/// Data beside the text goes into the context of the model a second time.
const MAX_DATA: usize = 4_000;

pub(crate) struct Tool {
    pub name: &'static str,
    /// What an app is told about the tool of this name: its title, for people;
    /// what it does and when to use it, for the model; the JSON Schema of its
    /// arguments; and whether it changes anything.
    pub told: fn(&str) -> &'static Value,
    /// Lowest level of a connection that has this tool.
    pub level: Level,
    /// What the person needs beside what [`Level::needs`] asks for.
    pub needs: &'static [Permission],
    pub run: for<'a> fn(Call<'a>) -> Running<'a>,
}

impl Tool {
    /// As `tools/list` shows it.
    pub(super) fn listed(&self) -> &'static Value {
        (self.told)(self.name)
    }

    fn title(&self) -> &'static str {
        self.listed()["title"].as_str().unwrap_or(self.name)
    }
}

pub(crate) type Running<'a> = Pin<Box<dyn Future<Output = Result<Answer, Problem>> + Send + 'a>>;

/// One call that is allowed.
pub(crate) struct Call<'a> {
    pub state: &'a AppState,
    pub caller: &'a Caller,
    args: Value,
}

impl Call<'_> {
    /// The arguments as the tool's own type. Give it
    /// `#[serde(deny_unknown_fields)]`.
    pub(crate) fn args<T: DeserializeOwned>(&self) -> Result<T, Refusal> {
        serde_json::from_value(self.args.clone()).map_err(|error| {
            let why = error.to_string();
            let code = match why.starts_with("unknown field") {
                true => Code::UnknownField,
                false => Code::ValueRefused,
            };
            Refusal::new(code, words::refused::wrong_value(&short(&why)))
                .next(words::refused::FIX_AND_REPEAT)
        })
    }
}

/// Who is asking: an app, on behalf of a person, as both are now.
pub(crate) struct Caller {
    /// Id of the connection.
    pub connection: String,
    /// Name of the app, for "Made by Claude" and the activity list.
    pub app: String,
    pub site: String,
    /// What the connection may do now: never more than its person.
    pub level: Level,
    /// The person, as every function of the editor wants them.
    pub user: AuthUser,
    pub ip: Option<String>,
    pub limits: Limits,
    pub(super) last_used_at: Option<i64>,
}

impl Caller {
    /// Whether the person may do this now. Ask at every call, for everything
    /// beside the level.
    pub(crate) fn can(&self, permission: Permission) -> bool {
        self.user.can(permission)
    }

    /// The same person and app, as the service for suggestions knows them.
    pub(crate) fn who(&self) -> Who<'_> {
        Who {
            user: &self.user,
            app: &self.app,
            connection: Some(&self.connection),
            person: false,
            ip: self.ip.as_deref(),
        }
    }

    /// Take the turn to write. Somebody may have ended the connection since the
    /// call came in, or given its person other rights.
    pub(crate) async fn begin(&self, state: &AppState) -> Result<Tx, Problem> {
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        if state.switch.now().read_only() {
            return Err(closed().into());
        }
        let person = &self.user.0;
        let rights = (person.role, person.design);
        let id = &self.connection;
        match connections::unchanged_in(&mut tx, id, &person.user_id, rights).await? {
            true => Ok(tx),
            false => Err(Refusal::new(Code::NeedsPerson, words::refused::MEANWHILE)
                .next(words::refused::AGAIN)
                .into()),
        }
    }

    /// Record a change with the person and the app. Belongs into the
    /// transaction of the change.
    pub(crate) async fn audit(
        &self,
        conn: &mut SqliteConnection,
        event: &str,
        subject: Option<&str>,
        detail: &str,
    ) -> Result<(), DbError> {
        let detail = match detail {
            "" => format!("by {}", self.app),
            detail => format!("by {}: {detail}", self.app),
        };
        gesso_db::audit::record(
            conn,
            event,
            Some(&self.user.0.user_id),
            subject,
            self.ip.as_deref(),
            Some(&detail),
        )
        .await
    }

    /// Why a tool that changes something says no while the site is closed to
    /// changes. Looking works meanwhile.
    pub(super) fn waits(&self, state: &AppState, tool: &Tool) -> Option<Refusal> {
        let changes = tool.level > Level::Look;
        (changes && state.switch.now().read_only()).then(closed)
    }

    pub(super) fn has(&self, tool: &Tool) -> bool {
        self.refuses(tool).is_none()
    }

    /// Why this caller may not use a tool.
    pub(super) fn refuses(&self, tool: &Tool) -> Option<Refusal> {
        use words::refused as say;
        // The level may be low because the person's own rights are.
        let person = tool.level.needs().is_none_or(|need| self.can(need));
        if tool.level > self.level {
            if person {
                return Some(
                    Refusal::new(Code::NeedsPerson, say::level(tool.name, self.level))
                        .next(say::level_next(tool.level)),
                );
            }
        } else if tool.needs.iter().all(|need| self.can(*need)) {
            return None;
        }
        let design = person
            && tool.needs.contains(&Permission::ManageAppearance)
            && !self.can(Permission::ManageAppearance);
        Some(if design {
            Refusal::new(Code::NeedsDesign, say::DESIGN)
                .allowed(say::DESIGN_ALLOWED)
                .next(say::PERSON_NEXT)
        } else {
            Refusal::new(Code::NeedsPerson, say::PERSON)
                .allowed(say::PERSON_ALLOWED)
                .next(say::PERSON_NEXT)
        })
    }
}

fn closed() -> Refusal {
    Refusal::new(Code::ReadOnly, words::refused::CLOSED).next(words::refused::CLOSED_NEXT)
}

/// What a tool answers.
pub(crate) struct Answer {
    /// For the model. At most [`MAX_CHARS`] and [`MAX_BYTES`]: a tool pages
    /// its answers itself, and says how to get the rest.
    pub text: String,
    /// A few small facts for programs, such as an id. Not the text again.
    pub data: Option<Map<String, Value>>,
    /// Small pictures, for `read_content` of files.
    pub pictures: Vec<Picture>,
}

pub(crate) struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl Answer {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            data: None,
            pictures: Vec::new(),
        }
    }
}

/// Run a tool the caller may use.
pub(super) async fn run(
    tool: &Tool,
    state: &AppState,
    caller: &Caller,
    args: Map<String, Value>,
) -> Result<Answer, Problem> {
    check_names(tool, &args)?;
    let call = Call {
        state,
        caller,
        args: Value::Object(args),
    };
    let mut answer = (tool.run)(call).await?;
    cut(&mut answer.text, MAX_CHARS, MAX_BYTES);
    answer.data = answer
        .data
        .filter(|data| Value::Object(data.clone()).to_string().len() <= MAX_DATA);
    Ok(answer)
}

fn check_names(tool: &Tool, args: &Map<String, Value>) -> Result<(), Refusal> {
    use words::refused as say;
    let schema = &tool.listed()["inputSchema"];
    let known: Vec<&str> = schema["properties"]
        .as_object()
        .into_iter()
        .flat_map(|properties| properties.keys().map(String::as_str))
        .collect();
    let refuse = |code, what| {
        Err(Refusal::new(code, what)
            .allowed(say::known_fields(&known))
            .next(say::FIX_AND_REPEAT))
    };
    if let Some(name) = args.keys().find(|name| !known.contains(&name.as_str())) {
        let name: String = name.chars().take(60).collect();
        return refuse(Code::UnknownField, say::unknown_field(&name));
    }
    let mut required = schema["required"].as_array().into_iter().flatten();
    if let Some(name) = required.find_map(|name| {
        let name = name.as_str()?;
        (!args.contains_key(name)).then(|| name.to_owned())
    }) {
        return refuse(Code::ValueRefused, say::missing(&name));
    }
    Ok(())
}

/// The reason a value was refused repeats the value. Its beginning names that,
/// and its end says what is allowed.
fn short(why: &str) -> String {
    const HEAD: usize = 80;
    const TAIL: usize = 120;
    let length = why.chars().count();
    if length <= HEAD + TAIL {
        return why.to_owned();
    }
    let head = why.chars().take(HEAD);
    let tail = why.chars().skip(length - TAIL);
    head.chain(['…']).chain(tail).collect()
}

/// Levels that add at least one tool, with the titles of what each adds. A
/// level nothing uses is not offered to anybody.
pub(super) fn levels(tools: &[&Tool]) -> Vec<(Level, Vec<&'static str>)> {
    Level::ALL
        .into_iter()
        .map(|level| {
            let adds = tools.iter().filter(|tool| tool.level == level);
            (level, adds.map(|tool| tool.title()).collect::<Vec<_>>())
        })
        .filter(|(_, adds)| !adds.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_place_in_the_order_and_a_complete_description() {
        let all = TOLD["tools"].as_array().unwrap();
        let order: Vec<&str> = all.iter().map(|t| t["name"].as_str().unwrap()).collect();
        let names: Vec<&str> = TOOLS.iter().map(|tool| tool.name).collect();
        assert_eq!(names, order);
        for tool in TOOLS {
            let (name, told) = (tool.name, tool.listed());
            let schema = &told["inputSchema"];
            assert_eq!(schema["type"], "object", "{name}");
            assert_eq!(schema["additionalProperties"], false, "{name}");
            assert!(schema["properties"].is_object() && schema["required"].is_array());
            assert!(!tool.title().is_empty() && told["description"].is_string());
            let hints = &told["annotations"];
            assert_eq!(
                hints["readOnlyHint"],
                tool.level == Level::Look,
                "{name}: looking changes nothing, and everything else does"
            );
            assert!(hints["openWorldHint"].is_boolean(), "{name}");
        }
    }

    #[test]
    fn the_list_fits_into_every_context() {
        // About 2,000 tokens, in every conversation of everybody.
        let size = TOLD.to_string().len();
        assert!(size <= 9_000, "{size} bytes");
    }
}
