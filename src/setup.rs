// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use jni::errors::Result;
use jni::objects::JObject;
use jni::{Env, EnvUnowned, jni_sig, jni_str};
use wavo::hub::{ModelInfo, lookup};

use crate::android::{
  GONE, ask_mic, files_dir, has_mic, native, open_accessibility, open_link, resource, text,
};
use crate::button;
use crate::models::{self, Status};

/// The buttons under the logo and where they lead.
const LINKS: &[(&str, &str)] = &[
  ("link_github", "https://github.com/vladkens/wavo-apk"),
  ("link_desktop", "https://github.com/vladkens/wavo-app"),
  ("compare", "https://github.com/vladkens/wavo/blob/main/docs/models.md"),
  ("link_bug", "https://github.com/vladkens/wavo-apk/issues"),
];
const REFRESH_MS: i64 = 250;

/// Whether a refresh is on its way, while a model downloads.
static WAITING: AtomicBool = AtomicBool::new(false);
/// What each row shows now, to change only the others.
static SEEN: Mutex<BTreeMap<&str, Status>> = Mutex::new(BTreeMap::new());

fn find<'l>(env: &mut Env<'l>, activity: &JObject, at: &JObject, id: &str) -> Result<JObject<'l>> {
  let id = resource(env, activity, "id", id)?;
  call!(env, at, "findViewById", "(I)Landroid/view/View;", id)?.l()
}

fn set_text(env: &mut Env, view: &JObject, text: &str) -> Result<()> {
  let text = env.new_string(text)?;
  call!(env, view, "setText", "(Ljava/lang/CharSequence;)V", &text)?;
  Ok(())
}

fn set_shown(env: &mut Env, view: &JObject, shown: bool) -> Result<()> {
  call!(env, view, "setVisibility", "(I)V", if shown { 0 } else { GONE })?;
  Ok(())
}

fn string(env: &mut Env, activity: &JObject, name: &str) -> Result<String> {
  let id = resource(env, activity, "string", name)?;
  let string = call!(env, activity, "getString", "(I)Ljava/lang/String;", id)?.l()?;
  text(env, &string)
}

/// Lets `view` be tapped as `tag`.
fn on_tap(env: &mut Env, activity: &JObject, view: &JObject, tag: &str) -> Result<()> {
  let tag = env.new_string(tag)?;
  call!(env, view, "setTag", "(Ljava/lang/Object;)V", &tag)?;
  call!(env, view, "setOnClickListener", "(Landroid/view/View$OnClickListener;)V", activity)?;
  Ok(())
}

/// The name of a language in the language of the app's screen.
fn language_name(env: &mut Env, activity: &JObject, code: &str) -> Result<String> {
  env.with_local_frame(16, |env| {
    let code = env.new_string(code)?;
    let class = jni_str!("java/util/Locale");
    let sig = jni_sig!("(Ljava/lang/String;)Ljava/util/Locale;");
    let locale =
      env.call_static_method(class, jni_str!("forLanguageTag"), sig, &[(&code).into()])?.l()?;
    let res = call!(env, activity, "getResources", "()Landroid/content/res/Resources;")?.l()?;
    let config =
      call!(env, &res, "getConfiguration", "()Landroid/content/res/Configuration;")?.l()?;
    let own = call!(env, &config, "getLocales", "()Landroid/os/LocaleList;")?.l()?;
    let own = call!(env, &own, "get", "(I)Ljava/util/Locale;", 0)?.l()?;
    let name =
      call!(env, &locale, "getDisplayLanguage", "(Ljava/util/Locale;)Ljava/lang/String;", &own)?
        .l()?;
    text(env, &name)
  })
}

/// `text` with its first letter big: some languages write their names small.
fn capital(text: &str) -> String {
  let mut chars = text.chars();
  chars.next().map_or(String::new(), |c| c.to_uppercase().to_string() + chars.as_str())
}

