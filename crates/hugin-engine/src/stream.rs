//! The path of wideband IQ from the receiver to the DSP threads.
//!
//! The receiver backend fills pooled blocks through an `EngineSink`, which
//! stamps each one as an `IqFrame` and hands it to the `FanOut`. Every
//! consumer (spectrum, recorder, each channel) holds a `Tap`: a bounded queue
//! of reference-counted frames. Samples are copied once, into the pool, and
//! never again.

mod engine_sink;
mod fan_out;
mod flow_mode;
mod frame_flags;
mod iq_frame;
mod source_state;
mod tap;

pub use engine_sink::EngineSink;
pub use fan_out::FanOut;
pub use flow_mode::FlowMode;
pub use frame_flags::FrameFlags;
pub use iq_frame::IqFrame;
pub use source_state::SourceState;
pub use tap::Tap;
