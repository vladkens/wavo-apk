# Wavo for Android

Dictation in place of Gboard's microphone, in Rust over JNI on [wavo](https://github.com/vladkens/wavo). `make check` is the lint, `make apk` the build, without Gradle.

## Code

- All logic is in `src/`; the classes in `android/java/` only declare native methods, as Android starts components by their Java class.
- `button.rs` follows the keyboard: the button's surface hangs on Gboard's own window, so both move as one. A tap on that surface would take the focus and close the keyboard, so an unseen window over the key takes the taps.
- `models.rs` offers every speech model of `wavo::hub::MODELS`; never cut the list.
- Every text is in both `values/strings.xml` and `values-ru/strings.xml`.
- Change dependencies only with `cargo add` / `cargo remove` / `cargo upgrade`.
- Start every `.rs` and `.java` file with `// Copyright (c) vladkens | MIT License | https://github.com/vladkens/wavo-apk`.

## Testing

- Use an emulator with the `system-images;android-36;google_apis;arm64-v8a` image: it has Gboard.
- `uiautomator dump` turns accessibility services off for a while, and the button with them.
- After a change to the button, record the screen while the keyboard opens and closes, and look at the frames.

## Workflow

- A commit is one short lowercase line, no body.
