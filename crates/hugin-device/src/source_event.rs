/// Something a streaming receiver reports besides samples.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceEvent {
    /// A finite source (file, bounded simulation) has delivered everything.
    EndOfStream,
    /// The device failed or was unplugged; no more samples will come.
    DeviceGone(String),
}
