# Locked phone notification proof for issue #312

This is a debug Android proof without Firebase. A successful build or local-double test is not a successful locked-device proof.

## What the proof contains

1. A debug-source-set broadcast receiver accepts exactly one 32-character lowercase hexadecimal `id`. It is exported only in debug and protected by the shell-held `android.permission.DUMP`; release has no receiver, application subclass, worker or WorkManager dependency. The Gradle `verifyUniversalReleaseNotificationSpikeAbsent` test parses the merged release manifest and fails on a spike or WorkManager component. No release manifest was edited to hide a debug component.
2. After first unlock a valid receipt creates the Notification proof channel and queues expedited WorkManager work. Only the first attempt in the receiving process can run. Failures are terminal. A repeated attempt or work from another process logs `discarded` before native work. Send a new broadcast for each measurement. Quota exhaustion drops the work rather than silently making a delayed job count as a pass. The worker loads the Rust library using only application context; no Activity or WebView is created. It checks first unlock, screen-lock presence, notification permission and channel availability before loading Rust. JNI joins a Rust thread with a 4 MiB stack. That thread opens the existing Keystore configuration and trust store, forces ordinary ticket renewal even with a fresh token, takes up keys through the normal client and decrypts one fetched record in memory. The worker checks the channel again and posts “A session needs you”. The private and public versions contain only that text. Android 11's expedited foreground-service compatibility notice says “Running notification proof”; it is not evidence of successful decryption. No tap action, claim, inbox, settings, Firebase or service change is included.
3. The placeholder is `GET /v1/records/look/main`, the existing singleton appearance record. The supplied helper creates an empty normal Body when absent: this is the smallest valid normal record body. It refuses to overwrite an existing appearance. Use a dedicated existing development test account without appearance data for this fixture. The worker refuses a body over 4 KiB, a tombstone or an unsupported schema. The opaque broadcast id stands in for a future event id; it deliberately does not choose an endpoint or a record, and is never logged. This proves credential/network/decryption mechanics, not notification context, claims or production payload latency. The local-double tests exercise the normal phone client and envelope decoder, not a second fake implementation in the worker.
4. Gate starts locked, opens stores before asking for authentication, shields the screen and refuses commands that expose data or take actions. It guards the app, not the keys. The existing Android default named store has `user_auth_timeout: None`, so it makes no per-use biometric requirement. The debug path uses exactly that default, service name and credential storage domain. It changes no key generation, key policy or backups. The owner decision in [#311](https://github.com/elva-labs/chord/issues/311#issuecomment-7737238860) requires app unlock once after the phone unlocks. The notification plan explicitly permits a narrow fetch/decode while Gate remains closed. This proof never constructs a Gate and cannot unlock one or return data to JavaScript. Before the first user unlock after reboot, credential encrypted storage is unavailable: the direct-boot-aware debug receiver logs `deferred_first_unlock` and does not initialize WorkManager or Rust. Redeliver manually after first unlock; it does not persist or replay that broadcast. Do not move keys into device-protected storage.
5. AccountStore uses a mutex plus an exclusive `account.lock` file for each operation. Renewal holds that lock across reading the current record, signing, redeeming and saving, so concurrent callers use the saved result and do not spend the same ticket twice. The Android credential crate shares its vault mutex within a process. WorkManager here uses the app's default process, never an `android:process` service. [SharedPreferences does not support multiple processes](https://developer.android.com/reference/android/content/SharedPreferences); file locking does not fix a second process's cached preferences. The sealed-record Reader also only serializes its own instance, and uses a fixed partial-file name. This worker does not instantiate a Reader or write that cache, so it cannot collide with its app writer. Production must keep one process and share one Reader/cache owner, plus coordinate removal/sign-out with background jobs. Do not extend this proof with an independent cache writer.

## Build and prepare on the device machine

Use a physical arm64 phone, Android 11 or later, USB debugging already authorized, and a PIN/password/pattern. Use only a development account that already exists. Do not sign up, reset an account, deploy anything, or run the real desktop app against its normal home. Nothing here needs Firebase or relay access. Never address the release package `com.elvalabs.chord`.

From the spike checkout root, set the owner-supplied development issuer (not the production origin) before building. An APK built without the development issuer proves compilation only.

```sh
export CHORD_ACCOUNT_ISSUER='https://OWNER_SUPPLIED_DEVELOPMENT_ISSUER'
export JAVA_HOME=/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME="$ANDROID_HOME/ndk/30.0.16248370"
npm ci
npm run phone:tauri -- android build --apk --debug --target aarch64 --ci
adb install -r phone/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell am start -n com.elvalabs.chord.dev/com.elvalabs.chord.MainActivity
```

Unlock Chord through its normal prompt. It must say Development build. Pair from the existing `phone_pairing` example, which keeps this test desktop's credentials in a new temporary directory and never opens the real `~/.chord` or the system keychain:

```sh
SPIKE_DESKTOP=$(mktemp -d "${TMPDIR:-/tmp}/chord-notification-desktop.XXXXXX")
cargo run --manifest-path src-tauri/Cargo.toml -p chord-link --example phone_pairing -- sign-in "$SPIKE_DESKTOP"
cargo run --manifest-path src-tauri/Cargo.toml -p chord-phone --example notification_fixture -- "$SPIKE_DESKTOP"
cargo run --manifest-path src-tauri/Cargo.toml -p chord-link --example phone_pairing -- offer "$SPIKE_DESKTOP"
```

Sign in to the existing dedicated dev test account through the printed link; do not create a new account. The fixture prints only `fixture_ready`. If it refuses because appearance exists, use a suitable existing test account; do not delete or overwrite account data. The helper creates the smallest normal sealed Body, `{ "fields": {} }`, using the current account keys, not a new envelope scheme. Type the pairing code in Chord Dev, compare the digits on both screens, then answer `y` on the test desktop. Wait for the paired screen. It is acceptable for there to be no sessions or reachable machine.

On Android 13+, grant notification permission while preparing the debug test:

```sh
adb shell pm grant com.elvalabs.chord.dev android.permission.POST_NOTIFICATIONS
```

On Android 11/12 omit that command. Ensure Notification proof is enabled in the app's system notification settings. The spike does not prompt from a worker. Open system app settings manually if needed; never disable the phone's screen lock.

Run the release isolation test and Android checks from `phone/src-tauri/gen/android`:

```sh
./gradlew --no-daemon :app:verifyUniversalReleaseNotificationSpikeAbsent :app:testUniversalDebugUnitTest :app:lintUniversalDebug -PabiList=arm64-v8a -ParchList=arm64 -PtargetList=aarch64
```

It must report `BUILD SUCCESSFUL`; the release manifest test is against the merger output, not the source overlay. WorkManager 2.12.0 was checked against the [current AndroidX release page](https://developer.android.com/jetpack/androidx/releases/work?authuser=22). Explicit Android credential dependencies match the existing lockfile: android-native-keyring-store 2.0.0, keyring-core 1.1.0, and JNI 0.21.1 for that crate's ABI (the app/verifier uses JNI 0.22.4). The crates.io sparse index confirmed 2.0.0 and 1.1.0; latest JNI was 0.22.5. No dependency upgrade is part of this proof.

## Logs and pass criteria

Use a new capture for each run. These app log lines contain only constant step names and elapsed milliseconds. Kotlin times start at receipt; Rust times start at native entry. Capture only the proof tag; broad system logs and dumps can include unrelated personal data. Do not publish account URLs, pairing codes, IDs, tokens, names or content.

```sh
adb logcat -c
adb logcat -v monotonic -s ChordNotifySpike:I '*:S'
```

Run that in a second terminal and stop it yourself with Ctrl+C after each run. Trigger a run in the first terminal, with this synthetic id every time:

```sh
adb shell am broadcast --user 0 -n com.elvalabs.chord.dev/com.elvalabs.chord.NotificationSpikeReceiver --es id 0123456789abcdef0123456789abcdef
```

Use the active Android user number instead of 0 on a secondary-user phone. A pass has `received`, `enqueued`, `worker_start`, `phone_locked`, `library_load_start`, `library_load_done`, `native_start`, `trust_start`, `trust_open`, `keystore_start`, `keystore_open`, `stores_open`, `renew_start`, `renew_done`, `keys_start`, `keys_done`, `fetch_start`, `fetch_done`, `decrypt_start`, `decrypt_done`, `native_done`, and finally `posted`. Enqueue completion and worker start may interleave. `native_done` must be within 60,000 ms of native entry; also record receipt-to-worker and receipt-to-post times. A real generic notification must appear, with no private detail. No Activity may open, and Chord must still require its normal prompt when opened afterwards. A `posted` log records the system notification API call, not proof that the OS displayed it; verify the shade manually.

`keystore_failed`, `trust_failed`, `stores_failed`, `unsettled`, `unpaired`, `renew_failed`, `keys_failed`, `fetch_failed`, `record_unavailable`, `decrypt_failed`, `budget_exceeded`, `permission_denied`, `channel_denied`, `no_screen_lock`, `enqueue_failed`, `discarded`, `failed`, or `stopped` means no pass. No `worker_start` can mean quota, scheduling or Doze delay: record the observation, do not call it successful. Rust HTTP requests share a 60-second remaining-time cap; platform Keystore/TLS initialization and existing store lock waits are blocking and cannot yet be cancelled or guaranteed to finish within that cap. An over-budget return suppresses posting. A hung native call is a failed proof even if Android later kills it. Record the last completed step.

## Device matrix

For each row, record phone model, Android/API version, build fingerprint, APK commit, lock status, notification permission/channel status, whether a process existed before the broadcast, Doze state, temporary allowance state, and elapsed step times. Keep account identity and payloads out of results. Run Android 11 separately because expedited work uses a foreground service there. Also run a current Android version. USB can keep the phone charging; simulate unplugging for Doze and restore it afterwards.

### Ordinary process death with the phone locked

Leave the paired app with Home, then lock the phone. Kill only the debug app's process as its own UID. This is ordinary process death, not Force stop:

```sh
adb shell input keyevent KEYCODE_HOME
adb shell input keyevent KEYCODE_SLEEP
adb shell am kill com.elvalabs.chord.dev
adb shell pidof com.elvalabs.chord.dev
```

If `pidof` still reports a process, kill it through the debug app UID and check again:

```sh
adb shell run-as com.elvalabs.chord.dev kill -9 PID_FROM_PIDOF
adb shell pidof com.elvalabs.chord.dev
```

An empty `pidof` result is the precondition. Do not use `am force-stop`, swipe-away as a substitute for verified process death, or root-kill arbitrary PIDs. Start the tag-only log capture and broadcast as above. The worker must pass while locked without an Activity. After the run, wake and unlock the phone, open Chord Dev and confirm its app-lock prompt still appears.

### Doze without a temporary allowance

Prepare ordinary death and a locked phone again. Enable forced idle:

```sh
adb shell dumpsys battery unplug
adb shell cmd deviceidle tempwhitelist -r com.elvalabs.chord.dev
adb shell cmd deviceidle force-idle
adb shell cmd deviceidle get deep
```

If that OS rejects removal of a temporary allowance, wait for the preceding allowance to expire and confirm its absence using `cmd deviceidle tempwhitelist`. Do not replace it with a permanent exemption. Verify `IDLE`, capture logs and broadcast. Record whether it starts/posts in idle or only after exiting it. A delay here is evidence of Android policy, not a broken decryptor. Do not run `jobscheduler run -f`: it would bypass the scheduling being measured.

### Doze with a temporary allowance

Exit idle, unlock/open the app normally only if necessary to settle the previous run, then repeat ordinary process death and lock. Force idle again and give a 60-second temporary allowance immediately before the broadcast:

```sh
adb shell cmd deviceidle force-idle
adb shell cmd deviceidle tempwhitelist -d 60000 com.elvalabs.chord.dev
adb shell cmd deviceidle get deep
adb shell am broadcast --user 0 -n com.elvalabs.chord.dev/com.elvalabs.chord.NotificationSpikeReceiver --es id 0123456789abcdef0123456789abcdef
```

Require the complete pass sequence while locked and idle. This shell allowance stands in for some Doze network/execution access a high-priority message gives. It does not reproduce Firebase delivery, expedited quota exemption, priority downgrading, callback lifetime or OEM behavior. A later real high-priority FCM test is still required. An explicit shell broadcast can itself affect background-start eligibility; this is a controlled approximation, not an FCM equivalence claim.

Restore device state after either Doze run, including failed runs:

```sh
adb shell cmd deviceidle unforce
adb shell cmd deviceidle tempwhitelist -r com.elvalabs.chord.dev
adb shell dumpsys battery reset
```

### Reboot before first unlock

Restore Doze state, leave the debug app paired, and reboot:

```sh
adb reboot
adb wait-for-device
adb shell cmd user is-user-unlocked 0
```

Wait for `false` and the lock screen; do not unlock. If USB authorization or the OEM disallows adb before first unlock, record this row as untested; do not weaken the phone's security. Capture and broadcast. Expected: `received`, `deferred_first_unlock`, no worker, no library load, no store read and no new final notification. This is an intentional deferral, not a fetch pass. The debug Application has no WorkManager eager initializer. The receiver stores nothing in Direct Boot.

### After first unlock, then locked again without opening Chord

Unlock the phone once with its PIN/password/pattern. Do not start Chord Dev. Confirm:

```sh
adb shell cmd user is-user-unlocked 0
adb shell input keyevent KEYCODE_SLEEP
adb shell am kill com.elvalabs.chord.dev
adb shell pidof com.elvalabs.chord.dev
```

Require `true` from the first command and no process from the last; use the UID kill above if needed. Capture and redeliver the broadcast. The complete locked pass sequence is required. Repeat with forced idle and the temporary allowance. Finally open Chord normally and confirm the app prompt. [Credential encrypted storage remains available after first unlock until reboot](https://developer.android.com/privacy-and-security/direct-boot), including while the screen locks again.

### App and worker overlap, and failure controls

Open and unlock Chord Dev and broadcast while the app refreshes account data; repeat with two broadcasts issued together. Both workers may run; they use the same process, file-locked account store and native vault. Require complete sequences, no corruption, continued app use and successful pairing after another process restart. The fixed notification number intentionally replaces the prior proof notice. This tests store contention, not deduplication semantics. The host tests separately open independent AccountStores on the same folder and assert one ticket renewal and a persisted shared result.

Revoke notifications on Android 13+ and repeat: expect `permission_denied`, no fetch and no final notice; restore the grant. After one valid receipt, disable only the Notification proof channel in Android settings. Repeat with app notifications enabled. Expect `channel_denied` before `library_load_start`, no fetch and no final notice. Restore the channel. Airplane/offline mode should fail renewal or fetch, never post a final notice. Restore connectivity. Reopen the app and verify no failed request restarts native work. To test interruption, kill the background process during a run and reopen it. Any rescheduled request must stop at `discarded` without loading Rust. Force stop can be checked as a separate negative control, but it is outside the delivery promise: opening the app again clears the stopped state before any further proof. Never use a force-stop run as the cold-process pass.

## Decision and handoff

The implementation is ready for physical-device measurement, not an approval to build the notification product. Keep chunk 1's gate: do not proceed on the strength of the APK or local double. If Keystore fails while locked after first unlock, stop and revisit the contract without changing authentication policy. If it passes but renewal/fetch exceeds the allowance, revisit the fetch contract and latency before proceeding. Require a later Firebase high-priority test once access exists.

The plan should explicitly require a single Android process, one shared cache owner and cancellation/timeout behavior for native/store waits before adding a persistent notification worker. The existing app-lock/key boundary matches the proposed restricted background read and needs no weakening. Before-first-unlock delivery stays deferred. Claims, removal races, notification semantics, payload size beyond the minimal fixture, OEM restrictions and real FCM remain unproved.

Local validation and final branch/commit details are recorded in the branch's `phone/src-tauri/notification-spike-report.md`. This runbook is intentionally in the MAIN checkout's ignored mockup directory, not in the worktree or its commit. No production service, relay, installed Chord stores, Firebase project, deployment or device was used during implementation.
