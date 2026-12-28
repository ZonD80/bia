#!/usr/bin/env bash
# bia phone connect: the Rust link (installers/bia-phone-link), its Kotlin bindings and the APK.
#   ./build.sh           a debug APK for testing with adb
#   ./build.sh release   signed with bia deploy's key: installers/dist/android/bia-phone-connect-<version>.apk
set -euo pipefail
. "$(cd "$(dirname "${BASH_SOURCE[0]}")/../android" && pwd)/build-common.sh"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
setup_java
setup_sdk
[[ -f "$HERE/local.properties" ]] || echo "sdk.dir=$ANDROID_HOME" > "$HERE/local.properties"
command -v cargo-ndk >/dev/null || die "cargo-ndk missing: cargo install cargo-ndk"
rm -rf "$HERE/app/src/main/jniLibs" "$HERE/app/src/main/java/uniffi"
cd "$REPO"
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$REPO=/bia" \
    cargo ndk -t arm64-v8a -P 26 -o "$HERE/app/src/main/jniLibs" build --profile release-mobile -p bia-phone-link --lib
# a program, not a library: under this name Android unpacks it where root can run it
"$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android26-clang -O2 -Wall -s \
    -o "$HERE/app/src/main/jniLibs/arm64-v8a/libbiacall.so" "$HERE/native/callaudio.c"
ext=so; [[ "$(uname)" == Darwin ]] && ext=dylib
cargo build -q -p bia-phone-link --lib
cargo run -q -p bia-phone-link --features bindgen --bin phone-uniffi-bindgen -- generate \
    --library "$REPO/target/debug/libbia_phone_link.$ext" --language kotlin --no-format --out-dir "$HERE/app/src/main/java"
cd "$HERE"
if [[ "${1:-}" == release ]]; then
    check_signing
    ./gradlew -q assembleRelease
    mkdir -p "$DIST"
    OUT="$DIST/bia-phone-connect-$VERSION.apk"
    cp -f app/build/outputs/apk/release/app-release.apk "$OUT"
else
    ./gradlew -q assembleDebug
    OUT="$HERE/app/build/outputs/apk/debug/app-debug.apk"
fi
ls -lh "$OUT"
