#!/usr/bin/env bash
# Builds the Android app: Rust library + android/java -> signed APK.
#   ANDROID_HOME, ANDROID_NDK_HOME must be set. Output: $1 (default tp-7.apk in the repo root).
#   SKIP_NATIVE=<dir with arm64-v8a libs> packages ready-made libraries (used to test the packaging alone).
#
# Signing (private release key preferred):
#   KEYSTORE              path to .keystore / .jks / .p12  (default: android-overrides/debug.keystore)
#   KEYSTORE_PASSWORD     store password                  (default: android)
#   KEY_ALIAS             key alias                       (default: androiddebugkey)
#   KEY_PASSWORD          key password                    (default: KEYSTORE_PASSWORD)
# CI sets these from GitHub secrets — see android/SIGNING.md.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=$(realpath -m "${1:-$ROOT/tp-7.apk}")
BT=${BUILD_TOOLS:-$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)}
JAR=${ANDROID_JAR:-$ANDROID_HOME/platforms/android-34/android.jar}
KS=${KEYSTORE:-$ROOT/android-overrides/debug.keystore}
KS_PASS=${KEYSTORE_PASSWORD:-android}
KEY_ALIAS=${KEY_ALIAS:-androiddebugkey}
KEY_PASS=${KEY_PASSWORD:-$KS_PASS}
RES=$ROOT/rust/tp7-mobile-app/android-res
# ABI=x86_64 builds for an emulator; releases are arm64
ABI=${ABI:-arm64-v8a}
case $ABI in
  arm64-v8a) TRIPLE=aarch64-linux-android ;;
  x86_64) TRIPLE=x86_64-linux-android ;;
  *) echo "unsupported ABI $ABI" >&2; exit 1 ;;
esac
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
mkdir -p "$W/lib/$ABI" "$W/classes" "$W/dex"

if [ -n "${SKIP_NATIVE:-}" ]; then
  cp "$SKIP_NATIVE"/*.so "$W/lib/$ABI/"
else
  NDK=${ANDROID_NDK_HOME:?}
  TC=$NDK/toolchains/llvm/prebuilt/linux-x86_64
  export ANDROID_NDK_ROOT=$NDK ANDROID_NDK=$NDK
  ENVT=${TRIPLE//-/_}
  export "CARGO_TARGET_${ENVT^^}_LINKER=$TC/bin/${TRIPLE}24-clang"
  export "CC_$ENVT=$TC/bin/${TRIPLE}24-clang"
  export "CXX_$ENVT=$TC/bin/${TRIPLE}24-clang++"
  export "AR_$ENVT=$TC/bin/llvm-ar"

  # libopus: build it with the NDK's own CMake toolchain, then point audiopus_sys at it
  cd "$ROOT/rust"
  OPUS_SRC=$(cargo metadata --format-version 1 | python3 -c 'import json,sys,os; print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"]=="audiopus_sys"))')/opus
  OPUS=$ROOT/rust/target/opus-android-$ABI
  cmake -S "$OPUS_SRC" -B "$OPUS/build" -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
    -DANDROID_ABI=$ABI -DANDROID_PLATFORM=android-24 -DCMAKE_BUILD_TYPE=Release -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
    -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DCMAKE_INSTALL_PREFIX="$OPUS/out" -DCMAKE_INSTALL_LIBDIR=lib
  cmake --build "$OPUS/build" --parallel
  cmake --install "$OPUS/build"
  OPUS_LIB_DIR="$OPUS/out" OPUS_NO_PKG=1 cargo build --release --target $TRIPLE -p tp7-mobile-app --lib

  cp target/$TRIPLE/release/libtp7_mobile_app.so "$W/lib/$ABI/"
  cp "$TC/sysroot/usr/lib/$TRIPLE/libc++_shared.so" "$W/lib/$ABI/"
fi

javac -source 8 -target 8 -Xlint:-options -encoding utf-8 -classpath "$JAR" -d "$W/classes" $(find "$ROOT/android/java" -name '*.java')
if [ -x "$BT/d8" ]; then
  "$BT/d8" --release --min-api 24 --lib "$JAR" --output "$W/dex" $(find "$W/classes" -name '*.class')
else
  "${DX:-$BT/dx}" --dex --min-sdk-version=24 --output="$W/dex/classes.dex" "$W/classes"
fi

AAPT2=${AAPT2:-$BT/aapt2}
"$AAPT2" compile --dir "$RES" -o "$W/res.zip"
"$AAPT2" link -o "$W/base.apk" -I "$JAR" --manifest "$ROOT/android/AndroidManifest.xml" "$W/res.zip" \
  --min-sdk-version 24 --target-sdk-version 34 --version-code "${VERSION_CODE:-17000000}" --version-name "${VERSION_NAME:-0.2.0}"
(cd "$W/dex" && zip -q "$W/base.apk" classes.dex)
(cd "$W" && zip -q -r "$W/base.apk" lib)
"${ZIPALIGN:-$BT/zipalign}" -f -p 4 "$W/base.apk" "$W/aligned.apk"
"${APKSIGNER:-$BT/apksigner}" sign \
  --ks "$KS" \
  --ks-key-alias "$KEY_ALIAS" \
  --ks-pass "pass:$KS_PASS" \
  --key-pass "pass:$KEY_PASS" \
  --out "$OUT" "$W/aligned.apk"
rm -f "$OUT.idsig"
echo "built $OUT (signed with alias $KEY_ALIAS)"
