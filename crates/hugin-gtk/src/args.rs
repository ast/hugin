//! The command line.

use clap::{Parser, ValueEnum};
use hugin_client::EngineRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Codec {
    /// Uncompressed; for an engine on the same machine or network.
    Pcm,
    /// Compressed to 32 kbit/s; for an engine reached over the internet.
    Opus,
}

#[derive(Debug, Clone, Parser)]
#[command(version, about = "Hugin SDR client")]
pub struct Args {
    /// Engine to connect to: unix:PATH, quic:HOST:PORT, or the name an
    /// engine announces itself under on the local network (as listed by
    /// `hugin-ctl engines`). Defaults to the per-user Unix socket.
    #[arg(long, short, value_name = "ENGINE")]
    pub connect: Option<EngineRef>,

    /// Run as a second program beside the first, called NAME: scripts
    /// reach it as se.hugin.Gtk.NAME. Without this, starting again brings
    /// up the window that is already there.
    #[arg(long, value_name = "NAME")]
    pub instance: Option<String>,

    /// Print every action with the keys bound to it, and exit. Actions
    /// are what keys.toml binds and what scripts call.
    #[arg(long)]
    pub list_actions: bool,

    /// Frequency to centre the display on at start, in Hz. Defaults to the
    /// receiver's centre frequency.
    #[arg(long, value_name = "HZ")]
    pub center: Option<f64>,

    /// Width of the display at start, in Hz. Defaults to the receiver's
    /// whole bandwidth.
    #[arg(long, value_name = "HZ")]
    pub span: Option<f64>,

    /// Frequency to tune the channel to at start, in Hz.
    #[arg(long, value_name = "HZ")]
    pub tune: Option<f64>,

    /// Demodulator to select at start: am, usb, lsb or cw.
    #[arg(long, value_name = "MODE")]
    pub mode: Option<String>,

    /// Level at the top of the spectrum plot, in dBFS. Defaults to the
    /// saved setting.
    #[arg(long = "ref", value_name = "DBFS", allow_negative_numbers = true)]
    pub reference: Option<f32>,

    /// Height of the spectrum plot in dB. Defaults to the saved setting.
    #[arg(long, value_name = "DB")]
    pub range: Option<f32>,

    /// Volume at start, from 0 to 1.
    #[arg(long, default_value_t = 0.5)]
    pub volume: f64,

    /// Do not open the sound card.
    #[arg(long)]
    pub no_audio: bool,

    /// Fetch nothing from the internet: no broadcast schedules and no
    /// space weather, whatever the settings say.
    #[arg(long)]
    pub offline: bool,

    /// Audio coding. Defaults to pcm over a Unix socket and opus over QUIC.
    #[arg(long, value_enum)]
    pub codec: Option<Codec>,
}
