// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use jni::errors::Result;
use jni::objects::JObject;
use jni::refs::Global;
use jni::{Env, EnvUnowned, JavaVM, jni_sig, jni_str};

use crate::android::{GONE, files_dir, has_mic, native, open_setup, resource, text, toast};
use crate::audio::Recorder;
use crate::engine::{self, Job, Reply};
use crate::face::{Face, Look, ROOM};
use crate::models;

/// The key at the right end of Gboard's toolbar.
const GBOARD_MIC: &str = "com.google.android.inputmethod.latin:id/key_pos_header_power_key";
/// The keyboard stands still once its key is in one place for this long.
const SETTLE: Duration = Duration::from_millis(160);
/// The first event of an opening keyboard comes this long before its key can be found, at most, and
/// the button is tried on its window this often meanwhile.
const OPENING: Duration = Duration::from_millis(250);
const TRY: Duration = Duration::from_millis(8);

/// Where the keyboard's microphone key is: a square, in pixels of the keyboard's window.
#[derive(Clone, Copy, PartialEq)]
struct Place {
  window: i32,
  x: i32,
  y: i32,
  size: i32,
  /// The same corner on the screen.
  screen: (i32, i32),
}

#[derive(Clone, Copy, PartialEq)]
enum Keyboard {
  Closed,
  /// Open without the key, such as on its emoji page.
  NoKey,
  Open(Place),
}

/// The button's own surface, which holds its view and hangs on the keyboard's window.
struct Surface {
  host: Global<JObject<'static>>,
  control: Global<JObject<'static>>,
}

enum State {
  Idle,
  Recording(Recorder),
  Working,
}

/// The microphone button over the keyboard's; lives on Android's main thread. Its surface is a part
/// of the keyboard's window, so the system moves and fades both as one. A touch
/// there would take the focus from the text and close the keyboard: an unseen window of the key's
/// size takes the touches instead.
struct Button {
  view: Global<JObject<'static>>,
  key: Global<JObject<'static>>,
  windows: Global<JObject<'static>>,
  surface: Option<Surface>,
  /// Runs the service's `run` later; the view's own queue waits until it has a window.
  handler: Arc<Global<JObject<'static>>>,
  face: Face,
  /// The button's side, the key's.
  size: i32,
  /// The keyboard at the last look, and when to look again.
  seen: Keyboard,
  look_at: Option<Instant>,
  /// Where the key was last, when to try the button there next, and until when.
  last: Option<Place>,
  try_at: Option<Instant>,
  try_until: Instant,
  /// Where the unseen window was put last.
  key_at: Option<Place>,
  /// The button's surface leaves the touches to what is under it.
  untouchable: bool,
  state: State,
  jobs: Sender<Job>,
  replies: Receiver<Reply>,
}

thread_local! {
  #[expect(clippy::missing_const_for_thread_local, reason = "already const; clippy misreads the macro")]
  static BUTTON: RefCell<Option<Button>> = const { RefCell::new(None) };
}

fn with_button(f: impl FnOnce(&mut Button) -> Result<()>) -> Result<()> {
  BUTTON.with_borrow_mut(|b| b.as_mut().map_or(Ok(()), f))
}

/// Whether the person has turned the service on.
pub fn is_on() -> bool {
  BUTTON.with_borrow(|b| b.is_some())
}