/// The languages of the keyboard's layouts, such as `ru`.
fn typed(env: &mut Env, activity: &JObject) -> Result<Vec<String>> {
  let name = env.new_string("input_method")?;
  let keyboards =
    call!(env, activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &name)?
      .l()?;
  let enabled = call!(env, &keyboards, "getEnabledInputMethodList", "()Ljava/util/List;")?.l()?;
  let mut codes = Vec::new();

  for i in 0..call!(env, &enabled, "size", "()I")?.i()? {
    let keyboard = call!(env, &enabled, "get", "(I)Ljava/lang/Object;", i)?.l()?;
    let layouts = call!(
      env,
      &keyboards,
      "getEnabledInputMethodSubtypeList",
      "(Landroid/view/inputmethod/InputMethodInfo;Z)Ljava/util/List;",
      &keyboard,
      true
    )?
    .l()?;

    for i in 0..call!(env, &layouts, "size", "()I")?.i()? {
      let layout = call!(env, &layouts, "get", "(I)Ljava/lang/Object;", i)?.l()?;
      let tag = call!(env, &layout, "getLanguageTag", "()Ljava/lang/String;")?.l()?;
      let mut tag = text(env, &tag)?;

      if tag.is_empty() {
        let old = call!(env, &layout, "getLocale", "()Ljava/lang/String;")?.l()?;
        tag = text(env, &old)?;
      }

      codes.push(tag.split(['-', '_']).next().unwrap_or_default().to_string());
    }
  }

  Ok(codes)
}

/// Every language of the models by name, any language and then the keyboard's own first.
fn languages(env: &mut Env, activity: &JObject) -> Result<Vec<(String, String)>> {
  let own = typed(env, activity)?;
  let codes: BTreeSet<&str> = models::all().flat_map(|m| m.langs).copied().collect();
  let mut list = Vec::new();

  for code in codes {
    list.push((code.to_string(), capital(&language_name(env, activity, code)?)));
  }

  list.sort_by_cached_key(|(code, name)| {
    (own.iter().position(|x| x == code).unwrap_or(own.len()), name.clone())
  });
  list.insert(0, (String::new(), string(env, activity, "any_language")?));
  Ok(list)
}

/// Asks which language the person speaks.
fn ask_language(env: &mut Env, activity: &JObject) -> Result<()> {
  let list = languages(env, activity)?;
  let chosen = models::language();
  let at = list.iter().position(|x| x.0 == chosen).unwrap_or(0) as i32;
  let null = JObject::null();
  let items = env.new_object_array(list.len() as i32, jni_str!("java/lang/CharSequence"), &null)?;

  for (i, (_, name)) in list.iter().enumerate() {
    let name = env.new_string(name)?;
    items.set_element(env, i, &name)?;
    env.delete_local_ref(name);
  }

  let dialog = env.new_object(
    jni_str!("android/app/AlertDialog$Builder"),
    jni_sig!("(Landroid/content/Context;)V"),
    &[activity.into()],
  )?;
  call!(
    env,
    &dialog,
    "setSingleChoiceItems",
    "([Ljava/lang/CharSequence;ILandroid/content/DialogInterface$OnClickListener;)Landroid/app/AlertDialog$Builder;",
    &items,
    at,
    activity
  )?;
  call!(env, &dialog, "show", "()Landroid/app/AlertDialog;")?;
  Ok(())
}

/// A model's name as people write it: `GigaAM v4`.
fn title(name: &str) -> String {
  let word = |w: &str| match w {
    "gigaam" => "GigaAM".into(),
    "asr" | "ctc" | "rnnt" | "e2e" | "uk" | "he" => w.to_uppercase(),
    _ if w.starts_with('v') && w[1..].parse::<u8>().is_ok() => w.into(),
    _ if w.ends_with('b') && w.starts_with(|c: char| c.is_ascii_digit()) => w.to_uppercase(),
    _ => w[..1].to_uppercase() + &w[1..],
  };
  name.split('-').map(word).collect::<Vec<_>>().join(" ")
}

/// `n` of something, by a string with a form for each number.
fn count(env: &mut Env, activity: &JObject, name: &str, n: usize) -> Result<String> {
  let res = call!(env, activity, "getResources", "()Landroid/content/res/Resources;")?.l()?;
  let id = resource(env, activity, "plurals", name)?;
  let form = call!(env, &res, "getQuantityString", "(II)Ljava/lang/String;", id, n as i32)?.l()?;
  Ok(text(env, &form)?.replace("%d", &n.to_string()))
}

