# Building

## Running it from source

```
npm install
npm run tauri dev
```

A development build wears an icon of its own, its tile in the accent rather than dark, so it is told from the installed app in the dock. The icons are drawn from SVG sources beside them, and `node src-tauri/icons/generate.mjs` draws every size and bundle format from those, over the files in the tree. It needs Playwright's Chromium (`npx playwright install chromium`), and macOS for the disk image's background.

A development build works in the same `~/.chord` as the installed app, so your sessions, settings and runs are there in both, and what a branch writes there the installed app reads afterwards.

Linux needs the WebKitGTK development packages Tauri asks for, plus `libxdo-dev`, `libayatana-appindicator3-dev` and `librsvg2-dev`.

## The phone app

The phone app builds for Android with the Android SDK, JDK 21 and NDK 30, with `NDK_HOME` naming the NDK. From the repository's root:

```
npm run phone:dev       # the page in a browser
npm run phone:tauri -- android build --debug --apk --target aarch64
npm run phone:tauri -- android build --apk --target aarch64   # unsigned
```

A debug build installs as Chord Dev beside the release app and talks to the account service's development stage, whose address it takes from `CHORD_ACCOUNT_ISSUER` when it is built. Built without it, it talks to no account service and Welcome says so. A release build always talks to production.

## Verifying it

```
npm run verify        # types, unit, Rust, end-to-end
npm run test:driver   # the real binary, driven over WebDriver
```

[Testing](testing.md) says what each tier covers. The phone app has its own type check, unit tests and browser tests, `npm run phone:check`, `npm run phone:test:unit` and `npm run phone:test:e2e`. The device check runs its debug build on an emulator or phone; [Testing](testing.md#the-phone-app-on-a-device) says how.
