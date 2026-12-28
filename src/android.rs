// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk
use jni::errors::{LogErrorAndDefault, Result};
use jni::objects::{JObject, JString};
use jni::{Env, EnvUnowned, jni_sig, jni_str};

const MIC_PERMISSION: &str = "android.permission.RECORD_AUDIO";
pub const GONE: i32 = 8;

/// Calls a Java method by its name and signature.
macro_rules! call {
  ($env:expr, $obj:expr, $name:literal, $sig:literal $(, $arg:expr)* $(,)?) => {
    $env.call_method($obj, jni::jni_str!($name), jni::jni_sig!($sig), &[$($arg.into()),*])
  };
}

/// Runs the body of a native method and logs what fails in it.
pub fn native<'l>(mut env: EnvUnowned<'l>, f: impl FnOnce(&mut Env<'l>) -> Result<()>) {
  let config = android_logger::Config::default().with_tag("wavo");
  android_logger::init_once(config.with_max_level(log::LevelFilter::Info));
  env.with_env(f).resolve::<LogErrorAndDefault>()
}

/// `toString()` of an object, empty for `null`.
pub fn text(env: &mut Env, obj: &JObject) -> Result<String> {
  if obj.is_null() {
    return Ok(String::new());
  }

  let text = call!(env, obj, "toString", "()Ljava/lang/String;")?.l()?;
  let text = env.cast_local::<JString>(text)?;
  text.try_to_string(env)
}

/// The number of a resource, such as `drawable/mic`.
pub fn resource(env: &mut Env, context: &JObject, kind: &str, name: &str) -> Result<i32> {
  let res = call!(env, context, "getResources", "()Landroid/content/res/Resources;")?.l()?;
  let package = call!(env, context, "getPackageName", "()Ljava/lang/String;")?.l()?;
  let name = env.new_string(name)?;
  let kind = env.new_string(kind)?;
  let id = call!(
    env,
    &res,
    "getIdentifier",
    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
    &name,
    &kind,
    &package
  )?;
  id.i()
}

/// The folder of the app's own files.
pub fn files_dir(env: &mut Env, context: &JObject) -> Result<String> {
  let dir = call!(env, context, "getFilesDir", "()Ljava/io/File;")?.l()?;
  text(env, &dir)
}

pub fn has_mic(env: &mut Env, context: &JObject) -> Result<bool> {
  let name = env.new_string(MIC_PERMISSION)?;
  Ok(call!(env, context, "checkSelfPermission", "(Ljava/lang/String;)I", &name)?.i()? == 0)
}

pub fn ask_mic(env: &mut Env, activity: &JObject) -> Result<()> {
  let name = env.new_string(MIC_PERMISSION)?;
  let names = env.new_object_array(1, jni_str!("java/lang/String"), &name)?;
  call!(env, activity, "requestPermissions", "([Ljava/lang/String;I)V", &names, 0)?;
  Ok(())
}

pub fn open_accessibility(env: &mut Env, activity: &JObject) -> Result<()> {
  let action = env.new_string("android.settings.ACCESSIBILITY_SETTINGS")?;
  let intent = env.new_object(
    jni_str!("android/content/Intent"),
    jni_sig!("(Ljava/lang/String;)V"),
    &[(&action).into()],
  )?;
  call!(env, activity, "startActivity", "(Landroid/content/Intent;)V", &intent)?;
  Ok(())
}

pub fn open_setup(env: &mut Env, service: &JObject) -> Result<()> {
  let package = call!(env, service, "getPackageName", "()Ljava/lang/String;")?.l()?;
  let manager =
    call!(env, service, "getPackageManager", "()Landroid/content/pm/PackageManager;")?.l()?;
  let intent = call!(
    env,
    &manager,
    "getLaunchIntentForPackage",
    "(Ljava/lang/String;)Landroid/content/Intent;",
    &package
  )?
  .l()?;
  call!(env, service, "startActivity", "(Landroid/content/Intent;)V", &intent)?;
  Ok(())
}

pub fn open_link(env: &mut Env, activity: &JObject, link: &str) -> Result<()> {
  let link = env.new_string(link)?;
  let sig = jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;");
  let uri = env
    .call_static_method(jni_str!("android/net/Uri"), jni_str!("parse"), sig, &[(&link).into()])?
    .l()?;
  let action = env.new_string("android.intent.action.VIEW")?;
  let intent = env.new_object(
    jni_str!("android/content/Intent"),
    jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
    &[(&action).into(), (&uri).into()],
  )?;
  call!(env, activity, "startActivity", "(Landroid/content/Intent;)V", &intent)?;
  Ok(())
}

pub fn toast(env: &mut Env, service: &JObject, message: &str) -> Result<()> {
  log::warn!("{message}");
  let message = env.new_string(message)?;
  let toast = env
    .call_static_method(
      jni_str!("android/widget/Toast"),
      jni_str!("makeText"),
      jni_sig!("(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;"),
      &[service.into(), (&message).into(), 1.into()],
    )?
    .l()?;
  call!(env, &toast, "show", "()V")?;
  Ok(())
}
