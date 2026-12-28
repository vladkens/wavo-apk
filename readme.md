<div align="center">

<img src="assets/logo.png" alt="Wavo" width="600" />

**Your own voice typing in Gboard, offline**

[<img src="https://badges.ws/github/release/vladkens/wavo-apk" alt="version" />](https://github.com/vladkens/wavo-apk/releases)
[<img src="https://badges.ws/badge/-/Android%2014%2B/3ddc84?logo=android&label" alt="Android 14+" />](#-installation)
[<img src="https://badges.ws/github/license/vladkens/wavo-apk" alt="license" />](https://github.com/vladkens/wavo-apk/blob/main/LICENSE)
[<img src="https://badges.ws/badge/follow-@uid127-black" alt="follow @uid127" />](https://x.com/uid127)
[<img src="https://badges.ws/badge/-/buy%20me%20a%20coffee/ff813f?icon=buymeacoffee&label" alt="donate" />](https://buymeacoffee.com/vladkens)

</div>

Wavo puts its own button over Gboard's microphone. Tap it, speak, tap again, and the text lands at the cursor, in any app. Speech is recognized **on the phone**: no account, no cloud, and your voice never leaves it.

<div align="center">
<img src="assets/screens.png" alt="Wavo's list of models, and its button in Gboard while it records" width="640" />
</div>

## 🌟 Features

- ⌨️ **Stays in Gboard**: your keyboard, layouts and suggestions, with another microphone
- 🔒 **Fully local**: only the model is downloaded, once
- ⚡ **Fast**: a 4 s phrase becomes text in 0.8 s on a Nothing Phone (2a) Plus
- 🧠 33 models: GigaAM, Parakeet, Whisper, Moonshine, Cohere and Qwen, from 35 MB
- 🌍 100 languages: pick yours, and the best models for it come first
- 🎙️ Waves around the button follow your voice
- 🪶 A 10 MB app in Rust, on [wavo](https://github.com/vladkens/wavo)'s engine

Requires Android 14 or later, a 64-bit ARM phone and Gboard.

## 📥 Installation

1. Download the APK from the [latest release](https://github.com/vladkens/wavo-apk/releases/latest) on the phone and open it.
2. Open Wavo, allow the microphone and turn Wavo on in the accessibility settings.
3. Choose your language and tap the recommended model to download it.

Android may block the accessibility switch for an app from outside Google Play. Then open Settings › Apps › Wavo › ⋮ › **Allow restricted settings** and try again.

For updates, add this repository to [Obtainium](https://github.com/ImranR98/Obtainium).

<details>
<summary>Build from the sources</summary>

On a Mac, with the Android SDK in `~/Library/Android/sdk`, where Android Studio puts it:

```sh
brew install openjdk@17
rustup target add aarch64-linux-android
sdkmanager "platforms;android-36" "build-tools;36.0.0" "ndk;29.0.14206865"
make install   # builds target/wavo.apk and installs it on the connected phone
```

</details>

## 🚀 Usage

Open the keyboard in any app and tap Wavo's button. Speak, then tap it again: the text lands at the cursor. Closing the keyboard drops the recording.

**Which model?** For Russian, take GigaAM v4, 255 MB. For several European languages, Parakeet Ultra. [All models compared](https://github.com/vladkens/wavo/blob/main/docs/models.md).

Wavo uses the accessibility service only to place its button over the keyboard and to type the text.

## 🔍 See also

- [wavo-app](https://github.com/vladkens/wavo-app): Wavo for macOS, Windows and Linux
- [wavo](https://github.com/vladkens/wavo): the speech-to-text engine, a library and a CLI

## 🤝 Contributing

Pull requests are welcome, including ones made with agents: point yours at [AGENTS.md](AGENTS.md).

## 📝 License

Distributed under the [MIT License](LICENSE).
