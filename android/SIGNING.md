# Android signing (private release keystore)

TP-7 APKs must be signed with a **private** keystore you control. The shared
`androiddebugkey` in `android-overrides/debug.keystore` is only a local/CI
fallback and is what Play Protect often flags as "harmful".

## One-time setup

1. Generate a keystore (or use the one issued for this project):

```bash
keytool -genkeypair -v \
  -keystore tp7-release.keystore \
  -storetype PKCS12 \
  -alias tp7 \
  -keyalg RSA -keysize 2048 \
  -validity 10000 \
  -storepass 'YOUR_STORE_PASSWORD' \
  -keypass 'YOUR_KEY_PASSWORD' \
  -dname "CN=TP-7, OU=Mobile, O=tp7, C=US"
```

2. Base64-encode it (single line):

```bash
base64 -w0 tp7-release.keystore > tp7-release.keystore.b64   # Linux
base64 -i tp7-release.keystore | tr -d '\n' > tp7-release.keystore.b64  # macOS
```

3. In GitHub → **Settings → Secrets and variables → Actions**, add:

| Secret | Value |
|--------|--------|
| `ANDROID_KEYSTORE_B64` | contents of the `.b64` file |
| `ANDROID_KEYSTORE_PASSWORD` | store password |
| `ANDROID_KEY_ALIAS` | e.g. `tp7` |
| `ANDROID_KEY_PASSWORD` | key password (often same as store) |

4. Keep a **backup** of the keystore and passwords offline. Losing them means
   you can never update the same package name again without uninstalling.

## Local builds

```bash
export KEYSTORE=/path/to/tp7-release.keystore
export KEYSTORE_PASSWORD='...'
export KEY_ALIAS=tp7
export KEY_PASSWORD='...'
android/build-apk.sh
```

Without these, `build-apk.sh` falls back to the debug keystore.

## Important: key change

Android only installs an update over an existing app if the **signing
certificate matches**. Switching from the old debug key to this release key
requires users to **uninstall the old APK once**, then install the new one.
After that, in-app updates work again.

## Play Protect

A private cert is better than the public debug key, but sideloaded apps with
`REQUEST_INSTALL_PACKAGES` can still be warned. If needed, submit a
[false-positive appeal](https://support.google.com/googleplay/android-developer/answer/2812853)
with the APK SHA-256.
