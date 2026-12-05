//! Windows 输出：rodio/cpal(WASAPI)，音频设备与解码器都只属于专用音频线程。

use super::{AudioEngine, AudioSource};
use async_trait::async_trait;
use player_domain::{ErrorCode, OutputDevice, PlayerError, PlayerResult};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::Device;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::io::{BufReader, Read, Seek};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

trait ReadSeek: Read + Seek + Send + Sync {}
impl<T: Read + Seek + Send + Sync> ReadSeek for T {}

enum AudioCommand {
    Devices(Sender<PlayerResult<Vec<OutputDevice>>>),
    CurrentDevice(Sender<Option<String>>),
    SetDevice(Option<String>, Sender<PlayerResult<()>>),
    Open(AudioSource, f64, Sender<PlayerResult<()>>),
    Play(Sender<PlayerResult<()>>),
    Pause(Sender<PlayerResult<()>>),
    Stop(Sender<PlayerResult<()>>),
    Seek(u64, Sender<PlayerResult<()>>),
    SetVolume(f64, Sender<PlayerResult<()>>),
}

struct Snapshot {
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    finished: AtomicBool,
    device: Mutex<Option<String>>,
    failure: Mutex<Option<String>>,
}

pub struct RodioEngine {
    commands: Mutex<Sender<AudioCommand>>,
    snapshot: Arc<Snapshot>,
}

impl RodioEngine {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        let snapshot = Arc::new(Snapshot {
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            device: Mutex::new(None),
            failure: Mutex::new(None),
        });
        let shared = Arc::clone(&snapshot);
        std::thread::Builder::new()
            .name("copper-audio".into())
            .spawn(move || audio_thread(receiver, shared))
            .expect("spawn audio thread");
        Self {
            commands: Mutex::new(sender),
            snapshot,
        }
    }

    fn send(&self, command: AudioCommand) {
        let sender = self
            .commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = sender.send(command);
    }
}

#[async_trait]
impl AudioEngine for RodioEngine {
    fn name(&self) -> &'static str {
        "rodio-wasapi"
    }

    async fn devices(&self) -> PlayerResult<Vec<OutputDevice>> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Devices(reply));
        receive(receiver).await
    }

    async fn current_device(&self) -> Option<String> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::CurrentDevice(reply));
        tokio::task::spawn_blocking(move || receiver.recv().ok())
            .await
            .ok()
            .flatten()
            .flatten()
    }

    async fn set_device(&self, device_id: Option<&str>) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::SetDevice(device_id.map(str::to_owned), reply));
        receive(receiver).await
    }

    async fn open(&self, source: AudioSource, volume: f64) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Open(source, volume, reply));
        receive(receiver).await
    }

    async fn play(&self) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Play(reply));
        receive(receiver).await
    }

    async fn pause(&self) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Pause(reply));
        receive(receiver).await
    }

    async fn stop(&self) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Stop(reply));
        receive(receiver).await
    }

    async fn seek(&self, position_ms: u64) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::Seek(position_ms, reply));
        receive(receiver).await
    }

    async fn set_volume(&self, volume: f64) -> PlayerResult<()> {
        let (reply, receiver) = mpsc::channel();
        self.send(AudioCommand::SetVolume(volume, reply));
        receive(receiver).await
    }

    fn position_ms(&self) -> u64 {
        self.snapshot.position_ms.load(Ordering::Relaxed)
    }

    fn duration_ms(&self) -> Option<u64> {
        let value = self.snapshot.duration_ms.load(Ordering::Relaxed);
        (value > 0).then_some(value)
    }

    fn finished(&self) -> bool {
        self.snapshot.finished.load(Ordering::Relaxed)
    }
}

async fn receive<T: Send + 'static>(receiver: mpsc::Receiver<PlayerResult<T>>) -> PlayerResult<T> {
    tokio::task::spawn_blocking(move || {
        receiver
            .recv()
            .unwrap_or_else(|_| Err(internal("音频线程已退出")))
    })
    .await
    .unwrap_or_else(|_| Err(internal("音频线程不可用")))
}

