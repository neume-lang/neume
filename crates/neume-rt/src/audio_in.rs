//! Real-time audio input via `cpal`, with a lock-free ring buffer
//! drained by a loop recorder.
//!
//! Architecture:
//!
//! ```text
//!  audio input thread (cpal):
//!     input buffer ─▶ AudioInput::push  ──┐
//!                                          │ ring buffer
//!                                          ▼
//!                                LoopRecorder::drain  ─▶ Vec<f32>
//!                                          │
//!                                          ▼
//!                                ClipSource (finalised)
//! ```
//!
//! Both halves are real-time-safe (no locking, no allocation per
//! sample). The recorder may run on the audio thread (drained
//! synchronously each block) or on a control thread that polls at
//! some interval, the ring buffer handles either consumer.
//!
//! The input callback pushes whole interleaved frames atomically: a
//! frame is written only when the entire frame fits in the ring, so a
//! full ring drops complete newest frames and the interleaved channel
//! phase never slips. Dropped frames are counted in an overflow
//! counter ([`AudioInput::dropped_frames`]) so callers can surface
//! take truncation instead of losing it silently. The frame clock
//! advances for every complete frame delivered by the callback, including
//! frames dropped by a full ring. [`LoopRecorder::start`]
//! drains any pre-arm audio still in the ring before arming so stale
//! samples buffered since the previous stop do not leak into the take.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, Sample, SampleFormat, Stream, StreamConfig};
use ringbuf::traits::{Consumer, Observer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::{
    AsyncBridgeProducer, AudioChannelMapError, AudioDirection, AudioSampleFormat,
    CallbackLatencyMeter, CallbackLatencySnapshot, CallbackLatencyTelemetry,
    HardwareInputChannelMap, PreparedAudioEndpoint,
};
use neume_engine::clip_player::{ClipError, ClipSource};

/// Errors raised by audio input setup.
#[derive(Debug, thiserror::Error)]
pub enum AudioInError {
    /// No default input device was available.
    #[error("no default input device")]
    NoDevice,
    /// The device offered no supported config.
    #[error("no supported input config: {0}")]
    NoConfig(String),
    /// cpal build / play error.
    #[error("cpal: {0}")]
    Cpal(String),
    /// Clip-source construction failed during recorder finalise.
    #[error(transparent)]
    Clip(#[from] ClipError),
    /// An explicit physical input map does not match the negotiated endpoint.
    #[error(transparent)]
    ChannelMap(#[from] AudioChannelMapError),
    /// A recorder selected channels outside its mapped logical input block.
    #[error("input channel range {first}..{end} is outside 0..{channels}")]
    InvalidChannelSelection {
        /// First selected logical channel.
        first: u16,
        /// Exclusive selected end.
        end: u16,
        /// Available logical channel count.
        channels: u16,
    },
    /// A push-fed recorder received a partial interleaved frame.
    #[error("input block has {samples} samples, which is not aligned to {channels} channels")]
    MisalignedInputBlock {
        /// Supplied interleaved sample count.
        samples: usize,
        /// Required source channel count.
        channels: u16,
    },
}

/// Latest normalized levels of the physical input channels, before audio mapping.
#[derive(Clone)]
pub struct AudioInputLevels(Arc<[AtomicU64]>);

impl AudioInputLevels {
    fn new(channels: u16) -> Self {
        Self((0..channels).map(|_| AtomicU64::new(0)).collect())
    }

    /// Read a one-based channel and its capture revision, if a valid block arrived.
    #[must_use]
    pub fn latest(&self, channel: u16) -> Option<(f32, u32)> {
        let packed = self
            .0
            .get(usize::from(channel.checked_sub(1)?))?
            .load(Ordering::Acquire);
        let revision = (packed >> 32) as u32;
        let sample = f32::from_bits(packed as u32);
        (revision != 0 && sample.is_finite()).then_some((sample, revision))
    }

    fn observe<T: Copy>(&self, samples: &[T], frame_clock: usize, convert: impl Fn(T) -> f32) {
        let channels = self.0.len();
        let frames = samples.len() / channels;
        let averaged = frames.min(32);
        if averaged == 0 {
            return;
        }
        let tail = &samples[(frames - averaged) * channels..frames * channels];
        let revision = (frame_clock % (u32::MAX as usize) + 1) as u64;
        for (channel, level) in self.0.iter().enumerate() {
            let sum = tail[channel..]
                .iter()
                .step_by(channels)
                .map(|&s| convert(s))
                .sum::<f32>();
            let sample = sum / averaged as f32;
            level.store(
                (revision << 32) | u64::from(sample.to_bits()),
                Ordering::Release,
            );
        }
    }
}

/// Open audio input stream + write side of the ring buffer.
pub struct AudioInput {
    stream: Stream,
    hardware_channels: u16,
    channels: u16,
    sample_rate: u32,
    /// Total frames the callback has consumed since open. Read by
    /// the recorder for tempo / loop-grid math.
    frame_clock: Arc<AtomicUsize>,
    /// Whole frames dropped because the ring was full when they
    /// arrived. Read by callers to detect take truncation.
    dropped_frames: Arc<AtomicUsize>,
    /// Actual callback-buffer and backend capture latency.
    latency_telemetry: CallbackLatencyTelemetry,
    /// Latched by the input error callback when the stream can no longer be
    /// trusted. The control side observes this together with the output latch
    /// and prepares one duplex recovery transaction.
    stream_failed: Arc<AtomicBool>,
    levels: AudioInputLevels,
    started: bool,
}

impl AudioInput {
    /// Share the latest physical levels with a live control consumer.
    #[must_use]
    pub fn levels(&self) -> AudioInputLevels {
        self.levels.clone()
    }

    /// Open the default input device. The callback pushes whole
    /// interleaved frames into the shared ring buffer; if the ring is
    /// full the newest frames are dropped in whole so the input never
    /// blocks and the channel phase is preserved.
    ///
    /// Returns the input handle plus the consumer end of the ring;
    /// pass the consumer to [`LoopRecorder::new`].
    pub fn open(buffer_frames: usize) -> Result<(Self, RingConsumer), AudioInError> {
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or(AudioInError::NoDevice)?;
        let supported = device
            .default_input_config()
            .map_err(|e| AudioInError::NoConfig(e.to_string()))?;
        let format = supported.sample_format();
        let config = supported.config();

        let (mut input, consumer) = Self::build_on_device(&device, &config, format, buffer_frames)?;
        input.start()?;
        Ok((input, consumer))
    }

    /// Build an input stream from a negotiated endpoint without playing it.
    ///
    /// Persistent identity and every selected configuration field are checked
    /// immediately before construction. A caller can therefore prepare input
    /// and output as one unit, discard both on any error, and only then start
    /// transport-facing callbacks.
    pub fn prepare_from_plan(
        endpoint: &PreparedAudioEndpoint,
        buffer_frames: usize,
    ) -> Result<(Self, RingConsumer), AudioInError> {
        if endpoint.direction != AudioDirection::Input {
            return Err(AudioInError::NoConfig(
                "prepared endpoint is not an input".to_owned(),
            ));
        }
        let device = find_prepared_device(endpoint)?;
        let (config, format) = prepared_input_config(&device, endpoint)?;
        Self::build_on_device(&device, &config, format, buffer_frames)
    }

    /// Build an explicitly mapped input stream without playing it.
    ///
    /// The CPAL callback copies the declared physical channels into the map's
    /// logical order, applies polarity, and writes whole logical frames to the
    /// existing bounded ring. Unmapped logical channels are silent. The map is
    /// rejected before stream construction when its hardware width differs
    /// from the negotiated endpoint.
    pub fn prepare_mapped_from_plan(
        endpoint: &PreparedAudioEndpoint,
        buffer_frames: usize,
        channel_map: HardwareInputChannelMap,
    ) -> Result<(Self, RingConsumer), AudioInError> {
        if endpoint.direction != AudioDirection::Input {
            return Err(AudioInError::NoConfig(
                "prepared endpoint is not an input".to_owned(),
            ));
        }
        if channel_map.hardware_channels() != endpoint.channels {
            return Err(AudioChannelMapError::HardwareChannelCountMismatch {
                expected: endpoint.channels,
                actual: channel_map.hardware_channels(),
            }
            .into());
        }
        let device = find_prepared_device(endpoint)?;
        let (config, format) = prepared_input_config(&device, endpoint)?;
        Self::build_on_device_with_map(&device, &config, format, buffer_frames, Some(channel_map))
    }

    /// Build an input stream whose mapped logical frames feed a bounded
    /// independent-clock bridge instead of the recorder ring.
    pub fn prepare_clock_bridged_from_plan(
        endpoint: &PreparedAudioEndpoint,
        channel_map: Option<HardwareInputChannelMap>,
        producer: AsyncBridgeProducer,
    ) -> Result<Self, AudioInError> {
        if endpoint.direction != AudioDirection::Input {
            return Err(AudioInError::NoConfig(
                "prepared endpoint is not an input".to_owned(),
            ));
        }
        if let Some(map) = &channel_map
            && map.hardware_channels() != endpoint.channels
        {
            return Err(AudioChannelMapError::HardwareChannelCountMismatch {
                expected: endpoint.channels,
                actual: map.hardware_channels(),
            }
            .into());
        }
        let logical_channels = channel_map
            .as_ref()
            .map_or(endpoint.channels, HardwareInputChannelMap::logical_channels);
        if producer.channels() != logical_channels {
            return Err(AudioInError::NoConfig(format!(
                "input bridge has {} logical channels, expected {logical_channels}",
                producer.channels()
            )));
        }
        let device = find_prepared_device(endpoint)?;
        let (config, format) = prepared_input_config(&device, endpoint)?;
        Self::build_on_device_with_bridge(&device, &config, format, channel_map, producer)
    }

    fn build_on_device(
        device: &cpal::Device,
        config: &StreamConfig,
        format: SampleFormat,
        buffer_frames: usize,
    ) -> Result<(Self, RingConsumer), AudioInError> {
        Self::build_on_device_with_map(device, config, format, buffer_frames, None)
    }

    fn build_on_device_with_map(
        device: &cpal::Device,
        config: &StreamConfig,
        format: SampleFormat,
        buffer_frames: usize,
        channel_map: Option<HardwareInputChannelMap>,
    ) -> Result<(Self, RingConsumer), AudioInError> {
        let sample_rate = config.sample_rate;
        let hardware_channels = config.channels;
        let channels = channel_map
            .as_ref()
            .map_or(hardware_channels, HardwareInputChannelMap::logical_channels);

        let hardware_channels_usize = usize::from(hardware_channels);
        let logical_channels_usize = usize::from(channels);
        let ring = HeapRb::<f32>::new(buffer_frames * logical_channels_usize * 4);
        let (mut prod, cons) = ring.split();
        let frame_clock = Arc::new(AtomicUsize::new(0));
        let frame_clock_cb = frame_clock.clone();
        let dropped_frames = Arc::new(AtomicUsize::new(0));
        let dropped_frames_cb = dropped_frames.clone();
        let latency_telemetry = CallbackLatencyTelemetry::default();
        let latency_telemetry_cb = latency_telemetry.clone();
        let stream_failed = Arc::new(AtomicBool::new(false));
        let stream_failed_cb = stream_failed.clone();
        let callback_epoch = Instant::now();
        let requested_buffer_frames = match config.buffer_size {
            BufferSize::Fixed(frames) => Some(frames),
            BufferSize::Default => None,
        };
        let mut latency_meter = CallbackLatencyMeter::with_telemetry(
            sample_rate,
            requested_buffer_frames,
            latency_telemetry_cb,
        )
        .map_err(|error| AudioInError::NoConfig(error.to_string()))?;
        let err_fn = move |err| note_input_stream_error(&err, &stream_failed_cb);

        let levels = AudioInputLevels::new(hardware_channels);
        let callback_levels = levels.clone();
        let stream = match format {
            SampleFormat::F32 => device
                .build_input_stream(
                    config,
                    move |buf: &[f32], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            |sample| sample,
                        );
                        if let Some(map) = &channel_map {
                            push_mapped_block(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                map,
                            );
                        } else {
                            push_block(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                hardware_channels_usize,
                            );
                        }
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AudioInError::Cpal(e.to_string()))?,
            SampleFormat::I16 => device
                .build_input_stream(
                    config,
                    move |buf: &[i16], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            Sample::to_sample,
                        );
                        if let Some(map) = &channel_map {
                            push_mapped_block_from::<i16>(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                map,
                            );
                        } else {
                            push_block_from::<i16>(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                hardware_channels_usize,
                            );
                        }
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AudioInError::Cpal(e.to_string()))?,
            SampleFormat::U16 => device
                .build_input_stream(
                    config,
                    move |buf: &[u16], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            Sample::to_sample,
                        );
                        if let Some(map) = &channel_map {
                            push_mapped_block_from::<u16>(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                map,
                            );
                        } else {
                            push_block_from::<u16>(
                                &mut prod,
                                buf,
                                &frame_clock_cb,
                                &dropped_frames_cb,
                                hardware_channels_usize,
                            );
                        }
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|e| AudioInError::Cpal(e.to_string()))?,
            other => return Err(AudioInError::NoConfig(format!("unsupported {other:?}"))),
        };
        Ok((
            Self {
                stream,
                hardware_channels,
                channels,
                sample_rate,
                frame_clock,
                dropped_frames,
                latency_telemetry,
                stream_failed,
                levels,
                started: false,
            },
            RingConsumer {
                inner: cons,
                channels,
            },
        ))
    }

    fn build_on_device_with_bridge(
        device: &cpal::Device,
        config: &StreamConfig,
        format: SampleFormat,
        channel_map: Option<HardwareInputChannelMap>,
        mut producer: AsyncBridgeProducer,
    ) -> Result<Self, AudioInError> {
        let sample_rate = config.sample_rate;
        let hardware_channels = config.channels;
        let channels = channel_map
            .as_ref()
            .map_or(hardware_channels, HardwareInputChannelMap::logical_channels);
        let hardware_channels_usize = usize::from(hardware_channels);
        let logical_channels_usize = usize::from(channels);
        let mut logical_frame = vec![0.0; logical_channels_usize];
        let frame_clock = Arc::new(AtomicUsize::new(0));
        let frame_clock_cb = frame_clock.clone();
        let dropped_frames = Arc::new(AtomicUsize::new(0));
        let dropped_frames_cb = dropped_frames.clone();
        let latency_telemetry = CallbackLatencyTelemetry::default();
        let latency_telemetry_cb = latency_telemetry.clone();
        let stream_failed = Arc::new(AtomicBool::new(false));
        let stream_failed_cb = stream_failed.clone();
        let callback_epoch = Instant::now();
        let requested_buffer_frames = match config.buffer_size {
            BufferSize::Fixed(frames) => Some(frames),
            BufferSize::Default => None,
        };
        let mut latency_meter = CallbackLatencyMeter::with_telemetry(
            sample_rate,
            requested_buffer_frames,
            latency_telemetry_cb,
        )
        .map_err(|error| AudioInError::NoConfig(error.to_string()))?;
        let err_fn = move |err| note_input_stream_error(&err, &stream_failed_cb);

        let levels = AudioInputLevels::new(hardware_channels);
        let callback_levels = levels.clone();
        let stream = match format {
            SampleFormat::F32 => device
                .build_input_stream(
                    config,
                    move |buf: &[f32], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            |sample| sample,
                        );
                        push_bridge_frames(
                            &mut producer,
                            buf,
                            &frame_clock_cb,
                            &dropped_frames_cb,
                            hardware_channels_usize,
                            channel_map.as_ref(),
                            &mut logical_frame,
                            |sample| sample,
                        );
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|error| AudioInError::Cpal(error.to_string()))?,
            SampleFormat::I16 => device
                .build_input_stream(
                    config,
                    move |buf: &[i16], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            Sample::to_sample,
                        );
                        push_bridge_frames(
                            &mut producer,
                            buf,
                            &frame_clock_cb,
                            &dropped_frames_cb,
                            hardware_channels_usize,
                            channel_map.as_ref(),
                            &mut logical_frame,
                            Sample::to_sample,
                        );
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|error| AudioInError::Cpal(error.to_string()))?,
            SampleFormat::U16 => device
                .build_input_stream(
                    config,
                    move |buf: &[u16], info| {
                        callback_levels.observe(
                            buf,
                            frame_clock_cb.load(Ordering::Relaxed),
                            Sample::to_sample,
                        );
                        push_bridge_frames(
                            &mut producer,
                            buf,
                            &frame_clock_cb,
                            &dropped_frames_cb,
                            hardware_channels_usize,
                            channel_map.as_ref(),
                            &mut logical_frame,
                            Sample::to_sample,
                        );
                        let callback_ns =
                            u64::try_from(callback_epoch.elapsed().as_nanos()).unwrap_or(u64::MAX);
                        let frames =
                            u32::try_from(buf.len() / hardware_channels_usize).unwrap_or(u32::MAX);
                        let _ = latency_meter.observe_cpal_input(callback_ns, frames, info);
                    },
                    err_fn,
                    None,
                )
                .map_err(|error| AudioInError::Cpal(error.to_string()))?,
            other => return Err(AudioInError::NoConfig(format!("unsupported {other:?}"))),
        };
        Ok(Self {
            stream,
            hardware_channels,
            channels,
            sample_rate,
            frame_clock,
            dropped_frames,
            latency_telemetry,
            stream_failed,
            levels,
            started: false,
        })
    }

    /// Start a successfully prepared input stream.
    pub fn start(&mut self) -> Result<(), AudioInError> {
        if !self.started {
            self.stream
                .play()
                .map_err(|error| AudioInError::Cpal(error.to_string()))?;
            self.started = true;
        }
        Ok(())
    }

    /// Pause a started input while retaining the prepared stream and ring.
    pub fn pause(&mut self) -> Result<(), AudioInError> {
        if self.started {
            self.stream
                .pause()
                .map_err(|error| AudioInError::Cpal(error.to_string()))?;
            self.started = false;
        }
        Ok(())
    }

    /// Input channel count.
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Negotiated physical input channel count before explicit mapping.
    #[must_use]
    pub fn hardware_channels(&self) -> u16 {
        self.hardware_channels
    }

    /// Input sample rate.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Frames consumed by the input callback since open.
    #[must_use]
    pub fn frame_clock(&self) -> usize {
        self.frame_clock.load(Ordering::Relaxed)
    }

    /// Whole frames dropped since open because the ring was full when
    /// they arrived. A non-zero value means a take was truncated.
    #[must_use]
    pub fn dropped_frames(&self) -> usize {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// Lock-free callback and backend capture latency telemetry.
    #[must_use]
    pub fn latency_telemetry(&self) -> CallbackLatencyTelemetry {
        self.latency_telemetry.clone()
    }

    /// Latest callback and backend capture latency measurement.
    #[must_use]
    pub fn latency_snapshot(&self) -> CallbackLatencySnapshot {
        self.latency_telemetry.snapshot()
    }

    /// `true` once the input error callback reports a terminal stream fault.
    #[must_use]
    pub fn stream_failed(&self) -> bool {
        self.stream_failed.load(Ordering::SeqCst)
    }

    /// Shared input-fault latch for control-side recovery observation.
    #[must_use]
    pub fn stream_failed_flag(&self) -> Arc<AtomicBool> {
        self.stream_failed.clone()
    }
}

