//! The one service behind every suggestion: of an app that is connected, and
//! of the AI in the editor.
//!
//! An app reads an outline and answers with edits at addresses. Both are
//! translated here, against one validator, and what comes out is a change that
//! a person decides about. Nothing in here knows how a call came in.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the tools of connected apps and the review screen use the rest of it"
    )
)]

pub(crate) mod addon;
pub(crate) mod address;
pub(crate) mod build;
pub(crate) mod change;
pub(crate) mod decide;
pub(crate) mod edit;
pub(crate) mod files;
pub(crate) mod find;
pub(crate) mod names;
pub(crate) mod outline;
pub(crate) mod outside;
mod own;
pub(crate) mod person;
pub(crate) mod picture;
pub(crate) mod read;
pub(crate) mod refs;
pub(crate) mod refusal;
pub(crate) mod review;
pub(crate) mod say;
pub(crate) mod site;
pub(crate) mod tell;
pub(crate) mod told;
pub(crate) mod translate;
pub(crate) mod unsaid;
pub(crate) mod value;

#[cfg(test)]
pub(crate) mod tests;
