//! Automations: an event is recorded, matched against the flows that listen for it, and each match
//! runs the flow's published graph as one durable workflow.

pub mod catalog;
pub mod effects;
pub mod events;
pub mod flows;
pub mod graph;
pub mod limits;
pub mod matching;
pub mod messages;
pub mod notices;
pub mod options;
pub mod reach;
pub mod rules;
pub mod runtime;
pub mod scope;
pub mod subject;
pub mod templates;
pub mod validation;
pub mod views;