struct AudioState {
    #[allow(dead_code)]
    stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    sink: Option<Sink>,
    source: Option<AudioSource>,
    volume: f64,
    playing: bool,
    device: Option<String>,
    duration: Option<u64>,
}

impl AudioState {
    fn open_with(&mut self, device: Option<&Device>) -> Result<(), String> {
        let (stream, handle) = match device {
            Some(device) => OutputStream::try_from_device(device),
            None => OutputStream::try_default(),
        }
        .map_err(|error| error.to_string())?;
        self.stream = Some(stream);
        self.handle = Some(handle);
        Ok(())
    }

    fn open_source(&mut self, source: AudioSource, volume: f64) -> PlayerResult<()> {
        self.sink = None;
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| audio_error("没有可用的音频输出设备"))?;
        let sink = Sink::try_new(handle).map_err(|error| audio_error(&error.to_string()))?;
        sink.set_volume(volume as f32);
        sink.pause();
        let reader: Box<dyn ReadSeek> = match (&source.url, &source.file) {
            (_, Some(path)) => {
                let file = std::fs::File::open(path)
                    .map_err(|error| audio_error(&format!("无法打开缓存音频: {error}")))?;
                Box::new(file)
            }
            (Some(url), None) => Box::new(super::stream::HttpStream::start(
                url.clone(),
                source.headers.clone(),
                source.cache_target.clone(),
            )),
            (None, None) => return Err(internal("音源没有地址或文件")),
        };
        let decoder = Decoder::new(BufReader::new(reader))
            .map_err(|error| decode_error(&error.to_string()))?;
        let duration = decoder
            .total_duration()
            .map(|value| value.as_millis() as u64);
        sink.append(decoder);
        self.sink = Some(sink);
        self.source = Some(source);
        self.volume = volume;
        self.playing = false;
        self.duration = duration;
        Ok(())
    }

    fn report(&mut self, snapshot: &Snapshot) {
        if let Some(sink) = &self.sink {
            snapshot
                .position_ms
                .store(sink.get_pos().as_millis() as u64, Ordering::Relaxed);
            if let Some(duration) = self.duration {
                snapshot.duration_ms.store(duration, Ordering::Relaxed);
            }
            snapshot
                .finished
                .store(self.playing && sink.empty(), Ordering::Relaxed);
        } else {
            snapshot.finished.store(false, Ordering::Relaxed);
        }
        *snapshot
            .device
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = self.device.clone();
    }
}