impl Button {
  fn new(env: &mut Env, service: &JObject) -> Result<Self> {
    let view = env.new_object(
      jni_str!("me/vladkens/wavo/Face"),
      jni_sig!("(Landroid/content/Context;)V"),
      &[service.into()],
    )?;
    call!(env, &view, "setImportantForAccessibility", "(I)V", 2)?; // NO

    let key = env.new_object(
      jni_str!("android/view/View"),
      jni_sig!("(Landroid/content/Context;)V"),
      &[service.into()],
    )?;
    call!(env, &key, "setOnClickListener", "(Landroid/view/View$OnClickListener;)V", service)?;
    let id = resource(env, service, "string", "dictate")?;
    let about = call!(env, service, "getText", "(I)Ljava/lang/CharSequence;", id)?.l()?;
    call!(env, &key, "setContentDescription", "(Ljava/lang/CharSequence;)V", &about)?;

    let name = env.new_string("window")?;
    let windows =
      call!(env, service, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &name)?
        .l()?;

    let view = env.new_global_ref(&view)?;
    let owner = env.new_global_ref(service)?;
    let handler = env.new_object(jni_str!("android/os/Handler"), jni_sig!("()V"), &[])?;
    let handler = Arc::new(env.new_global_ref(&handler)?);
    let target = Arc::clone(&handler);
    let wake = move || {
      let post = |env: &mut Env| {
        call!(env, &**target, "post", "(Ljava/lang/Runnable;)Z", &*owner).map(|_| ())
      };

      if let Err(e) = JavaVM::singleton().and_then(|vm| vm.attach_current_thread(post)) {
        log::error!("wake: {e}");
      }
    };

    let (jobs, replies) = engine::start(wake);
    Ok(Self {
      view,
      key: env.new_global_ref(&key)?,
      windows: env.new_global_ref(&windows)?,
      surface: None,
      handler,
      face: Face::new(env, service)?,
      size: 0,
      seen: Keyboard::Closed,
      look_at: None,
      last: None,
      try_at: None,
      try_until: Instant::now(),
      key_at: None,
      untouchable: false,
      state: State::Idle,
      jobs,
      replies,
    })
  }

  fn set_state(&mut self, env: &mut Env, state: State) -> Result<()> {
    self.face.look = match state {
      State::Idle => Look::Logo,
      State::Recording(_) => Look::Waves,
      State::Working => Look::Swim,
    };
    self.state = state;
    call!(env, &*self.view, "invalidate", "()V")?;
    Ok(())
  }

  // MARK: Following the keyboard

  /// The keyboard may have changed: hangs the button on it at once, then takes a second look.
  fn follow(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    let before = std::mem::replace(&mut self.seen, find_mic(env, service)?);
    let recording = matches!(self.state, State::Recording(_));

    match (before, self.seen) {
      (Keyboard::Open(old), Keyboard::Open(place)) => {
        self.attach(env, service, place)?;

        // It stood still and moves now: it is closing.
        if old != place && self.look_at.is_none() && !recording {
          self.show_key(env, false)?;
        }
      }
      (_, Keyboard::Open(place)) => {
        self.attach(env, service, place)?;
        // Most likely it opens to where it was.
        self.show_key(env, true)?;
      }
      // The key can be gone for a moment: a recording waits for the second look.
      _ if recording => {}
      (_, now) => self.hide(env, now)?,
    }

    if let Keyboard::Open(place) = self.seen {
      self.last = Some(place);
      self.try_at = None;
    } else if self.seen == Keyboard::Closed {
      self.try_until = Instant::now() + OPENING;

      if self.try_at.is_none() {
        self.try_last(env, service)?;
      }
    }

    self.look_again(env, service)
  }

  fn look_again(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    self.look_at = Some(Instant::now() + SETTLE);
    let ms = SETTLE.as_millis() as i64 + 1;
    call!(env, &**self.handler, "postDelayed", "(Ljava/lang/Runnable;J)Z", service, ms)?;
    Ok(())
  }

  /// Hangs the button where the key was last: on an opening keyboard it is there from the first
  /// frame, and a closed one ignores it.
  fn try_last(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    self.try_at = None;
    let Some(place) = self.last else { return Ok(()) };
    self.attach(env, service, place)?;

    if Instant::now() < self.try_until {
      self.try_at = Some(Instant::now() + TRY);
      let ms = TRY.as_millis() as i64 + 1;
      call!(env, &**self.handler, "postDelayed", "(Ljava/lang/Runnable;J)Z", service, ms)?;
    }

    Ok(())
  }

  /// The second look: when nothing has changed since the first, the keyboard stands still.
  fn settle(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    self.look_at = None;
    let now = find_mic(env, service)?;

    if now != self.seen {
      return self.follow(env, service);
    }

    if let Keyboard::Open(place) = now {
      self.attach(env, service, place)?;
      self.put_key(env, place)?;
      return self.show_key(env, true);
    }

    // Nobody can stop a recording without the button: drops it.
    if let State::Recording(_) = self.state {
      self.set_state(env, State::Idle)?;
    }

    self.hide(env, now)
  }

