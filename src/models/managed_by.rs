use std::fmt;

use laravel::db::{self, Condition};
use laravel::model::{Column, Model};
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

impl fmt::Display for ManagedBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scope {
            Some(scope) => write!(f, "{}/{scope}", self.tool),
            None => write!(f, "{}", self.tool),
        }
    }
}

impl ManagedBy {
    /// Matches what exactly this configuration keeps, and not what others of the same tool do.
    pub fn keeps<M: Model>(&self, column: Column<M, Option<ManagedBy>>) -> Condition {
        let tool = column.path("tool").eq(&self.tool);

        match &self.scope {
            Some(scope) => tool & column.path("scope").eq(scope),
            None => tool & column.path("scope").is_null(),
        }
    }
}

/// A tool, and which of its configurations when only that one is meant.
pub struct ManagedByFilter {
    tool: String,
    scope: Option<String>,
}

impl ManagedByFilter {
    /// Reads `tool` or `tool/scope`.
    pub fn parse(filter: &str) -> Self {
        match filter.split_once('/') {
            Some((tool, scope)) => Self {
                tool: tool.into(),
                scope: Some(scope.into()),
            },
            None => Self {
                tool: filter.into(),
                scope: None,
            },
        }
    }

    pub fn matches<M: Model>(&self, column: Column<M, Option<ManagedBy>>) -> Condition {
        let tool = column.path("tool").eq(&self.tool);

        match &self.scope {
            Some(scope) => tool & column.path("scope").eq(scope),
            None => tool,
        }
    }

    pub fn is(&self, managed_by: Option<&ManagedBy>) -> bool {
        managed_by.is_some_and(|by| by.tool == self.tool && (self.scope.is_none() || by.scope == self.scope))
    }
}
