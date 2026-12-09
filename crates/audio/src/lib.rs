//! folio-audio: in-process audio capture + streaming Whisper transcription (prototype).
//!
//! ```no_run
//! use folio_audio::*;
//! let mut cfg = SessionConfig::new(SourceConfig::Live { mic: Some(DeviceSel::Default), loopback: Some(DeviceSel::Default) });
//! cfg.model_path = Some("ggml-small-q5_1.bin".into());
//! cfg.language = Some("es".into());
//! let (session, events) = Session::start(cfg).unwrap();
//! while let Ok(ev) = events.recv() { if let Event::Final(s) = ev { println!("{}", s.text); } }
//! let transcript = session.stop();
//! ```
pub mod capture;
pub mod dsp;
pub mod engine;
pub mod naive;
pub mod procstats;
pub mod segmenter;
pub mod session;
pub mod wavio;
pub mod wer;

pub use capture::{list_devices, DeviceInfo, DeviceKind, DeviceSel};
pub use engine::{Engine, EngineConfig, EngineInfo};
pub use segmenter::{EndReason, SegmenterConfig};
pub use session::{Event, Segment, Session, SessionConfig, SourceConfig, Stats, Transcript};
