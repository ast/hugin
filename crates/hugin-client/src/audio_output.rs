use crate::audio_sink::Shared;
use crate::{AudioDecoder, AudioSink, JitterBuffer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Playback through the default sound card. Audio plays for as long as this
/// is alive; it must stay on the thread that opened it.
pub struct AudioOutput {
    _stream: cpal::Stream,
    sink: AudioSink,
}

impl AudioOutput {
    /// Opens the default output device at 48 kHz.
    pub fn open() -> Result<AudioOutput, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| "there is no audio output device".to_string())?;

        // Float samples at the engine's rate; stereo if there is a choice.
        let rate = AudioDecoder::SAMPLE_RATE;
        let config = device
            .supported_output_configs()
            .map_err(|err| format!("could not query the audio device: {err}"))?
            .filter(|range| {
                range.sample_format() == cpal::SampleFormat::F32
                    && range.min_sample_rate() <= rate
                    && rate <= range.max_sample_rate()
            })
            .min_by_key(|range| (range.channels() as i32 - 2).abs())
            .ok_or_else(|| "the audio device does not play 48 kHz float audio".to_string())?
            .with_sample_rate(rate)
            .config();
        let channels = config.channels as usize;

        let shared = Arc::new(Shared {
            buffer: Mutex::new(JitterBuffer::new(rate)),
            volume: AtomicU32::new(1.0f32.to_bits()),
            callbacks: AtomicU64::new(0),
        });
        let for_callback = Arc::clone(&shared);
        let mut mono = [0.0f32; 1024];

        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    for_callback.callbacks.fetch_add(1, Ordering::Relaxed);
                    let volume = f32::from_bits(for_callback.volume.load(Ordering::Relaxed));
                    for frames in data.chunks_mut(mono.len() * channels) {
                        let count = frames.len() / channels;
                        for_callback.buffer.lock().unwrap().pop(&mut mono[..count]);
                        for (frame, &sample) in frames.chunks_mut(channels).zip(&mono[..count]) {
                            frame.fill(sample * volume);
                        }
                    }
                },
                |err| eprintln!("audio output error: {err}"),
                None,
            )
            .map_err(|err| format!("could not open the audio device: {err}"))?;
        stream
            .play()
            .map_err(|err| format!("could not start audio playback: {err}"))?;

        Ok(AudioOutput {
            _stream: stream,
            sink: AudioSink { shared },
        })
    }

    pub fn sink(&self) -> AudioSink {
        self.sink.clone()
    }
}