fn note_input_stream_error(err: &cpal::StreamError, stream_failed: &AtomicBool) {
    if !matches!(err, cpal::StreamError::BufferUnderrun) {
        stream_failed.store(true, Ordering::SeqCst);
    }
}

fn find_prepared_device(endpoint: &PreparedAudioEndpoint) -> Result<cpal::Device, AudioInError> {
    let host_id = cpal::available_hosts()
        .into_iter()
        .find(|host_id| host_id.to_string() == endpoint.device.backend)
        .ok_or(AudioInError::NoDevice)?;
    let host =
        cpal::host_from_id(host_id).map_err(|error| AudioInError::Cpal(error.to_string()))?;
    host.input_devices()
        .map_err(|error| AudioInError::Cpal(error.to_string()))?
        .find(|device| {
            device
                .id()
                .is_ok_and(|id| id.to_string() == endpoint.device.backend_device_id)
        })
        .ok_or(AudioInError::NoDevice)
}

fn prepared_input_config(
    device: &cpal::Device,
    endpoint: &PreparedAudioEndpoint,
) -> Result<(StreamConfig, SampleFormat), AudioInError> {
    let format = cpal_format(endpoint.sample_format);
    let supported = device
        .supported_input_configs()
        .map_err(|error| AudioInError::NoConfig(error.to_string()))?
        .any(|range| {
            range.channels() == endpoint.channels
                && range.sample_format() == format
                && (range.min_sample_rate()..=range.max_sample_rate())
                    .contains(&endpoint.sample_rate_hz)
                && endpoint
                    .buffer_frames
                    .is_none_or(|frames| match range.buffer_size() {
                        cpal::SupportedBufferSize::Range { min, max } => {
                            (*min..=*max).contains(&frames)
                        }
                        cpal::SupportedBufferSize::Unknown => false,
                    })
        });
    if !supported {
        return Err(AudioInError::NoConfig(
            "prepared input configuration drifted".to_owned(),
        ));
    }
    Ok((
        StreamConfig {
            channels: endpoint.channels,
            sample_rate: endpoint.sample_rate_hz,
            buffer_size: endpoint
                .buffer_frames
                .map_or(BufferSize::Default, BufferSize::Fixed),
        },
        format,
    ))
}

