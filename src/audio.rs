//! Tiny audio player for the preview panel (rodio on top of WASAPI).
//!
//! The output device is opened lazily on first play, so users who never
//! preview audio never touch the sound stack.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use rodio::Source;

pub struct AudioPlayer {
    sink: Option<rodio::MixerDeviceSink>,
    player: Option<rodio::Player>,
    /// Entry currently loaded into the player.
    pub name: String,
    pub duration: Option<Duration>,
    pub volume: f32,
    pub error: Option<String>,
    /// Start playing as soon as this entry finishes loading.
    pub autoplay_for: Option<String>,
    /// Kept so a finished track can be replayed.
    source: Option<(String, Arc<Vec<u8>>)>,
}

impl Default for AudioPlayer {
    fn default() -> Self {
        Self {
            sink: None,
            player: None,
            name: String::new(),
            duration: None,
            volume: 0.8,
            error: None,
            autoplay_for: None,
            source: None,
        }
    }
}

impl AudioPlayer {
    /// Load `bytes` (paused). `ext` helps the decoder pick a format.
    pub fn load(&mut self, name: &str, ext: &str, bytes: Arc<Vec<u8>>) {
        self.stop();
        self.name = name.to_string();
        self.error = None;
        self.source = Some((ext.to_string(), bytes.clone()));
        if self.sink.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(mut s) => {
                    s.log_on_drop(false);
                    self.sink = Some(s);
                }
                Err(e) => {
                    self.error = Some(format!("No audio output device: {e}"));
                    return;
                }
            }
        }
        let Some(sink) = &self.sink else { return };
        let len = bytes.len() as u64;
        let decoder = rodio::decoder::DecoderBuilder::new()
            .with_data(Cursor::new(SharedBytes(bytes)))
            .with_byte_len(len)
            .with_hint(ext)
            .with_seekable(true)
            .build();
        match decoder {
            Ok(source) => {
                self.duration = source.total_duration();
                let player = rodio::Player::connect_new(sink.mixer());
                player.pause();
                player.set_volume(self.volume as rodio::Float);
                player.append(source);
                if self.autoplay_for.as_deref() == Some(name) {
                    self.autoplay_for = None;
                    player.play();
                }
                self.player = Some(player);
            }
            Err(e) => self.error = Some(format!("Cannot decode this audio file: {e}")),
        }
    }

    pub fn is_loaded(&self, name: &str) -> bool {
        self.name == name && (self.player.is_some() || self.error.is_some())
    }

    pub fn is_playing(&self) -> bool {
        self.player
            .as_ref()
            .map(|p| !p.is_paused() && !p.empty())
            .unwrap_or(false)
    }

    pub fn finished(&self) -> bool {
        self.player.as_ref().map(|p| p.empty()).unwrap_or(false)
    }

    pub fn toggle(&mut self) {
        if self.finished() {
            // The source was consumed: decode it again from the start.
            if let Some((ext, bytes)) = self.source.clone() {
                let name = self.name.clone();
                self.autoplay_for = Some(name.clone());
                self.load(&name, &ext, bytes);
            }
            return;
        }
        let Some(p) = &self.player else { return };
        if p.is_paused() {
            p.play();
        } else {
            p.pause();
        }
    }

    pub fn position(&self) -> Duration {
        self.player.as_ref().map(|p| p.get_pos()).unwrap_or_default()
    }

    pub fn seek(&mut self, to: Duration) {
        if let Some(p) = &self.player {
            let _ = p.try_seek(to);
        }
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        if let Some(p) = &self.player {
            p.set_volume(self.volume as rodio::Float);
        }
    }

    /// Stop playback and drop the decoded source (keeps the device open).
    pub fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.stop();
        }
        self.name.clear();
        self.duration = None;
        self.source = None;
    }
}

/// `Cursor` needs `AsRef<[u8]>`; this lets several readers share one buffer.
struct SharedBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

pub fn format_time(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