  /// Hangs the button on the keyboard's window over its key. The keyboard drops it with its own
  /// surface each time it closes.
  fn attach(&mut self, env: &mut Env, service: &JObject, place: Place) -> Result<()> {
    let side = (place.size as f32 * ROOM) as i32;
    let room = (side - place.size) / 2;

    if self.surface.is_none() {
      self.surface = Some(self.surface(env, service, side)?);
    } else if self.size != place.size
      && let Some(surface) = &self.surface
    {
      call!(env, &*surface.host, "relayout", "(II)V", side, side)?;
    }

    if self.size != place.size {
      self.size = place.size;
      call!(env, &*self.view, "invalidate", "()V")?;
    }

    let Some(surface) = &self.surface else { return Ok(()) };
    let change =
      env.new_object(jni_str!("android/view/SurfaceControl$Transaction"), jni_sig!("()V"), &[])?;
    call!(
      env,
      &change,
      "setPosition",
      "(Landroid/view/SurfaceControl;FF)Landroid/view/SurfaceControl$Transaction;",
      &*surface.control,
      (place.x - room) as f32,
      (place.y - room) as f32
    )?;
    call!(
      env,
      &change,
      "setVisibility",
      "(Landroid/view/SurfaceControl;Z)Landroid/view/SurfaceControl$Transaction;",
      &*surface.control,
      true
    )?;
    call!(env, &change, "apply", "()V")?;
    call!(
      env,
      service,
      "attachAccessibilityOverlayToWindow",
      "(ILandroid/view/SurfaceControl;)V",
      place.window,
      &*surface.control
    )?;
    Ok(())
  }

  fn surface(&self, env: &mut Env, service: &JObject, side: i32) -> Result<Surface> {
    let display =
      call!(env, &*self.windows, "getDefaultDisplay", "()Landroid/view/Display;")?.l()?;
    let token = env.new_object(jni_str!("android/os/Binder"), jni_sig!("()V"), &[])?;
    let host = env.new_object(
      jni_str!("android/view/SurfaceControlViewHost"),
      jni_sig!("(Landroid/content/Context;Landroid/view/Display;Landroid/os/IBinder;)V"),
      &[service.into(), (&display).into(), (&token).into()],
    )?;
    call!(env, &host, "setView", "(Landroid/view/View;II)V", &*self.view, side, side)?;
    let package = call!(
      env,
      &host,
      "getSurfacePackage",
      "()Landroid/view/SurfaceControlViewHost$SurfacePackage;"
    )?
    .l()?;
    let control =
      call!(env, &package, "getSurfaceControl", "()Landroid/view/SurfaceControl;")?.l()?;
    Ok(Surface { host: env.new_global_ref(&host)?, control: env.new_global_ref(&control)? })
  }

  /// Puts the unseen window over the key.
  fn put_key(&mut self, env: &mut Env, place: Place) -> Result<()> {
    if self.key_at == Some(place) {
      return Ok(());
    }

    // TYPE_ACCESSIBILITY_OVERLAY; NOT_FOCUSABLE | LAYOUT_IN_SCREEN | LAYOUT_NO_LIMITS; TRANSLUCENT
    let params = env.new_object(
      jni_str!("android/view/WindowManager$LayoutParams"),
      jni_sig!("(IIIIIII)V"),
      &[
        place.size.into(),
        place.size.into(),
        place.screen.0.into(),
        place.screen.1.into(),
        2032.into(),
        0x308.into(),
        (-3).into(),
      ],
    )?;
    env.set_field(&params, jni_str!("gravity"), jni_sig!("I"), 51.into())?; // TOP | LEFT
    env.set_field(&params, jni_str!("layoutInDisplayCutoutMode"), jni_sig!("I"), 3.into())?;
    call!(env, &params, "setFitInsetsTypes", "(I)V", 0)?;

    if self.key_at.is_none() {
      call!(
        env,
        &*self.windows,
        "addView",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &*self.key,
        &params
      )?;
    } else {
      call!(
        env,
        &*self.windows,
        "updateViewLayout",
        "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V",
        &*self.key,
        &params
      )?;
    }

    self.key_at = Some(place);
    Ok(())
  }