fn audio_thread(receiver: mpsc::Receiver<AudioCommand>, snapshot: Arc<Snapshot>) {
    let mut state = AudioState {
        stream: None,
        handle: None,
        sink: None,
        source: None,
        volume: 1.0,
        playing: false,
        device: None,
        duration: None,
    };
    if let Err(error) = state.open_with(None) {
        *snapshot
            .failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error);
    }
    let host = rodio::cpal::default_host();
    state.device = host
        .default_output_device()
        .and_then(|device| device.name().ok());
    loop {
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(AudioCommand::Devices(reply)) => {
                let failure = snapshot
                    .failure
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let result = match failure {
                    Some(message) => Err(audio_error(&message)),
                    None => enumerate_devices(),
                };
                let _ = reply.send(result);
            }
            Ok(AudioCommand::CurrentDevice(reply)) => {
                let _ = reply.send(state.device.clone());
            }
            Ok(AudioCommand::SetDevice(requested, reply)) => {
                let result = set_device(&mut state, requested.as_deref());
                let _ = reply.send(result);
            }
            Ok(AudioCommand::Open(source, volume, reply)) => {
                let result = state.open_source(source, volume);
                let _ = reply.send(result);
            }
            Ok(AudioCommand::Play(reply)) => {
                let result = state
                    .sink
                    .as_ref()
                    .ok_or_else(|| audio_error("当前没有已打开的音频"))
                    .map(|sink| {
                        sink.play();
                        state.playing = true;
                    });
                let _ = reply.send(result);
            }
            Ok(AudioCommand::Pause(reply)) => {
                let result = state
                    .sink
                    .as_ref()
                    .ok_or_else(|| audio_error("当前没有已打开的音频"))
                    .map(|sink| {
                        sink.pause();
                        state.playing = false;
                    });
                let _ = reply.send(result);
            }
            Ok(AudioCommand::Stop(reply)) => {
                if let Some(sink) = state.sink.take() {
                    sink.stop();
                }
                state.playing = false;
                state.source = None;
                state.duration = None;
                snapshot.duration_ms.store(0, Ordering::Relaxed);
                snapshot.position_ms.store(0, Ordering::Relaxed);
                snapshot.finished.store(false, Ordering::Relaxed);
                let _ = reply.send(Ok(()));
            }
            Ok(AudioCommand::Seek(position, reply)) => {
                let result = state
                    .sink
                    .as_mut()
                    .ok_or_else(|| audio_error("当前没有已打开的音频"))
                    .and_then(|sink| {
                        sink.try_seek(Duration::from_millis(position))
                            .map_err(|error| audio_error(&error.to_string()))
                    });
                let _ = reply.send(result);
            }
            Ok(AudioCommand::SetVolume(volume, reply)) => {
                state.volume = volume.clamp(0.0, 1.0);
                if let Some(sink) = &state.sink {
                    sink.set_volume(state.volume as f32);
                }
                let _ = reply.send(Ok(()));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        state.report(&snapshot);
    }
}

fn enumerate_devices() -> PlayerResult<Vec<OutputDevice>> {
    let host = rodio::cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|device| device.name().ok());
    let devices = host
        .output_devices()
        .map_err(|error| audio_error(&error.to_string()))?;
    let mut result: Vec<OutputDevice> = Vec::new();
    for device in devices {
        let Ok(name) = device.name() else {
            continue;
        };
        if result.iter().any(|existing| existing.id == name) {
            continue;
        }
        result.push(OutputDevice {
            id: name.clone(),
            name: name.clone(),
            is_default: default_name.as_deref() == Some(name.as_str()),
        });
    }
    Ok(result)
}

fn set_device(state: &mut AudioState, requested: Option<&str>) -> PlayerResult<()> {
    let host = rodio::cpal::default_host();
    let device = match requested {
        Some(name) => {
            let mut found = None;
            let devices = host
                .output_devices()
                .map_err(|error| audio_error(&error.to_string()))?;
            for candidate in devices {
                if candidate.name().ok().as_deref() == Some(name) {
                    found = Some(candidate);
                    break;
                }
            }
            Some(found.ok_or_else(|| audio_error("找不到指定的输出设备"))?)
        }
        None => None,
    };
    let previous = state.source.clone();
    let was_playing = state.playing;
    state.sink = None;
    state
        .open_with(device.as_ref())
        .map_err(|error| audio_error(&error.to_string()))?;
    state.device = match requested {
        Some(name) => Some(name.to_owned()),
        None => host
            .default_output_device()
            .and_then(|device| device.name().ok()),
    };
    if let Some(source) = previous {
        state.open_source(source, state.volume)?;
        if was_playing {
            if let Some(sink) = &state.sink {
                sink.play();
            }
            state.playing = true;
        }
    }
    Ok(())
}

fn audio_error(message: &str) -> PlayerError {
    PlayerError::new(ErrorCode::AudioDevice, message.to_owned())
}

fn decode_error(message: &str) -> PlayerError {
    PlayerError::new(ErrorCode::Decode, format!("音频解码失败: {message}"))
}

fn internal(message: &str) -> PlayerError {
    PlayerError::new(ErrorCode::Internal, message.to_owned())
}
