// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use wavo::{Backend, Model, Options};

use crate::audio::has_sound;
use crate::models;

const UNLOAD_AFTER: Duration = Duration::from_secs(5 * 60);

pub enum Job {
  Load,
  Transcribe(Vec<f32>),
  /// The recording failed: passed on as the reply.
  Fail(String),
}

pub type Reply = Result<String, String>;

/// Runs the chosen model on its own thread and calls `wake` after each reply.
pub fn start(wake: impl Fn() + Send + 'static) -> (Sender<Job>, Receiver<Reply>) {
  let (jobs, inbox) = channel();
  let (outbox, replies) = channel();

  std::thread::spawn(move || {
    let mut loaded = None;

    loop {
      let reply = match inbox.recv_timeout(UNLOAD_AFTER) {
        Ok(Job::Load) => {
          if let Err(e) = load(&mut loaded) {
            log::error!("load: {e}");
          }

          continue;
        }
        Ok(Job::Transcribe(pcm)) => transcribe(&mut loaded, &pcm).map_err(|e| e.to_string()),
        Ok(Job::Fail(e)) => Err(e),
        Err(RecvTimeoutError::Timeout) => {
          loaded = None;
          continue;
        }
        Err(RecvTimeoutError::Disconnected) => return,
      };

      let _ = outbox.send(reply);
      wake();
    }
  });

  (jobs, replies)
}

type Loaded = Option<(PathBuf, Model)>;

fn load(loaded: &mut Loaded) -> wavo::Result<&Model> {
  let path = models::chosen().map(|m| m.1).unwrap_or_default();

  if loaded.as_ref().is_none_or(|x| x.0 != path) {
    *loaded = None; // before the next one: two don't fit in a small phone
    let start = Instant::now();
    let model = Model::load_with(&path, Backend::Cpu)?;
    log::info!("{} loaded in {:?}", path.display(), start.elapsed());
    *loaded = Some((path, model));
  }

  Ok(&loaded.as_ref().expect("loaded above").1)
}

fn transcribe(loaded: &mut Loaded, pcm: &[f32]) -> wavo::Result<String> {
  if !has_sound(pcm) {
    return Ok(String::new());
  }

  let model = load(loaded)?;
  let start = Instant::now();
  let mut options = Options::default();
  let code = models::language();

  if model.takes_language() && model.languages().contains(&code) {
    options.language = Some(code);
  }

  let rep = model.transcribe_long(pcm, &options, |_| ControlFlow::Continue(()))?;
  log::info!("{:.1} s of audio in {:?}", pcm.len() as f32 / 16e3, start.elapsed());
  Ok(rep.text.trim().to_string())
}