  fn show_key(&self, env: &mut Env, shown: bool) -> Result<()> {
    call!(env, &*self.key, "setVisibility", "(I)V", if shown { 0 } else { GONE })?;
    Ok(())
  }

  /// Takes no more touches; a keyboard that closes takes the button along by itself.
  fn hide(&mut self, env: &mut Env, keyboard: Keyboard) -> Result<()> {
    self.show_key(env, false)?;

    if keyboard == Keyboard::Closed {
      return Ok(());
    }

    let Some(surface) = &self.surface else { return Ok(()) };
    let change =
      env.new_object(jni_str!("android/view/SurfaceControl$Transaction"), jni_sig!("()V"), &[])?;
    call!(
      env,
      &change,
      "setVisibility",
      "(Landroid/view/SurfaceControl;Z)Landroid/view/SurfaceControl$Transaction;",
      &*surface.control,
      false
    )?;
    call!(env, &change, "apply", "()V")?;
    Ok(())
  }

  // MARK: Dictating

  fn click(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    call!(env, &*self.key, "performHapticFeedback", "(I)Z", 1)?; // VIRTUAL_KEY

    match std::mem::replace(&mut self.state, State::Working) {
      State::Idle if !has_mic(env, service)? || models::chosen().is_none() => {
        self.state = State::Idle;
        open_setup(env, service)
      }
      State::Idle => {
        let _ = self.jobs.send(Job::Load);
        let recorder = Recorder::start(self.jobs.clone());
        self.set_state(env, State::Recording(recorder))
      }
      State::Recording(recorder) => {
        recorder.finish();
        self.set_state(env, State::Working)
      }
      State::Working => Ok(()),
    }
  }

  fn run(&mut self, env: &mut Env, service: &JObject) -> Result<()> {
    if self.look_at.is_some_and(|at| at <= Instant::now()) {
      self.settle(env, service)?;
    }

    if self.try_at.is_some_and(|at| at <= Instant::now()) {
      self.try_last(env, service)?;
    }

    let Ok(reply) = self.replies.try_recv() else {
      return Ok(());
    };
    self.set_state(env, State::Idle)?;

    match reply {
      Ok(text) if text.is_empty() => Ok(()),
      Ok(text) => insert(env, service, &text),
      Err(e) => toast(env, service, &e),
    }
  }

  fn draw(&mut self, env: &mut Env, canvas: &JObject) -> Result<()> {
    if !self.untouchable {
      self.pass_touches(env)?;
    }

    let level = if let State::Recording(r) = &self.state { r.level() } else { 0.0 };

    if self.face.draw(env, canvas, self.size as f32, level)? {
      call!(env, &*self.view, "postInvalidateOnAnimation", "()V")?;
    }

    Ok(())
  }

  fn pass_touches(&mut self, env: &mut Env) -> Result<()> {
    let surface =
      call!(env, &*self.view, "getRootSurfaceControl", "()Landroid/view/AttachedSurfaceControl;")?
        .l()?;

    if surface.is_null() {
      return Ok(());
    }

    let region = env.new_object(jni_str!("android/graphics/Region"), jni_sig!("()V"), &[])?;
    call!(env, &surface, "setTouchableRegion", "(Landroid/graphics/Region;)V", &region)?;
    self.untouchable = true;
    Ok(())
  }
}

/// Types `message` at the cursor of the focused field, after a space when it follows a word.
fn insert(env: &mut Env, service: &JObject, message: &str) -> Result<()> {
  let method =
    call!(env, service, "getInputMethod", "()Landroid/accessibilityservice/InputMethod;")?.l()?;
  let field = call!(
    env,
    &method,
    "getCurrentInputConnection",
    "()Landroid/accessibilityservice/InputMethod$AccessibilityInputConnection;"
  )?
  .l()?;

  if field.is_null() {
    return toast(env, service, message);
  }

  let around = call!(
    env,
    &field,
    "getSurroundingText",
    "(III)Landroid/view/inputmethod/SurroundingText;",
    1,
    0,
    0
  )?
  .l()?;
  let mut before = String::new();

  if !around.is_null() {
    let chars = call!(env, &around, "getText", "()Ljava/lang/CharSequence;")?.l()?;
    before = text(env, &chars)?;
  }

  let space = before.chars().last().is_some_and(|c| !c.is_whitespace());
  let message = if space { format!(" {message}") } else { message.to_string() };
  let message = env.new_string(message)?;
  call!(
    env,
    &field,
    "commitText",
    "(Ljava/lang/CharSequence;ILandroid/view/inputmethod/TextAttribute;)V",
    &message,
    1,
    &JObject::null()
  )?;
  Ok(())
}

