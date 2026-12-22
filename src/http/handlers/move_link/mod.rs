//! What the two servers of a move answer to each other: the one that is being left during the
//! move, and both of them afterwards, until it is closed. Every request is signed with the pairing
//! code and every answer is sealed with it, so none of this needs a session.

pub mod arrival;
pub mod cancellation;
pub mod closure;
pub mod completion;
pub mod dump;
pub mod handover;
pub mod heartbeat;
pub mod key;
pub mod manifest;
pub mod reach;
pub mod secrets;
