// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use std::f32::consts::TAU;
use std::time::Instant;

use jni::errors::Result;
use jni::objects::JObject;
use jni::refs::Global;
use jni::{Env, jni_sig, jni_str};

use crate::android::resource;

/// Side of the square the waves stay in, over the button's.
pub const ROOM: f32 = 2.4;
/// The app icon's gradient, from its top left to its bottom right.
const COLORS: [i32; 5] = [0xff5cb8, 0xe03cf5, 0x6a50ff, 0x1e86fa, 0x2fd4ff];
const WHITE: i32 = 0xff_ffff;
/// Points of a wave's outline, joined by curves.
const POINTS: usize = 28;

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
  Logo,
  Waves,
  Swim,
}

/// Draws the button: the app's icon, which turns into a stop sign with waves of the voice around
/// it, then swims inside a running arc until the text is there. Each part eases toward its target
/// on every frame.
pub struct Face {
  paint: Global<JObject<'static>>,
  /// Paints the arc's line.
  line: Global<JObject<'static>>,
  path: Global<JObject<'static>>,
  logo: Global<JObject<'static>>,
  /// The gradients of the button and of the waves, and the button's size they were made for.
  shaders: [Global<JObject<'static>>; 2],
  made_for: f32,
  pub look: Look,
  /// 0 to 1: the stop sign is in, the logo swims.
  stop: f32,
  swim: f32,
  /// The voice's loudness, eased, and how far the waves have turned.
  loud: f32,
  turn: f32,
  /// Degrees the gradient and the arc have run, back to 0 at rest.
  spin: f32,
  start: Instant,
  last: Instant,
}

impl Face {
  pub fn new(env: &mut Env, context: &JObject) -> Result<Self> {
    // ANTI_ALIAS_FLAG
    let paint =
      env.new_object(jni_str!("android/graphics/Paint"), jni_sig!("(I)V"), &[1.into()])?;
    let line = env.new_object(jni_str!("android/graphics/Paint"), jni_sig!("(I)V"), &[1.into()])?;

    let class = jni_str!("android/graphics/Paint$Style");
    let sig = jni_sig!("Landroid/graphics/Paint$Style;");
    let stroke = env.get_static_field(class, jni_str!("STROKE"), sig)?.l()?;
    call!(env, &line, "setStyle", "(Landroid/graphics/Paint$Style;)V", &stroke)?;
    let class = jni_str!("android/graphics/Paint$Cap");
    let sig = jni_sig!("Landroid/graphics/Paint$Cap;");
    let round = env.get_static_field(class, jni_str!("ROUND"), sig)?.l()?;
    call!(env, &line, "setStrokeCap", "(Landroid/graphics/Paint$Cap;)V", &round)?;

    let path = env.new_object(jni_str!("android/graphics/Path"), jni_sig!("()V"), &[])?;
    let id = resource(env, context, "drawable", "icon_mark")?;
    let logo =
      call!(env, context, "getDrawable", "(I)Landroid/graphics/drawable/Drawable;", id)?.l()?;
    let now = Instant::now();

    Ok(Self {
      paint: env.new_global_ref(&paint)?,
      line: env.new_global_ref(&line)?,
      path: env.new_global_ref(&path)?,
      logo: env.new_global_ref(&logo)?,
      shaders: [Global::null(), Global::null()],
      made_for: 0.0,
      look: Look::Logo,
      stop: 0.0,
      swim: 0.0,
      spin: 0.0,
      loud: 0.0,
      turn: 0.0,
      start: now,
      last: now,
    })
  }

