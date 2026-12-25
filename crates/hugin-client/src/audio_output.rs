use crate::audio_sink::Shared;
use crate::sample_ring::SampleRing;
use crate::{AudioDecoder, AudioSink, JitterBuffer};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Share of the way to a new volume covered with each sample: most of it
/// in 5 ms.
const VOLUME_SLEW: f32 = 0.01;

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
            // A second of audio: far more than waits there unless the
            // callback has stopped.
            ring: SampleRing::new(rate as usize),
            pushing: Mutex::new(()),
            volume: AtomicU32::new(1.0f32.to_bits()),
            cushion_ms: AtomicU32::new(0),
            callbacks: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            overflows: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            error: Mutex::new(None),
        });
        let for_callback = Arc::clone(&shared);
        let for_errors = Arc::clone(&shared);
        // The callback's own: nothing here is shared, so nothing is locked.
        let mut jitter = JitterBuffer::new(rate);
        for_callback
            .cushion_ms
            .store(jitter.target_ms(), Ordering::Relaxed);
        let mut mono = [0.0f32; 1024];
        let mut gain = 1.0f32;

        let stream = device
            .build_output_stream(
                config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    for_callback.callbacks.fetch_add(1, Ordering::Relaxed);
                    let cushion_ms = for_callback.cushion_ms.load(Ordering::Relaxed);
                    if cushion_ms != jitter.target_ms() {
                        jitter.set_target_ms(cushion_ms);
                    }
                    // What has arrived since the last time.
                    loop {
                        let count = for_callback.ring.pop(&mut mono);
                        if count == 0 {
                            break;
                        }
                        jitter.push(&mono[..count]);
                    }
                    let volume = f32::from_bits(for_callback.volume.load(Ordering::Relaxed));
                    for frames in data.chunks_mut(mono.len() * channels) {
                        let count = frames.len() / channels;
                        jitter.pop(&mut mono[..count]);
                        for (frame, &sample) in frames.chunks_mut(channels).zip(&mono[..count]) {
                            // The volume is approached over a few
                            // milliseconds, so that moving it does not
                            // crackle.
                            gain += (volume - gain) * VOLUME_SLEW;
                            frame.fill(sample * gain);
                        }
                    }
                    for_callback
                        .underruns
                        .store(jitter.underruns(), Ordering::Relaxed);
                    for_callback
                        .overflows
                        .store(jitter.overflows(), Ordering::Relaxed);
                },
                move |err| {
                    eprintln!("audio output error: {err}");
                    *for_errors
                        .error
                        .lock()
                        .unwrap_or_else(|err| err.into_inner()) = Some(err.to_string());
                },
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