// MARK: Keyboard

/// Looks for the keyboard and its own microphone key.
fn find_mic(env: &mut Env, service: &JObject) -> Result<Keyboard> {
  let windows = call!(env, service, "getWindows", "()Ljava/util/List;")?.l()?;

  for i in 0..call!(env, &windows, "size", "()I")?.i()? {
    let window = call!(env, &windows, "get", "(I)Ljava/lang/Object;", i)?.l()?;

    // TYPE_INPUT_METHOD
    if call!(env, &window, "getType", "()I")?.i()? != 2 {
      continue;
    }

    let root =
      call!(env, &window, "getRoot", "()Landroid/view/accessibility/AccessibilityNodeInfo;")?
        .l()?;

    if root.is_null() {
      continue;
    }

    let id = env.new_string(GBOARD_MIC)?;
    let nodes = call!(
      env,
      &root,
      "findAccessibilityNodeInfosByViewId",
      "(Ljava/lang/String;)Ljava/util/List;",
      &id
    )?
    .l()?;

    if call!(env, &nodes, "isEmpty", "()Z")?.z()? {
      return Ok(Keyboard::NoKey);
    }

    let node = call!(env, &nodes, "get", "(I)Ljava/lang/Object;", 0)?.l()?;
    let rect = env.new_object(jni_str!("android/graphics/Rect"), jni_sig!("()V"), &[])?;
    call!(env, &node, "getBoundsInScreen", "(Landroid/graphics/Rect;)V", &rect)?;
    let screen_x = call!(env, &rect, "centerX", "()I")?.i()?;
    let screen_y = call!(env, &rect, "centerY", "()I")?.i()?;
    call!(env, &node, "getBoundsInWindow", "(Landroid/graphics/Rect;)V", &rect)?;

    let x = call!(env, &rect, "centerX", "()I")?.i()?;
    let y = call!(env, &rect, "centerY", "()I")?.i()?;
    let w = call!(env, &rect, "width", "()I")?.i()?;
    let size = w.min(call!(env, &rect, "height", "()I")?.i()?);
    let window = call!(env, &window, "getId", "()I")?.i()?;
    let half = size / 2;
    let screen = (screen_x - half, screen_y - half);
    return Ok(Keyboard::Open(Place { window, x: x - half, y: y - half, size, screen }));
  }

  Ok(Keyboard::Closed)
}

// MARK: Native methods of Mic.java and Face.java

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_onServiceConnected(env: EnvUnowned, this: JObject) {
  native(env, |env| {
    models::init(files_dir(env, &this)?);
    let button = Button::new(env, &this)?;
    BUTTON.set(Some(button));
    with_button(|b| b.follow(env, &this))
  })
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_onAccessibilityEvent(
  env: EnvUnowned,
  this: JObject,
  _event: JObject,
) {
  native(env, |env| with_button(|b| b.follow(env, &this)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_onInterrupt(_env: EnvUnowned, _this: JObject) {}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_onDestroy(env: EnvUnowned, _this: JObject) {
  native(env, |env| {
    let Some(b) = BUTTON.take() else { return Ok(()) };

    if b.key_at.is_some() {
      call!(env, &*b.windows, "removeView", "(Landroid/view/View;)V", &*b.key)?;
    }

    if let Some(surface) = &b.surface {
      call!(env, &*surface.host, "release", "()V")?;
    }

    Ok(())
  })
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_onClick(env: EnvUnowned, this: JObject, _v: JObject) {
  native(env, |env| with_button(|b| b.click(env, &this)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Mic_run(env: EnvUnowned, this: JObject) {
  native(env, |env| with_button(|b| b.run(env, &this)))
}

#[unsafe(no_mangle)]
extern "system" fn Java_me_vladkens_wavo_Face_onDraw(env: EnvUnowned, _this: JObject, to: JObject) {
  native(env, |env| with_button(|b| b.draw(env, &to)))
}
