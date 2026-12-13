use crate::context::Context;
use crate::json;
use hugin_proto::{Command, WindowKind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Changes how an engine computes the wideband spectrum: the FFT \
length (a power of two; frequency resolution is the sample rate divided by it), the window, and \
the rows per second. What is left out stays as it is. Answers with the settings as they then are.";

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    Hann,
    Hamming,
    BlackmanHarris,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    pub fft_size: Option<u32>,
    pub window: Option<Window>,
    pub rows_per_s: Option<f32>,
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let (state, _) = link.state().await?;
    let mut config = state.spectrum;
    if let Some(fft_size) = args.fft_size {
        config.fft_size = fft_size;
    }
    if let Some(window) = args.window {
        config.window = match window {
            Window::Hann => WindowKind::Hann,
            Window::Hamming => WindowKind::Hamming,
            Window::BlackmanHarris => WindowKind::BlackmanHarris,
        };
    }
    if let Some(rows_per_s) = args.rows_per_s {
        config.rows_per_s = rows_per_s;
    }
    if config != state.spectrum {
        link.command(Command::SetSpectrum(config)).await?;
    }
    let (state, _) = link.state().await?;
    Ok(json!({ "engine": name, "spectrum": json::spectrum_config(&state.spectrum) }))
}
