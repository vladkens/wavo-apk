.PHONY: prepare check build apk install dist pack clean

LINT := uv run --script https://raw.githubusercontent.com/vladkens/lint/main/rust.py
HOST := $(shell uname -s | tr A-Z a-z)-x86_64
SDK := $(or $(ANDROID_HOME),$(HOME)/Library/Android/sdk)
NDK := $(SDK)/ndk/29.0.14206865/toolchains/llvm/prebuilt/$(HOST)/bin
TOOLS := $(SDK)/build-tools/36.0.0
JAR := $(SDK)/platforms/android-36/android.jar
KEY := $(HOME)/.android/debug.keystore
TARGET := aarch64-linux-android
CARGO_FLAGS := --release --locked --target $(TARGET)
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# 1.2.3 is 10203: Android updates only to a higher number.
CODE := $(shell echo $(VERSION) | awk -F'[.-]' '{ print $$1 * 10000 + $$2 * 100 + $$3 }')
OUT := target/apk
APK := target/wavo.apk
export JAVA_HOME ?= /opt/homebrew/opt/openjdk@17
export PATH := $(JAVA_HOME)/bin:$(PATH)
# ring, under the model downloads, compiles some C.
export CC_aarch64_linux_android := $(NDK)/$(TARGET)34-clang
export AR_aarch64_linux_android := $(NDK)/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER := $(NDK)/$(TARGET)34-clang

prepare:
	cargo +nightly fmt
	$(LINT) fix

check:
	cargo +nightly fmt --check
	cargo clippy $(CARGO_FLAGS) -- -D warnings
	$(LINT)

build:
	cargo build $(CARGO_FLAGS)

# LINK: more flags for aapt2 link.
$(OUT)/unsigned.apk: build
	rm -rf $(OUT) && mkdir -p $(OUT)/lib/arm64-v8a $(OUT)/classes
	$(TOOLS)/aapt2 compile --dir android/res -o $(OUT)/res.zip
	$(TOOLS)/aapt2 link -I $(JAR) --manifest android/AndroidManifest.xml --java $(OUT)/gen \
	  --min-sdk-version 34 --target-sdk-version 36 --version-code $(CODE) \
	  --version-name $(VERSION) $(LINK) -o $(OUT)/wavo.zip $(OUT)/res.zip
	javac -Xlint:-options --release 17 -cp $(JAR) -d $(OUT)/classes android/java/*.java \
	  $(OUT)/gen/me/vladkens/wavo/R.java
	$(TOOLS)/d8 --release --min-api 34 --lib $(JAR) --output $(OUT) \
	  $(OUT)/classes/me/vladkens/wavo/*.class
	$(NDK)/llvm-strip -o $(OUT)/lib/arm64-v8a/libwavo_apk.so \
	  target/$(TARGET)/release/libwavo_apk.so
	cd $(OUT) && zip -q -0 wavo.zip classes.dex lib/arm64-v8a/libwavo_apk.so
	$(TOOLS)/zipalign -f -P 16 4 $(OUT)/wavo.zip $@

apk: LINK := --debug-mode
apk: $(OUT)/unsigned.apk # target/wavo.apk, signed with this machine's debug key
	test -f $(KEY) || keytool -genkeypair -keystore $(KEY) -storepass android -alias androiddebugkey \
	  -keyalg RSA -validity 10000 -dname "CN=Android Debug"
	$(TOOLS)/apksigner sign --ks $(KEY) --ks-pass pass:android --out $(APK) $<
	ls -lh $(APK)

install: apk
	adb install -r $(APK)

dist: $(OUT)/unsigned.apk # the unsigned APK in target/distrib, for CI (vladkens/actions/rust-build)
	mkdir -p target/distrib
	cp $< target/distrib/Wavo-dev-android-arm64.apk

pack: # signs target/distrib's APK with env's ANDROID_KEY, a PKCS #12 in base64
	umask 077 && echo "$$ANDROID_KEY" | base64 -d > target/key.p12
	$(TOOLS)/apksigner sign --ks target/key.p12 --ks-pass env:ANDROID_KEY_PASSWORD \
	  target/distrib/*.apk; code=$$?; rm -f target/key.p12; exit $$code
	rm -f target/distrib/*.idsig

clean:
	cargo clean