  /// Draws a frame of a button of `size` pixels and tells whether another one has to follow.
  pub fn draw(&mut self, env: &mut Env, canvas: &JObject, size: f32, level: f32) -> Result<bool> {
    let now = Instant::now();
    let dt = now.duration_since(self.last).as_secs_f32().min(0.05);
    let ease = |speed: f32| 1.0 - (-speed * dt).exp();
    let time = now.duration_since(self.start).as_secs_f32();
    self.last = now;

    let want = |on: bool| if on { 1.0 } else { 0.0 };
    let mut moving = self.look != Look::Logo;
    let targets = [
      (&mut self.stop, want(self.look == Look::Waves)),
      (&mut self.swim, want(self.look == Look::Swim)),
    ];

    for (x, target) in targets {
      *x += (target - *x) * ease(18.0);

      if (target - *x).abs() < 0.005 {
        *x = target;
      } else {
        moving = true;
      }
    }

    // Up at once with the voice, down softly after it.
    self.loud += (level - self.loud) * ease(if level > self.loud { 16.0 } else { 6.0 });
    self.turn += dt * (1.0 + 5.0 * self.loud);

    if self.look == Look::Swim {
      self.spin = (self.spin + dt * 420.0) % 360.0;
    } else if self.spin > 0.0 {
      // On to the full turn, never back.
      self.spin += (360.0 - self.spin) * ease(12.0);
      moving = true;

      if self.spin > 359.0 {
        self.spin = 0.0;
      }
    }

    let mid = size * ROOM / 2.0;
    let r = size * 0.46;

    if self.made_for != size {
      self.shaders = [gradient(env, mid, size * 0.46)?, gradient(env, mid, mid * 0.8)?];
      self.made_for = size;
    }

    if self.stop > 0.0 {
      for (layer, alpha) in [(0, 0.45), (1, 0.65)] {
        self.wave(env, mid, r, layer)?;
        self.set_paint(env, Some(1), 0, alpha * self.stop)?;
        call!(
          env,
          canvas,
          "drawPath",
          "(Landroid/graphics/Path;Landroid/graphics/Paint;)V",
          &*self.path,
          &*self.paint
        )?;
      }
    }

    call!(env, canvas, "save", "()I")?;
    call!(env, canvas, "rotate", "(FFF)V", self.spin, mid, mid)?;
    self.set_paint(env, Some(0), 0, 1.0)?;
    self.round(env, canvas, [mid, mid], r, r)?;

    if self.swim > 0.0 {
      self.arc(env, canvas, mid, r, time)?;
    }

    call!(env, canvas, "restore", "()V")?;

    let logo = 1.0 - self.stop;
    // The mark is 59 of its drawing's 108 dp wide.
    let half = r * 1.46 * (0.7 + 0.3 * logo);
    let [from, to] = [mid - half, mid + half].map(|x| x.round() as i32);
    let rock = self.swim * 11.0 * (time * 8.0).sin();
    let bob = self.swim * r * 0.09 * (time * 16.0).cos();
    call!(env, canvas, "save", "()I")?;
    call!(env, canvas, "translate", "(FF)V", 0.0f32, bob)?;
    call!(env, canvas, "rotate", "(FFF)V", rock, mid, mid)?;
    call!(env, &*self.logo, "setAlpha", "(I)V", (logo * 255.0) as i32)?;
    call!(env, &*self.logo, "setBounds", "(IIII)V", from, from, to, to)?;
    call!(env, &*self.logo, "draw", "(Landroid/graphics/Canvas;)V", canvas)?;
    call!(env, canvas, "restore", "()V")?;

    if self.stop > 0.0 {
      self.set_paint(env, None, WHITE, self.stop)?;
      self.round(env, canvas, [mid, mid], r * 0.34 * self.stop, r * 0.1)?;
    }

    Ok(moving)
  }

  /// The arc around the button: it closes in from where the waves were, and breathes as it runs.
  fn arc(&self, env: &mut Env, canvas: &JObject, mid: f32, r: f32, time: f32) -> Result<()> {
    let r = r * (1.5 - 0.37 * self.swim);
    let sweep = 150.0 + 70.0 * (time * 5.0).sin();
    let shader = &*self.shaders[1];
    let color = ((self.swim * 255.0) as i32) << 24;
    call!(
      env,
      &*self.line,
      "setShader",
      "(Landroid/graphics/Shader;)Landroid/graphics/Shader;",
      shader
    )?;
    call!(env, &*self.line, "setColor", "(I)V", color)?;
    call!(env, &*self.line, "setStrokeWidth", "(F)V", r * 0.08)?;
    call!(
      env,
      canvas,
      "drawArc",
      "(FFFFFFZLandroid/graphics/Paint;)V",
      mid - r,
      mid - r,
      mid + r,
      mid + r,
      -90.0f32,
      sweep,
      false,
      &*self.line
    )?;
    Ok(())
  }

