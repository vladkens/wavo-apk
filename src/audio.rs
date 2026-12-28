// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use ndk::audio::{
  AudioCallbackResult, AudioDirection, AudioError, AudioFormat, AudioStream, AudioStreamBuilder,
};

use crate::engine::Job;

type Pcm = Arc<Mutex<Vec<f32>>>;

/// The microphone as 16 kHz mono. Opening and closing it takes tens of milliseconds, so a thread
/// does both; dropping the recorder drops the recording.
pub struct Recorder {
  finish: Sender<()>,
  pcm: Pcm,
}

impl Recorder {
  pub fn start(jobs: Sender<Job>) -> Self {
    let (finish, finished) = channel();
    let pcm = Pcm::default();
    let sink = Arc::clone(&pcm);

    std::thread::spawn(move || {
      let stream = match open(Arc::clone(&sink)) {
        Ok(stream) => stream,
        Err(e) => {
          let _ = jobs.send(Job::Fail(format!("Microphone: {e}")));
          return;
        }
      };

      let done = finished.recv();
      let _ = stream.request_stop();
      drop(stream);

      if done.is_ok() {
        let _ = jobs.send(Job::Transcribe(std::mem::take(
          &mut sink.lock().expect("no thread panics holding it"),
        )));
      }
    });

    Self { finish, pcm }
  }

  /// Ends the recording and sends it to the engine.
  pub fn finish(self) {
    let _ = self.finish.send(());
  }

  /// Loudness of the last 60 ms, 0 to 1.
  pub fn level(&self) -> f32 {
    let pcm = self.pcm.lock().expect("no thread panics holding it");
    let tail = &pcm[pcm.len().saturating_sub(960)..];
    // A quiet room is about -55 dB, a loud voice -15 dB.
    ((decibels(tail) + 55.0) / 40.0).clamp(0.0, 1.0)
  }
}

fn decibels(pcm: &[f32]) -> f32 {
  let power = pcm.iter().map(|x| x * x).sum::<f32>() / pcm.len().max(1) as f32;
  10.0 * power.max(1e-9).log10()
}

/// Whether any 60 ms are louder than a silent room: from silence models make up words.
pub fn has_sound(pcm: &[f32]) -> bool {
  pcm.chunks(960).any(|x| decibels(x) > -55.0)
}

fn open(sink: Pcm) -> Result<AudioStream, AudioError> {
  let stream = AudioStreamBuilder::new()?
    .direction(AudioDirection::Input)
    .sample_rate(16_000)
    .channel_count(1)
    .format(AudioFormat::PCM_Float)
    .data_callback(Box::new(move |_, data, frames| {
      // SAFETY: AAudio passes `frames` mono f32 samples, as the format above asks.
      let data = unsafe { std::slice::from_raw_parts(data as *const f32, frames as usize) };
      sink.lock().expect("no thread panics holding it").extend_from_slice(data);
      AudioCallbackResult::Continue
    }))
    .open_stream()?;

  stream.request_start()?;
  Ok(stream)
}
