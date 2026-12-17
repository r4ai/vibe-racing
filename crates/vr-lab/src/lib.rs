//! Analysis of kept sessions: the library, a lap's channels against the
//! distance, laps side by side with the time gained and lost, and the
//! numbers an engineer reads off a channel.
//!
//! The studio (`vr-studio`) and the command line (`vr lab`) both go through
//! here, so a person and an agent see the same numbers.

pub mod balance;
pub mod board;
pub mod brake;
pub mod channels;
pub mod coach;
pub mod compare;
pub mod exit;
pub mod lap;
pub mod layout;
pub mod ld;
pub mod library;
pub mod line;
pub mod math;
pub mod notes;
pub mod outing;
pub mod pace;
pub mod platform;
pub mod race;
pub mod report;
pub mod setup;
pub mod sheet;
pub mod shift;
pub mod stats;
pub mod targets;
pub mod track;
pub mod tyres;

pub use channels::{ChannelInfo, Group};
pub use compare::{Aligned, Overlay, Segment, SegmentLap, SegmentRow};
pub use lap::{LapData, Source, Want};
pub use library::{Entry, Filter};
pub use sheet::{Sheet, SheetRow};
pub use stats::{Bin, Pedals, Stats};