  /// Puts a wave's outline into the path: a circle in silence, bigger and less even with a louder
  /// voice. The two layers turn against each other. After alternative-voice-button's blob:
  /// https://github.com/gvaberage/alternative-voice-button
  fn wave(&self, env: &mut Env, mid: f32, r: f32, layer: usize) -> Result<()> {
    let way = if layer == 0 { 1.0 } else { -1.0 };
    let grow = if layer == 0 { 0.9 } else { 0.5 };
    let at = |i: usize| {
      let a = TAU * (i % POINTS) as f32 / POINTS as f32;
      let bend = 0.55 * (2.0 * a + way * self.turn).sin()
        + 0.45 * (3.0 * a - way * self.turn * 1.4 + layer as f32 * 2.0).sin();
      let size = (1.06 + grow * self.loud) * (1.0 + (0.03 + 0.17 * self.loud) * bend);
      let r = r * (1.0 + (size - 1.0) * self.stop);
      (mid + r * a.cos(), mid + r * a.sin())
    };
    let between = |a: (f32, f32), b: (f32, f32)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);

    call!(env, &*self.path, "rewind", "()V")?;
    let start = between(at(0), at(1));
    call!(env, &*self.path, "moveTo", "(FF)V", start.0, start.1)?;

    for i in 1..=POINTS {
      let (bend, end) = (at(i), between(at(i), at(i + 1)));
      call!(env, &*self.path, "quadTo", "(FFFF)V", bend.0, bend.1, end.0, end.1)?;
    }

    call!(env, &*self.path, "close", "()V")?;
    Ok(())
  }

  /// Paints next with a gradient, or else with a color.
  fn set_paint(&self, env: &mut Env, shader: Option<usize>, rgb: i32, alpha: f32) -> Result<()> {
    let null = JObject::null();
    let shader = shader.map_or(&null, |i| &*self.shaders[i]);
    let color = rgb | (((alpha * 255.0) as i32) << 24);
    call!(
      env,
      &*self.paint,
      "setShader",
      "(Landroid/graphics/Shader;)Landroid/graphics/Shader;",
      shader
    )?;
    call!(env, &*self.paint, "setColor", "(I)V", color)?;
    Ok(())
  }

  /// A square around `center`, `half` to each side, with corners of `radius`.
  fn round(
    &self,
    env: &mut Env,
    canvas: &JObject,
    [x, y]: [f32; 2],
    half: f32,
    radius: f32,
  ) -> Result<()> {
    call!(
      env,
      canvas,
      "drawRoundRect",
      "(FFFFFFLandroid/graphics/Paint;)V",
      x - half,
      y - half,
      x + half,
      y + half,
      radius,
      radius,
      &*self.paint
    )?;
    Ok(())
  }
}

/// The icon's gradient over a circle of radius `r` around `mid`.
fn gradient(env: &mut Env, mid: f32, r: f32) -> Result<Global<JObject<'static>>> {
  let colors = env.new_int_array(COLORS.len())?;
  colors.set_region(env, 0, &COLORS.map(|x| x | (0xff << 24)))?;
  let class = jni_str!("android/graphics/Shader$TileMode");
  let clamp = env.get_static_field(
    class,
    jni_str!("CLAMP"),
    jni_sig!("Landroid/graphics/Shader$TileMode;"),
  )?;
  let clamp = clamp.l()?;
  let (from, to) = (mid - r * 0.72, mid + r * 0.72);
  let shader = env.new_object(
    jni_str!("android/graphics/LinearGradient"),
    jni_sig!("(FFFF[I[FLandroid/graphics/Shader$TileMode;)V"),
    &[
      from.into(),
      from.into(),
      to.into(),
      to.into(),
      (&colors).into(),
      (&JObject::null()).into(),
      (&clamp).into(),
    ],
  )?;
  env.new_global_ref(&shader)
}
