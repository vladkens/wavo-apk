// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use wavo::hub::{self, Hub, ModelInfo};

/// The best for a phone, listed first while no language is chosen.
const BEST: &[&str] = &["parakeet-ultra", "gigaam-v4", "gigaam-multilingual-v2"];
/// A model slower than this, in `whisper-turbo`'s speeds, takes longer than the phrase on a phone.
const SLOW: f32 = 3.0;

static DIR: OnceLock<PathBuf> = OnceLock::new();
static PULLS: Mutex<BTreeMap<&str, Pull>> = Mutex::new(BTreeMap::new());

enum Pull {
  /// Permille of the file.
  Running(i32),
  Cancelled,
  Failed,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
  Missing,
  Failed,
  Pulling(i32),
  Ready,
  Chosen,
}

pub fn init(files: String) {
  DIR.get_or_init(|| files.into());
}

fn dir() -> &'static PathBuf {
  DIR.get().expect("init comes first")
}

fn hub() -> Hub {
  Hub::at(dir().join("hub"))
}

/// Every model of wavo's that writes text.
pub fn all() -> impl Iterator<Item = &'static ModelInfo> {
  hub::MODELS.iter().filter(|m| !m.vad() && !m.diarization())
}

/// The models of the chosen language, or all: the downloaded, the fast, the accurate first.
pub fn listed() -> Vec<&'static ModelInfo> {
  let hub = hub();
  let code = language();
  let mut list: Vec<_> = all().filter(|m| code.is_empty() || m.langs.contains(&&*code)).collect();
  list.sort_by_cached_key(|m| (hub.find(m.name).is_none(), rank(m, &code)));
  list
}

/// A model's place among those for a language, the lowest first. An error per 100 words weighs as
/// much as a gigabyte, and the wait for `whisper-turbo` as six of them.
fn rank(model: &ModelInfo, code: &str) -> usize {
  let wait = if slow(model) { (60.0 / model.speed().unwrap_or(1.0)) as usize } else { 0 };
  let place = if code.is_empty() {
    BEST.iter().position(|x| *x == model.name)
  } else {
    model.wer(code).map(|x| (x * 10.0) as usize + (model.size / 100_000_000) as usize + wait)
  };

  place.unwrap_or(10_000 + wait)
}

/// Wrong words of a hundred in the chosen language, if measured.
pub fn errors(model: &ModelInfo) -> Option<usize> {
  let code = language();

  // Written without spaces: measured in characters.
  if ["ja", "th", "yue", "zh"].contains(&&*code) {
    return None;
  }

  model.wer(&code).map(|x| x.round() as usize)
}

/// The model to advise for the chosen language.
pub fn advised() -> Option<&'static ModelInfo> {
  let code = language();

  if code.is_empty() {
    return None;
  }

  all().filter(|m| m.wer(&code).is_some()).min_by_key(|m| rank(m, &code))
}

pub fn slow(model: &ModelInfo) -> bool {
  model.speed().is_some_and(|x| x < SLOW)
}

/// The code of the language the person speaks, empty for any.
pub fn language() -> String {
  std::fs::read_to_string(dir().join("language")).unwrap_or_default()
}

pub fn set_language(code: &str) {
  if let Err(e) = std::fs::write(dir().join("language"), code) {
    log::error!("language {code}: {e}");
  }
}

/// The model to dictate with: the one the person chose, else any downloaded one.
pub fn chosen() -> Option<(&'static str, PathBuf)> {
  let hub = hub();
  let name = std::fs::read_to_string(dir().join("model")).unwrap_or_default();
  all().filter(|m| m.name == name).chain(all()).find_map(|m| Some((m.name, hub.find(m.name)?)))
}

pub fn choose(name: &str) {
  if let Err(e) = std::fs::write(dir().join("model"), name) {
    log::error!("choose {name}: {e}");
  }
}

pub fn status(name: &str) -> Status {
  match PULLS.lock().expect("no thread panics holding it").get(name) {
    Some(Pull::Running(done)) => return Status::Pulling(*done),
    Some(Pull::Cancelled) => return Status::Missing,
    Some(Pull::Failed) => return Status::Failed,
    None => {}
  }

  match hub().find(name) {
    None => Status::Missing,
    Some(_) if chosen().is_some_and(|m| m.0 == name) => Status::Chosen,
    Some(_) => Status::Ready,
  }
}

/// Downloads a model on a thread of its own, then chooses it.
pub fn pull(name: &'static str) {
  let mut pulls = PULLS.lock().expect("no thread panics holding it");

  // A cancelled download still winds down: let it go on instead.
  if let Some(Pull::Cancelled) = pulls.insert(name, Pull::Running(0)) {
    return;
  }

  std::thread::spawn(move || {
    let rep = hub().pull(name, |p| {
      let mut pulls = PULLS.lock().expect("no thread panics holding it");

      if let Some(Pull::Running(done)) = pulls.get_mut(name) {
        *done = (p.done * 1000 / p.total.max(1)) as i32;
        return ControlFlow::Continue(());
      }

      ControlFlow::Break(())
    });

    if rep.is_ok() {
      choose(name);
    }

    let mut pulls = PULLS.lock().expect("no thread panics holding it");
    pulls.remove(name);

    match rep {
      Ok(_) | Err(wavo::Error::Cancelled) => {}
      Err(e) => {
        log::error!("pull {name}: {e}");
        pulls.insert(name, Pull::Failed);
      }
    }
  });
}

pub fn cancel(name: &'static str) {
  PULLS.lock().expect("no thread panics holding it").insert(name, Pull::Cancelled);
}

pub fn remove(name: &str) {
  if let Err(e) = hub().remove(name) {
    log::error!("remove {name}: {e}");
  }
}
