use hugin_plugin_api::Demodulator;
use hugin_types::ParamValue;

/// What the controller tells a running channel.
pub(crate) enum ChannelCtl {
    /// New channel frequency, absolute Hz.
    Freq(f64),
    /// Another demodulator. What is heard starts afresh.
    Demod {
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
    },
    /// A changed setting of the running demodulator, with the value the
    /// controller's copy accepted. What is heard carries on.
    Param { id: String, value: ParamValue },
}
