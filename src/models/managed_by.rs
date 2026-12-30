use laravel::db;
use serde::Serialize;

/// The tool that keeps a record, and which of its configurations does, such as `ansible` and `prod`.
#[laravel::input]
#[derive(Clone, Debug, PartialEq, Serialize, db::Json)]
pub struct ManagedBy {
    #[validate(
        required,
        max_length(32),
        regex(r"\A[A-Za-z0-9._-]+\z").message("A tool's name holds letters, digits, dots, dashes and underscores.")
    )]
    pub tool: String,
    #[validate(max_length(128))]
    pub scope: Option<String>,
}
