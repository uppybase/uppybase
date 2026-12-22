//! What the server that is being left answers to the server that takes over. Every request is
//! signed with the pairing code and every answer is sealed with it, so none of this needs a session.

pub mod cancellation;
pub mod completion;
pub mod dump;
pub mod handover;
pub mod key;
pub mod manifest;
pub mod secrets;