/// How a model differs from the others: its languages, its errors in the chosen one, its flaws.
fn about(env: &mut Env, activity: &JObject, model: &ModelInfo) -> Result<String> {
  let mut about = if model.langs.len() > 3 {
    count(env, activity, "languages", model.langs.len())?
  } else {
    let mut names = Vec::new();

    for code in model.langs {
      names.push(language_name(env, activity, code)?);
    }

    capital(&names.join(", "))
  };

  if let Some(errors) = models::errors(model) {
    about += " · ";
    about += &count(env, activity, "errors", errors)?;
  }

  for (bad, name) in [(models::slow(model), "slow"), (!model.punctuated, "bare")] {
    if bad {
      about += " · ";
      about += &string(env, activity, name)?;
    }
  }

  Ok(about)
}

/// Adds a row for each model of the chosen language.
fn fill(env: &mut Env, activity: &JObject) -> Result<()> {
  for (id, tag) in [("need_button", "need"), ("language", "language")] {
    let view = find(env, activity, activity, id)?;
    on_tap(env, activity, &view, tag)?;
  }

  for (id, link) in LINKS {
    let view = find(env, activity, activity, id)?;
    on_tap(env, activity, &view, &format!("link {link}"))?;
  }

  let code = models::language();
  let name = if code.is_empty() {
    string(env, activity, "any_language")?
  } else {
    capital(&language_name(env, activity, &code)?)
  };

  let view = find(env, activity, activity, "language_name")?;
  set_text(env, &view, &name)?;

  let list = find(env, activity, activity, "models")?;
  call!(env, &list, "removeAllViews", "()V")?;
  SEEN.lock().expect("no thread panics holding it").clear();
  let layout = resource(env, activity, "layout", "model")?;
  let inflater =
    call!(env, activity, "getLayoutInflater", "()Landroid/view/LayoutInflater;")?.l()?;

  let advised = models::advised().map(|m| m.name);

  for model in models::listed() {
    env.with_local_frame(32, |env| {
      let row = call!(
        env,
        &inflater,
        "inflate",
        "(ILandroid/view/ViewGroup;Z)Landroid/view/View;",
        layout,
        &list,
        false
      )?
      .l()?;
      on_tap(env, activity, &row, &format!("model {}", model.name))?;

      let view = find(env, activity, &row, "title")?;
      set_text(env, &view, &title(model.name))?;

      if advised == Some(model.name) {
        let view = find(env, activity, &row, "advised")?;
        set_shown(env, &view, true)?;
      }

      let view = find(env, activity, &row, "trash")?;
      on_tap(env, activity, &view, &format!("trash {}", model.name))?;
      call!(env, &list, "addView", "(Landroid/view/View;)V", &row).map(|_| ())
    })?;
  }

  Ok(())
}

/// Shows what is missing and how each model stands.
fn refresh(env: &mut Env, activity: &JObject) -> Result<()> {
  let need = match (has_mic(env, activity)?, button::is_on()) {
    (false, _) => Some(("need_mic", "allow")),
    (true, false) => Some(("need_service", "open_settings")),
    _ => None,
  };

  let card = find(env, activity, activity, "need")?;
  set_shown(env, &card, need.is_some())?;

  if let Some((about, action)) = need {
    for (id, name) in [("need_text", about), ("need_button", action)] {
      let view = find(env, activity, activity, id)?;
      let name = string(env, activity, name)?;
      set_text(env, &view, &name)?;
    }
  }

  let list = find(env, activity, activity, "models")?;
  let mut pulling = false;

  for i in 0..call!(env, &list, "getChildCount", "()I")?.i()? {
    env.with_local_frame(64, |env| {
      let row = call!(env, &list, "getChildAt", "(I)Landroid/view/View;", i)?.l()?;
      let tag = call!(env, &row, "getTag", "()Ljava/lang/Object;")?.l()?;
      let tag = text(env, &tag)?;
      let Some(model) = tag.split_once(' ').and_then(|x| lookup(x.1).ok()) else {
        return Ok(());
      };
      let status = models::status(model.name);
      pulling |= matches!(status, Status::Pulling(_));

      if SEEN.lock().expect("no thread panics holding it").insert(model.name, status)
        == Some(status)
      {
        return Ok(());
      }

      set_row(env, activity, &row, model, status)
    })?;
  }

  if pulling && !WAITING.swap(true, Ordering::Relaxed) {
    call!(env, &list, "postDelayed", "(Ljava/lang/Runnable;J)Z", activity, REFRESH_MS)?;
  }

  Ok(())
}

