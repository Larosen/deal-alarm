//! Deal-Alarm: beobachtet Preise bei mehreren Quellen (expert, Euronics/media@home, Amazon)
//! und schickt per ntfy und/oder Home Assistant einen Alarm, sobald der Wunschpreis erreicht ist.

pub mod activity;
pub mod api;
pub mod channels;
pub mod checker;
pub mod clientip;
pub mod debug;
pub mod model;
pub mod notifier;
pub mod push;
pub mod ratelimit;
pub mod scan;
pub mod shops;
pub mod storage;
pub mod util;
