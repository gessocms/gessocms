//! What a tool is, and which there are.
//!
//! To add one, write a [`Tool`] next to its code and put it into [`TOOLS`] at
//! its place in the order. The rest follows from its level: who sees it in the
//! list, who may call it, and what the consent page says a level can do.
//!
//! The dispatcher has checked these things before `run` is called: the token,
//! the limits, the level of the connection, the permissions of the person, the
//! names of the arguments, and that the required ones are there. A tool still
//! asks [`Caller::can`] for what depends on its arguments.

use super::{get_site, words};
use crate::auth::AuthUser;
use crate::http::AppState;
use crate::suggest::refusal::cut;
pub(crate) use crate::suggest::refusal::{Code, Problem, Refusal, MAX_BYTES, MAX_CHARS};
use gesso_core::roles::Permission;
use gesso_db::connections::{Level, Limits};
use gesso_db::DbError;
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::future::Future;
use std::pin::Pin;

/// In the order every list has: get_site, find_content, read_content,
/// read_change, create_content, edit_content, edit_site, add_media,
/// undo_change, publish_change.
pub(super) const TOOLS: &[&Tool] = &[&get_site::TOOL];

/// Data beside the text goes into the context of the model a second time.
const MAX_DATA: usize = 4_000;

pub(crate) struct Tool {
    pub name: &'static str,
    /// For people, in the lists of their apps.
    pub title: &'static str,
    /// For the model: what it does, and when to use it.
    pub description: &'static str,
    /// Lowest level of a connection that has this tool.
    pub level: Level,
    /// What the person needs beside what [`Level::needs`] asks for.
    pub needs: &'static [Permission],
    /// JSON Schema of the arguments, an object with `properties`.
    pub input: fn() -> Value,
    pub hints: Hints,
    pub run: for<'a> fn(Call<'a>) -> Running<'a>,
}

/// Apps ask people less often about tools that only read.
#[derive(Clone, Copy)]
pub(crate) struct Hints {
    /// Changes nothing at all.
    pub read_only: bool,
    /// Changes or deletes something that is there.
    pub destructive: bool,
    /// Reaches other computers than this one.
    pub open_world: bool,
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

    /// Record a change with the person and the app. Belongs into the
    /// transaction of the change.
    #[allow(dead_code)] // For the tools that change something.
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

/// What a tool answers.
pub(crate) struct Answer {
    /// For the model. At most [`MAX_CHARS`] and [`MAX_BYTES`]: a tool pages
    /// its answers itself, and says how to get the rest.
    pub text: String,
    /// A few small facts for programs, such as an id. Not the text again.
    pub data: Option<Map<String, Value>>,
}

impl Answer {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            data: None,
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
    let schema = (tool.input)();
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

/// A tool as `tools/list` shows it.
pub(super) fn listed(tool: &Tool) -> Value {
    json!({
        "name": tool.name,
        "title": tool.title,
        "description": tool.description,
        "inputSchema": (tool.input)(),
        "annotations": {
            "title": tool.title,
            "readOnlyHint": tool.hints.read_only,
            "destructiveHint": tool.hints.destructive,
            "openWorldHint": tool.hints.open_world,
        },
    })
}

/// Levels that add at least one tool, with the titles of what each adds. A
/// level nothing uses is not offered to anybody.
pub(super) fn levels(tools: &[&Tool]) -> Vec<(Level, Vec<&'static str>)> {
    Level::ALL
        .into_iter()
        .map(|level| {
            let adds = tools.iter().filter(|tool| tool.level == level);
            (level, adds.map(|tool| tool.title).collect::<Vec<_>>())
        })
        .filter(|(_, adds)| !adds.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_a_place_in_the_order_and_a_complete_description() {
        const ORDER: [&str; 10] = [
            "get_site",
            "find_content",
            "read_content",
            "read_change",
            "create_content",
            "edit_content",
            "edit_site",
            "add_media",
            "undo_change",
            "publish_change",
        ];
        let places: Vec<usize> = TOOLS
            .iter()
            .map(|tool| ORDER.iter().position(|name| *name == tool.name).unwrap())
            .collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]));
        for tool in TOOLS {
            let schema = (tool.input)();
            assert_eq!(schema["type"], "object", "{}", tool.name);
            assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
            assert!(schema["properties"].is_object(), "{}", tool.name);
            assert!(!tool.title.is_empty() && !tool.description.is_empty());
            assert_eq!(
                tool.hints.read_only,
                tool.level == Level::Look,
                "{}: looking changes nothing, and everything else does",
                tool.name
            );
        }
    }
}
