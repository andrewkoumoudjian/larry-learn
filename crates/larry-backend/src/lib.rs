//! larry-backend: the ACP backend behind `opencode_kit::client::Server`
//! (see `docs/larry/BACKEND_SEAM.md` §3–§4 and §7).
//!
//! An ACP agent (opencode, Vibe, Gemini, …) speaks `session/update`; the app's reducer speaks
//! opencode `session.*` events. This crate translates one into the other, answers the app's
//! `GET /api/...` reads from local state, and persists every session as
//! `<subject>/sessions/<id>.jsonl` ("store events, fold on read").
//!
//! Ownership: WP-B owns `machine`, `translate`, `read`, `write`, `pending`, `agent`;
//! WP-C owns `store`. This file is the orchestrator's: ask before changing it.
#![forbid(unsafe_code)]

pub mod agent;
pub mod machine;
pub mod pending;
pub mod read;
pub mod store;
pub mod translate;
pub mod write;
