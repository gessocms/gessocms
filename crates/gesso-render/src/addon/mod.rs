//! Blocks that an add-on brings: a checked file that says which fields a block
//! has, the HTML it becomes and its styles. Nothing in it is run. The server
//! draws the same block for the page and for the editor.

mod expr;
mod fields;
mod file;
mod shelf;
mod styles;
mod template;

pub use fields::{problem_in, problem_with, Choice, Field, FieldType, Setting, SettingType};
pub use file::{
    class_of, version_of, Addon, Block, BlockSpec, Every, FileFormat, Problem, Program, Use,
    FORMAT, MAX_FILE,
};
pub use shelf::Blocks;
pub use template::Given;

/// The class of the element around every block of an add-on.
pub(crate) const BOX: &str = "gesso-addon";
