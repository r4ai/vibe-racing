//! Game-agnostic race telemetry model.
//!
//! Every game adapter converts its native telemetry into [`Frame`]s and exposes
//! itself through [`TelemetrySource`]. Everything above this crate (analysis,
//! CLI, HTTP, MCP) only ever sees these types.
//!
//! Units are SI unless the field name says otherwise: seconds, metres, litres,
//! degrees Celsius, metres per second.

pub mod bind;
mod control;
mod frame;
pub mod keys;
pub mod layout;
pub mod shm;
mod source;

pub use control::*;
pub use frame::*;
pub use source::*;
