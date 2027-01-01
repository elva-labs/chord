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

### Android

The phone app builds for Android with the Android SDK, JDK 21 and NDK 30, with `NDK_HOME` naming the NDK. From the repository's root:

```
npm run phone:dev       # the page in a browser
npm run phone:tauri -- android build --debug --apk --target aarch64
npm run phone:tauri -- android build --apk --target aarch64   # unsigned
```

A debug build installs as Chord Dev beside the release app and talks to the account service's development stage, whose address it takes from `CHORD_ACCOUNT_ISSUER` when it is built. Built without it, it talks to no account service and Welcome says so. A release build always talks to production.

### iPhone simulator

The iPhone app targets iOS 18 and later. The simulator check runs on an Apple silicon Mac with Xcode 27 and the simulator runtime of the same version installed. It needs no Apple account. From the repository root, after `npm install`, run

```sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
brew install xcodegen cocoapods libimobiledevice
rustup target add aarch64-apple-ios-sim
scripts/iphone-simulator.sh /tmp/chord-iphone.png
```

The check builds the debug app (`com.elvalabs.chord.dev`), checks that it has the APNs sandbox entitlement, creates an iPhone and gives it a simulated face. It checks that Chord starts locked, stays closed on a face that is not recognised and on a prompt put away, opens on one that matches, and locks when it leaves the screen, showing nothing of its page on the way back. Last it enters a pairing code, which the app refuses because this build talks to no account service. A simulator has no camera and takes no typing from a script, so a debug build launched with `CHORD_PROBE_CODE` in its environment enters that code itself. A release build has no such way in. The check saves the opened screen at the path you give it and deletes the simulator. Omit the path to run without saving a picture.

Run `scripts/iphone-storage.sh` from the repository root to test storage
on a fresh simulator. The tests check the keychain class, service deletion
and the data folder's backup exclusion after a save. They use temporary
keychain services. The check deletes the simulator when it finishes.

Run `scripts/iphone-uploads.sh` to test that a message sealed on an iPhone reaches the account while the app is ended. It builds the debug app for a stand-in account service on port 47321 of the Mac, puts a sealed message with an image in the app's folder on a fresh simulator, and ends the app before the service answers. iOS then has to start the app again, and the message has to arrive whole. A debug build launched with `CHORD_PROBE_CLOSED` in its environment opens no storage, which keeps the app from clearing the message of an account it does not know. The check deletes the simulator when it finishes.

## Verifying it

```
npm run verify        # types, unit, Rust, end-to-end
npm run test:driver   # the real binary, driven over WebDriver
```

[Testing](testing.md) says what each tier covers. The phone app has its own type check, unit tests and browser tests, `npm run phone:check`, `npm run phone:test:unit` and `npm run phone:test:e2e`. The device check runs its debug build on an emulator or phone; [Testing](testing.md#the-phone-app-on-a-device) says how.

## Recording the demos

Install Chromium with `npx playwright install chromium` and put FFmpeg on
your path or set `FFMPEG` to its executable. Run `npm run record` for all
the images or `npm run record -- -g a-team-with-gates` for one. The recorder
replaces the matching images in the docs. Set `RECORDINGS` to an existing
directory to keep a copy of each GIF and a contact sheet there.

The recorder starts its own desktop and phone servers on ports 15840 and
15850. Set `CHORD_DEV_PORT` to move them together. The phone uses the port
ten above the desktop's.

The recorder sets the clock and repeats the same actions. The GIFs can
still differ between runs. The dashboard shows an available local port
that can change each time. Fonts, browser animation timing and FFmpeg
versions can also affect the output. The phone recording uses the
permission card from the current checkout. To match the release GIF,
use a build that names the project on that card.