fn set_row(
  env: &mut Env,
  activity: &JObject,
  row: &JObject,
  model: &ModelInfo,
  status: Status,
) -> Result<()> {
  let icon = match status {
    Status::Missing | Status::Failed => "missing",
    Status::Pulling(_) => "pulling",
    Status::Ready => "ready",
    Status::Chosen => "chosen",
  };

  let icon = resource(env, activity, "drawable", icon)?;
  let view = find(env, activity, row, "icon")?;
  call!(env, &view, "setImageResource", "(I)V", icon)?;

  let about = if status == Status::Failed {
    string(env, activity, "failed")?
  } else {
    about(env, activity, model)?
  };

  let view = find(env, activity, row, "about")?;
  set_text(env, &view, &about)?;

  let size = (model.size + 500_000) / 1_000_000;
  let size = match status {
    Status::Pulling(done) => format!("{}%", done / 10),
    _ => string(env, activity, "size")?.replace("%1$d", &size.to_string()),
  };

  let view = find(env, activity, row, "size")?;
  set_text(env, &view, &size)?;

  let view = find(env, activity, row, "progress")?;
  let done = if let Status::Pulling(done) = status { Some(done) } else { None };
  set_shown(env, &view, done.is_some())?;
  call!(env, &view, "setProgress", "(I)V", done.unwrap_or(0))?;

  let view = find(env, activity, row, "trash")?;
  set_shown(env, &view, status == Status::Ready)
}

fn tap(env: &mut Env, activity: &JObject, tag: &str) -> Result<()> {
  if tag == "need" {
    return if has_mic(env, activity)? {
      open_accessibility(env, activity)
    } else {
      ask_mic(env, activity)
    };
  }

  if tag == "language" {
    return ask_language(env, activity);
  }

  let Some((action, name)) = tag.split_once(' ') else { return Ok(()) };
  if action == "link" {
    return open_link(env, activity, name);
  }

  let Ok(ModelInfo { name, .. }) = lookup(name) else { return Ok(()) };

  match (action, models::status(name)) {
    ("trash", _) => models::remove(name),
    (_, Status::Missing | Status::Failed) => models::pull(name),
    (_, Status::Pulling(_)) => models::cancel(name),
    (_, Status::Ready) => models::choose(name),
    (_, Status::Chosen) => {}
  }

  refresh(env, activity)
}

// MARK: Native methods of Setup.java

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Setup_fill(env: EnvUnowned, this: JObject) {
  native(env, |env| {
    models::init(files_dir(env, &this)?);
    fill(env, &this)
  })
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Setup_onClick(env: EnvUnowned, this: JObject, v: JObject) {
  native(env, |env| {
    let tag = call!(env, &v, "getTag", "()Ljava/lang/Object;")?.l()?;
    let tag = text(env, &tag)?;
    tap(env, &this, &tag)
  })
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Setup_run(env: EnvUnowned, this: JObject) {
  native(env, |env| {
    WAITING.store(false, Ordering::Relaxed);
    refresh(env, &this)
  })
}

/// The language at `at` in the dialog's list was tapped.
#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Setup_pick(env: EnvUnowned, this: JObject, at: i32) {
  native(env, |env| {
    let list = languages(env, &this)?;
    models::set_language(list.get(at as usize).map_or("", |x| &x.0));
    fill(env, &this)?;
    refresh(env, &this)
  })
}