fn cpal_format(format: AudioSampleFormat) -> SampleFormat {
    match format {
        AudioSampleFormat::F32 => SampleFormat::F32,
        AudioSampleFormat::I16 => SampleFormat::I16,
        AudioSampleFormat::U16 => SampleFormat::U16,
    }
}

impl Drop for AudioInput {
    fn drop(&mut self) {
        let _ = self.stream.pause();
    }
}

fn push_block(
    prod: &mut HeapProd<f32>,
    buf: &[f32],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    channels: usize,
) {
    if channels == 0 {
        return;
    }
    let callback_frames = buf.len() / channels;
    let mut dropped_frames = 0usize;
    for frame in buf.chunks_exact(channels) {
        if prod.vacant_len() >= channels {
            for &s in frame {
                let _ = prod.try_push(s);
            }
        } else {
            dropped_frames += 1;
        }
    }
    if callback_frames > 0 {
        clock.fetch_add(callback_frames, Ordering::Relaxed);
    }
    if dropped_frames > 0 {
        dropped.fetch_add(dropped_frames, Ordering::Relaxed);
    }
}

fn push_block_from<T: Sample + cpal::FromSample<f32>>(
    prod: &mut HeapProd<f32>,
    buf: &[T],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    channels: usize,
) where
    f32: cpal::FromSample<T>,
{
    if channels == 0 {
        return;
    }
    let callback_frames = buf.len() / channels;
    let mut dropped_frames = 0usize;
    for frame in buf.chunks_exact(channels) {
        if prod.vacant_len() >= channels {
            for &s in frame {
                let f: f32 = s.to_sample();
                let _ = prod.try_push(f);
            }
        } else {
            dropped_frames += 1;
        }
    }
    if callback_frames > 0 {
        clock.fetch_add(callback_frames, Ordering::Relaxed);
    }
    if dropped_frames > 0 {
        dropped.fetch_add(dropped_frames, Ordering::Relaxed);
    }
}

fn push_mapped_block(
    prod: &mut HeapProd<f32>,
    buf: &[f32],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    map: &HardwareInputChannelMap,
) {
    push_mapped_frames(prod, buf, clock, dropped, map, |sample| sample);
}

fn push_mapped_block_from<T>(
    prod: &mut HeapProd<f32>,
    buf: &[T],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    map: &HardwareInputChannelMap,
) where
    T: Sample + cpal::FromSample<f32>,
    f32: cpal::FromSample<T>,
{
    push_mapped_frames(prod, buf, clock, dropped, map, Sample::to_sample);
}

fn push_mapped_frames<T, F>(
    prod: &mut HeapProd<f32>,
    buf: &[T],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    map: &HardwareInputChannelMap,
    convert: F,
) where
    T: Copy,
    F: Fn(T) -> f32,
{
    let hardware_channels = usize::from(map.hardware_channels());
    let logical_channels = usize::from(map.logical_channels());
    let callback_frames = buf.len() / hardware_channels;
    let mut dropped_frames = 0usize;
    for frame in buf.chunks_exact(hardware_channels) {
        if prod.vacant_len() < logical_channels {
            dropped_frames += 1;
            continue;
        }
        let mut routes = map.routes().iter().peekable();
        for logical_channel in 0..map.logical_channels() {
            let sample = match routes.peek().copied() {
                Some(route) if route.logical_channel == logical_channel => {
                    let route = routes.next().expect("peeked input route exists");
                    route
                        .polarity
                        .apply(convert(frame[usize::from(route.hardware_channel)]))
                }
                Some(_) | None => 0.0,
            };
            let _ = prod.try_push(sample);
        }
    }
    if callback_frames > 0 {
        clock.fetch_add(callback_frames, Ordering::Relaxed);
    }
    if dropped_frames > 0 {
        dropped.fetch_add(dropped_frames, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_bridge_frames<T, F>(
    producer: &mut AsyncBridgeProducer,
    buf: &[T],
    clock: &Arc<AtomicUsize>,
    dropped: &Arc<AtomicUsize>,
    hardware_channels: usize,
    map: Option<&HardwareInputChannelMap>,
    logical_frame: &mut [f32],
    convert: F,
) where
    T: Copy,
    F: Fn(T) -> f32,
{
    let mut callback_frames = 0usize;
    let mut dropped_frames = 0usize;
    for frame in buf.chunks_exact(hardware_channels) {
        logical_frame.fill(0.0);
        if let Some(map) = map {
            for route in map.routes() {
                logical_frame[usize::from(route.logical_channel)] = route
                    .polarity
                    .apply(convert(frame[usize::from(route.hardware_channel)]));
            }
        } else {
            for (destination, source) in logical_frame.iter_mut().zip(frame) {
                *destination = convert(*source);
            }
        }
        let result = producer
            .push_interleaved(logical_frame)
            .expect("validated bridge frame is always aligned");
        dropped_frames += result.dropped_frames;
        callback_frames += 1;
    }
    if callback_frames > 0 {
        clock.fetch_add(callback_frames, Ordering::Relaxed);
    }
    if dropped_frames > 0 {
        dropped.fetch_add(dropped_frames, Ordering::Relaxed);
    }
}

/// Consumer end of the audio-input ring buffer.
pub struct RingConsumer {
    inner: HeapCons<f32>,
    channels: u16,
}

impl RingConsumer {
    /// Channel count of the source.
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Drain up to `max` samples into `out`. Returns the number of
    /// samples actually moved.
    pub fn drain_into(&mut self, out: &mut Vec<f32>, max: usize) -> usize {
        let mut moved = 0;
        while moved < max {
            match self.inner.try_pop() {
                Some(s) => {
                    out.push(s);
                    moved += 1;
                }
                None => break,
            }
        }
        moved
    }

    /// Sample-count currently available to read.
    #[must_use]
    pub fn occupied(&self) -> usize {
        self.inner.occupied_len()
    }

    /// Discard everything currently buffered in the ring. Returns the
    /// number of samples dropped.
    pub fn clear(&mut self) -> usize {
        self.inner.clear()
    }
}

/// Input delivery used by a loop recorder.
enum RecorderInput {
    Ring(RingConsumer),
    Push { channels: u16 },
}

impl RecorderInput {
    const fn channels(&self) -> u16 {
        match self {
            Self::Ring(consumer) => consumer.channels,
            Self::Push { channels } => *channels,
        }
    }
}

/// Loop recorder. Pulls samples from a `RingConsumer` or accepts samples
/// adapted into the output clock domain, accumulates them into an internal
/// Vec, and finalises into a `ClipSource` on `stop`.
pub struct LoopRecorder {
    input: RecorderInput,
    sample_rate: u32,
    samples: Vec<f32>,
    drain_scratch: Vec<f32>,
    selected_first_channel: u16,
    selected_channels: u16,
    recording: AtomicBool,
}

impl LoopRecorder {
    /// Construct a recorder bound to the given consumer and
    /// source sample rate.
    #[must_use]
    pub fn new(consumer: RingConsumer, sample_rate: u32) -> Self {
        let channels = consumer.channels;
        Self {
            input: RecorderInput::Ring(consumer),
            sample_rate,
            samples: Vec::new(),
            drain_scratch: Vec::new(),
            selected_first_channel: 0,
            selected_channels: channels,
            recording: AtomicBool::new(false),
        }
    }

    /// Construct a recorder fed directly with complete output-domain blocks.
    ///
    /// This is the recorder side of an independent-device clock bridge. The
    /// live owner renders the bounded bridge once per output callback and
    /// passes that block to [`push_interleaved`](Self::push_interleaved).
    pub fn new_push(channels: u16, sample_rate: u32) -> Result<Self, AudioInError> {
        if channels == 0 {
            return Err(AudioInError::InvalidChannelSelection {
                first: 0,
                end: 0,
                channels,
            });
        }
        Ok(Self {
            input: RecorderInput::Push { channels },
            sample_rate,
            samples: Vec::new(),
            drain_scratch: Vec::new(),
            selected_first_channel: 0,
            selected_channels: channels,
            recording: AtomicBool::new(false),
        })
    }

    /// Move an in-progress take from a recorder attached to the prior exact
    /// input stream into this replacement recorder.
    ///
    /// The control side pauses the old input before calling this method. Any
    /// samples already in its ring are drained first, then the accumulated
    /// take, selected named-channel range, and armed state move without
    /// copying. Exact reopen guarantees the same rate and logical width; a
    /// mismatch is rejected rather than truncating or remapping the take.
    pub fn transfer_recording_state_from(
        &mut self,
        previous: &mut Self,
    ) -> Result<(), AudioInError> {
        let previous_channels = previous.input.channels();
        let replacement_channels = self.input.channels();
        if previous.sample_rate != self.sample_rate
            || previous_channels != replacement_channels
            || usize::from(previous.selected_first_channel)
                + usize::from(previous.selected_channels)
                > usize::from(replacement_channels)
        {
            return Err(AudioInError::NoConfig(format!(
                "cannot transfer active recorder from {} Hz/{previous_channels} channels to {} Hz/{replacement_channels} channels",
                previous.sample_rate, self.sample_rate
            )));
        }
        let was_recording = previous.is_recording();
        let _ = previous.pump();
        self.samples = std::mem::take(&mut previous.samples);
        self.drain_scratch.clear();
        self.selected_first_channel = previous.selected_first_channel;
        self.selected_channels = previous.selected_channels;
        self.recording.store(was_recording, Ordering::SeqCst);
        previous.recording.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// `true` if currently recording.
    pub fn is_recording(&self) -> bool {
        self.recording.load(Ordering::SeqCst)
    }

    /// Begin recording. Clears any previously-buffered samples and
    /// drains stale pre-arm audio still sitting in the ring since the
    /// last stop so it does not prepend into the take.
    pub fn start(&mut self) {
        self.selected_first_channel = 0;
        self.selected_channels = self.input.channels();
        self.begin_recording();
    }

    /// Begin recording one contiguous named-bus range from the mapped logical
    /// input block.
    ///
    /// The range is selected at arm time, so one prepared multichannel input
    /// stream can feed different mono or stereo tracks without reopening the
    /// device. Frames remain whole and ordered while unrelated logical input
    /// buses are discarded.
    pub fn start_channel_range(
        &mut self,
        first_channel: u16,
        channels: u16,
    ) -> Result<(), AudioInError> {
        let end = usize::from(first_channel) + usize::from(channels);
        let source_channels = self.input.channels();
        if !(1..=2).contains(&channels) || end > usize::from(source_channels) {
            return Err(AudioInError::InvalidChannelSelection {
                first: first_channel,
                end: u16::try_from(end).unwrap_or(u16::MAX),
                channels: source_channels,
            });
        }
        self.selected_first_channel = first_channel;
        self.selected_channels = channels;
        self.begin_recording();
        Ok(())
    }

    fn begin_recording(&mut self) {
        self.samples.clear();
        self.drain_scratch.clear();
        if let RecorderInput::Ring(consumer) = &mut self.input {
            consumer.clear();
        }
        self.recording.store(true, Ordering::SeqCst);
    }

    /// Drain whatever the input has buffered into the recorder. Call
    /// periodically (each audio block or each UI tick); the recorder
    /// holds the buffer until [`stop`] is called.
    pub fn pump(&mut self) -> usize {
        if !self.is_recording() {
            return 0;
        }
        let RecorderInput::Ring(consumer) = &mut self.input else {
            return 0;
        };
        let available = consumer.occupied();
        if self.selected_first_channel == 0 && self.selected_channels == consumer.channels {
            return consumer.drain_into(&mut self.samples, available);
        }
        self.drain_scratch.clear();
        let moved = consumer.drain_into(&mut self.drain_scratch, available);
        let source_channels = usize::from(consumer.channels);
        let first = usize::from(self.selected_first_channel);
        let end = first + usize::from(self.selected_channels);
        for frame in self.drain_scratch[..moved].chunks_exact(source_channels) {
            self.samples.extend_from_slice(&frame[first..end]);
        }
        moved
    }

    /// Record one complete interleaved output-domain block.
    ///
    /// Ring-fed recorders reject this operation. Push-fed recorders ignore
    /// input while disarmed and otherwise apply the same named channel-range
    /// selection as [`pump`](Self::pump).
    pub fn push_interleaved(&mut self, samples: &[f32]) -> Result<usize, AudioInError> {
        let RecorderInput::Push { channels } = self.input else {
            return Err(AudioInError::NoConfig(
                "cannot push samples into a ring-fed loop recorder".to_owned(),
            ));
        };
        let source_channels = usize::from(channels);
        if !samples.len().is_multiple_of(source_channels) {
            return Err(AudioInError::MisalignedInputBlock {
                samples: samples.len(),
                channels,
            });
        }
        if !self.is_recording() {
            return Ok(0);
        }
        let frames = samples.len() / source_channels;
        if self.selected_first_channel == 0 && self.selected_channels == channels {
            self.samples.extend_from_slice(samples);
            return Ok(frames);
        }
        let first = usize::from(self.selected_first_channel);
        let end = first + usize::from(self.selected_channels);
        for frame in samples.chunks_exact(source_channels) {
            self.samples.extend_from_slice(&frame[first..end]);
        }
        Ok(frames)
    }

    /// Stop recording and finalise into a `ClipSource`. The
    /// recorder's internal buffer is consumed.
    pub fn stop(&mut self) -> Result<ClipSource, AudioInError> {
        self.recording.store(false, Ordering::SeqCst);
        let samples = std::mem::take(&mut self.samples);
        let channels = self.selected_channels;
        let source = ClipSource::new(samples, channels, self.sample_rate)?;
        Ok(source)
    }

    /// Frames currently buffered in the recorder.
    pub fn buffered_frames(&self) -> usize {
        self.samples.len() / usize::from(self.selected_channels.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_ring(channels: u16) -> (HeapProd<f32>, RingConsumer) {
        let ring = HeapRb::<f32>::new(2048);
        let (prod, cons) = ring.split();
        (
            prod,
            RingConsumer {
                inner: cons,
                channels,
            },
        )
    }

    #[test]
    fn physical_levels_keep_channels_and_convert_integer_capture() {
        let levels = AudioInputLevels::new(2);
        assert_eq!(levels.latest(1), None);
        levels.observe(&[8192i16, -16384, 16384, -8192], 0, Sample::to_sample);
        assert_eq!(levels.latest(0), None);
        assert_eq!(levels.latest(1), Some((0.375, 1)));
        assert_eq!(levels.latest(2), Some((-0.375, 1)));
        assert_eq!(levels.latest(3), None);
        levels.observe(&[32768u16, 49152], 2, Sample::to_sample);
        assert_eq!(levels.latest(1), Some((0.0, 3)));
        assert_eq!(levels.latest(2), Some((0.5, 3)));
        levels.observe(&[0.125, f32::NAN], 3, |sample| sample);
        assert_eq!(levels.latest(1), Some((0.125, 4)));
        assert_eq!(levels.latest(2), None);
    }

    #[test]
    fn ring_consumer_drains_what_was_pushed() {
        let (mut prod, mut cons) = fake_ring(1);
        for i in 0..16 {
            let _ = prod.try_push(i as f32);
        }
        assert_eq!(cons.occupied(), 16);
        let mut out = Vec::new();
        let moved = cons.drain_into(&mut out, 100);
        assert_eq!(moved, 16);
        assert_eq!(out.len(), 16);
        assert!((out[3] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn recorder_finalises_into_clip_source() {
        let (mut prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start();
        for i in 0..480 {
            let _ = prod.try_push((i as f32) * 0.001);
        }
        let got = rec.pump();
        assert!(got >= 400);
        let src = rec.stop().unwrap();
        assert_eq!(src.sample_rate(), 48_000);
        assert_eq!(src.channels(), 1);
        assert!(src.frame_count() >= 400);
    }

    #[test]
    fn recorder_pump_no_op_when_stopped() {
        let (_prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        // Not started.
        assert_eq!(rec.pump(), 0);
    }

    #[test]
    fn recorder_clears_on_restart() {
        let (mut prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start();
        for i in 0..10 {
            let _ = prod.try_push(i as f32);
        }
        rec.pump();
        assert_eq!(rec.buffered_frames(), 10);
        rec.start();
        // After a second `start` the buffer is reset.
        assert_eq!(rec.buffered_frames(), 0);
    }

    #[test]
    fn recorder_selects_a_named_logical_bus_range() {
        let (mut prod, cons) = fake_ring(4);
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start_channel_range(1, 2).unwrap();
        for sample in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
            let _ = prod.try_push(sample);
        }

        assert_eq!(rec.pump(), 8);
        assert_eq!(rec.buffered_frames(), 2);
        let source = rec.stop().unwrap();
        assert_eq!(source.channels(), 2);
        assert_eq!(source.samples(), &[2.0, 3.0, 6.0, 7.0]);
    }

    #[test]
    fn recorder_rejects_non_clip_channel_ranges() {
        let (_prod, cons) = fake_ring(4);
        let mut rec = LoopRecorder::new(cons, 48_000);
        assert!(rec.start_channel_range(0, 0).is_err());
        assert!(rec.start_channel_range(0, 3).is_err());
        assert!(rec.start_channel_range(3, 2).is_err());
    }

    #[test]
    fn ring_consumer_reports_channels() {
        let (_prod, cons) = fake_ring(2);
        assert_eq!(cons.channels(), 2);
    }

    #[test]
    fn ring_consumer_drain_respects_max() {
        let (mut prod, mut cons) = fake_ring(1);
        for i in 0..50 {
            let _ = prod.try_push(i as f32);
        }
        let mut out = Vec::new();
        let moved = cons.drain_into(&mut out, 10);
        assert_eq!(moved, 10);
        assert_eq!(out.len(), 10);
        // 40 samples remain in the ring.
        assert_eq!(cons.occupied(), 40);
    }

    #[test]
    fn recorder_pump_returns_zero_when_no_input() {
        let (_prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start();
        assert_eq!(rec.pump(), 0);
        assert_eq!(rec.buffered_frames(), 0);
    }

    #[test]
    fn recorder_pump_multiple_calls_accumulate() {
        let (mut prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start();
        for i in 0..20 {
            let _ = prod.try_push(i as f32);
        }
        rec.pump();
        for i in 20..50 {
            let _ = prod.try_push(i as f32);
        }
        rec.pump();
        assert_eq!(rec.buffered_frames(), 50);
    }

    #[test]
    fn clip_source_from_stop_has_expected_metadata() {
        // 2-channel ring; push 1000 samples = 500 frames.
        let (mut prod, cons) = fake_ring(2);
        let mut rec = LoopRecorder::new(cons, 44_100);
        rec.start();
        for i in 0..1000 {
            let _ = prod.try_push(i as f32);
        }
        rec.pump();
        let src = rec.stop().unwrap();
        assert_eq!(src.sample_rate(), 44_100);
        assert_eq!(src.channels(), 2);
        // 1000 samples / 2 channels = 500 frames.
        assert_eq!(src.frame_count(), 500);
    }

    #[test]
    fn recorder_is_recording_state_machine() {
        let (_prod, cons) = fake_ring(1);
        let mut rec = LoopRecorder::new(cons, 48_000);
        assert!(!rec.is_recording());
        rec.start();
        assert!(rec.is_recording());
        let _ = rec.stop().unwrap();
        assert!(!rec.is_recording());
    }

    #[test]
    fn audio_in_error_variants_construct_and_display() {
        let e = AudioInError::NoDevice;
        assert!(e.to_string().contains("no default input"));
        let e = AudioInError::NoConfig("bad".into());
        assert!(e.to_string().contains("bad"));
        let e = AudioInError::Cpal("oops".into());
        assert!(e.to_string().contains("oops"));
    }

    #[test]
    fn push_block_drops_whole_frames_and_preserves_phase() {
        // Stereo, ring that holds four whole frames plus one stray
        // slot. Pushing six frames must land four whole frames and
        // drop two, never a half frame.
        let channels = 2;
        let ring = HeapRb::<f32>::new(9);
        let (mut prod, cons) = ring.split();
        let clock = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let buf: Vec<f32> = (0..12).map(|i| i as f32).collect();
        push_block(&mut prod, &buf, &clock, &dropped, channels);
        // Occupied length is a whole number of frames: no phase slip.
        assert_eq!(cons.occupied_len() % channels, 0);
        assert_eq!(cons.occupied_len(), 8);
        // The callback clock advances through every delivered frame,
        // including the two frames dropped by the bounded ring.
        assert_eq!(clock.load(Ordering::Relaxed), 6);
        // The two frames that did not fit are counted as dropped.
        assert_eq!(dropped.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn push_block_clock_tracks_device_progress_across_overflow() {
        let channels = 1;
        let ring = HeapRb::<f32>::new(4);
        let (mut prod, _cons) = ring.split();
        let clock = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let buf: Vec<f32> = (0..10).map(|i| i as f32).collect();
        push_block(&mut prod, &buf, &clock, &dropped, channels);
        // Only four frames fit, but the device callback delivered ten.
        assert_eq!(clock.load(Ordering::Relaxed), 10);
        assert_eq!(dropped.load(Ordering::Relaxed), 6);
    }

    #[test]
    fn push_block_from_preserves_frame_integrity() {
        let channels = 2;
        let ring = HeapRb::<f32>::new(9);
        let (mut prod, cons) = ring.split();
        let clock = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let buf: Vec<i16> = (0..12).map(|i| (i * 1000) as i16).collect();
        push_block_from::<i16>(&mut prod, &buf, &clock, &dropped, channels);
        assert_eq!(cons.occupied_len() % channels, 0);
        assert_eq!(clock.load(Ordering::Relaxed), buf.len() / channels);
        assert!(dropped.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn mapped_callback_pushes_logical_frames_in_declared_order() {
        let map = HardwareInputChannelMap::new(
            8,
            3,
            vec![
                crate::HardwareInputChannelRoute {
                    hardware_channel: 5,
                    logical_channel: 0,
                    polarity: crate::AudioChannelPolarity::Normal,
                },
                crate::HardwareInputChannelRoute {
                    hardware_channel: 2,
                    logical_channel: 1,
                    polarity: crate::AudioChannelPolarity::Inverted,
                },
                crate::HardwareInputChannelRoute {
                    hardware_channel: 7,
                    logical_channel: 2,
                    polarity: crate::AudioChannelPolarity::Normal,
                },
            ],
        )
        .unwrap();
        let ring = HeapRb::<f32>::new(12);
        let (mut producer, mut consumer) = ring.split();
        let clock = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        push_mapped_block(
            &mut producer,
            &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            &clock,
            &dropped,
            &map,
        );
        let samples = (0..3)
            .map(|_| consumer.try_pop().unwrap())
            .collect::<Vec<_>>();
        assert!(
            samples
                .iter()
                .zip([5.0, -2.0, 7.0])
                .all(|(actual, expected)| (*actual - expected).abs() < f32::EPSILON)
        );
        assert_eq!(clock.load(Ordering::Relaxed), 1);
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn recorder_start_drains_pre_arm_audio() {
        let (mut prod, cons) = fake_ring(1);
        // Pre-arm audio buffered in the ring since a previous stop.
        for i in 0..10 {
            let _ = prod.try_push(i as f32);
        }
        let mut rec = LoopRecorder::new(cons, 48_000);
        rec.start();
        // Only audio arriving after the arm point.
        for i in 100..105 {
            let _ = prod.try_push(i as f32);
        }
        rec.pump();
        let src = rec.stop().unwrap();
        // The 10 stale pre-arm samples were drained; only the 5
        // post-arm samples land in the take.
        assert_eq!(src.frame_count(), 5);
    }

    #[test]
    fn push_recorder_selects_named_channels_after_clock_adaptation() {
        let mut recorder = LoopRecorder::new_push(4, 48_000).unwrap();
        recorder.start_channel_range(1, 2).unwrap();
        assert_eq!(
            recorder
                .push_interleaved(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0])
                .unwrap(),
            2
        );
        let source = recorder.stop().unwrap();
        assert_eq!(source.channels(), 2);
        assert_eq!(source.frame_count(), 2);
        assert_eq!(source.samples(), &[2.0, 3.0, 6.0, 7.0]);
    }

    #[test]
    fn push_recorder_rejects_partial_frames_and_ignores_disarmed_audio() {
        let mut recorder = LoopRecorder::new_push(2, 48_000).unwrap();
        assert_eq!(recorder.push_interleaved(&[1.0, 2.0]).unwrap(), 0);
        recorder.start();
        assert!(matches!(
            recorder.push_interleaved(&[1.0, 2.0, 3.0]),
            Err(AudioInError::MisalignedInputBlock { .. })
        ));
        assert_eq!(recorder.buffered_frames(), 0);
    }

    #[test]
    fn exact_reopen_transfers_an_active_take_and_channel_selection() {
        let (mut old_producer, old_consumer) = fake_ring(4);
        let (_new_producer, new_consumer) = fake_ring(4);
        let mut previous = LoopRecorder::new(old_consumer, 48_000);
        previous.start_channel_range(1, 2).unwrap();
        for sample in [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
            old_producer.try_push(sample).unwrap();
        }
        let mut replacement = LoopRecorder::new(new_consumer, 48_000);

        replacement
            .transfer_recording_state_from(&mut previous)
            .unwrap();

        assert!(replacement.is_recording());
        assert!(!previous.is_recording());
        assert_eq!(replacement.buffered_frames(), 2);
        let source = replacement.stop().unwrap();
        assert_eq!(source.channels(), 2);
        assert_eq!(source.samples(), &[2.0, 3.0, 6.0, 7.0]);
    }

    #[test]
    fn recorder_transfer_rejects_changed_configuration_without_losing_take() {
        let (mut old_producer, old_consumer) = fake_ring(2);
        let (_new_producer, new_consumer) = fake_ring(1);
        let mut previous = LoopRecorder::new(old_consumer, 48_000);
        previous.start();
        old_producer.try_push(1.0).unwrap();
        old_producer.try_push(2.0).unwrap();
        let mut replacement = LoopRecorder::new(new_consumer, 44_100);

        assert!(
            replacement
                .transfer_recording_state_from(&mut previous)
                .is_err()
        );
        assert!(previous.is_recording());
        assert_eq!(previous.pump(), 2);
        assert_eq!(previous.buffered_frames(), 1);
    }

    #[test]
    fn terminal_input_error_latches_but_underrun_does_not() {
        let failed = AtomicBool::new(false);
        note_input_stream_error(&cpal::StreamError::BufferUnderrun, &failed);
        assert!(!failed.load(Ordering::SeqCst));

        note_input_stream_error(&cpal::StreamError::DeviceNotAvailable, &failed);
        assert!(failed.load(Ordering::SeqCst));
    }

    #[test]
    fn input_stream_error_callback_contains_no_output_or_formatting() {
        let source = include_str!("audio_in.rs");
        let callback = source
            .split_once("fn note_input_stream_error")
            .expect("input stream error callback exists")
            .1
            .split_once("\n}\n")
            .expect("input stream error callback has a bounded body")
            .0;
        for forbidden in [
            "print",
            "format",
            "to_string",
            "write",
            "dbg!",
            "stderr",
            "stdout",
            "std::io",
            "tracing",
            "log::",
        ] {
            assert!(
                !callback.contains(forbidden),
                "input error callback contains forbidden output or formatting token `{forbidden}`"
            );
        }
    }

    /// Live integration test: opens the default input device, records
    /// for 50 ms, finalises. Skipped in CI where there's no audio
    /// hardware (the input device call fails).
    #[test]
    #[ignore = "requires a real audio input device; skipped in CI"]
    fn open_default_input_and_record_briefly() {
        let Ok((input, cons)) = AudioInput::open(8192) else {
            return;
        };
        let sample_rate = input.sample_rate();
        let mut rec = LoopRecorder::new(cons, sample_rate);
        rec.start();
        std::thread::sleep(std::time::Duration::from_millis(50));
        rec.pump();
        let src = rec.stop().unwrap();
        assert!(src.frame_count() > 0);
    }
}
