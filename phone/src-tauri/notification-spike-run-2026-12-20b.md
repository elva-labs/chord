# Headless notification proof, second emulator run of 20 December

Every result here is an emulator result. With the stack fix in 9ccfd31a, the proof passed every row that needs a fetch: with the app open, with the app's process dead and the phone locked, in forced idle with a temporary allowance, and after a reboot with one unlock and the phone locked again without opening Chord. Each posted "A session needs you" between 1.0 and 1.9 seconds after receipt, against a 60-second native allowance. No process crashed. The deferral before first unlock and all four failure controls behaved as the steps expect, and neither a failed run nor a killed run did native work again when the app was opened. The first run's report, [notification-spike-run-2026-12-20.md](notification-spike-run-2026-12-20.md), is left as it was.

## Device and build

| Fact | Value |
| --- | --- |
| Device | Android emulator, AVD `chord_phone`, model `sdk_gphone16k_arm64` (Google APIs, 16 KB pages, arm64) on this MacBook |
| Android | 17, API 37, security patch 2026-10-05 |
| Fingerprint | `google/sdk_gphone16k_arm64/emu64a16k:17/CP41.260831.015/16516427:userdebug/dev-keys` |
| Keystore | the emulator's software KeyMint; no TEE or StrongBox hardware |
| APK | debug `com.elvalabs.chord.dev` 1.0.0-beta.30, aarch64, built from 9ccfd31a (`spike/312-headless-notifications`) with the development issuer `https://chord-dev.elva.land/` |
| Install | `adb install -r` over the first run's build; data and pairing kept. The release package `com.elvalabs.chord` is not installed and was not addressed. |
| Account | still signed in to the development account and paired, both earlier machines listed, before and after the run (`01-app-unlocked`, `r6-app-after-overlap`) |
| Appearance record | present: the first trigger fetched and decrypted `look/main`, so `record_unavailable` did not occur and the fixture helper was not needed |
| Screen lock | PIN, set throughout; never removed |
| Notification permission | granted, except in row 7a |
| Proof channel | created at the first receipt, importance default; disabled only for row 7b and restored |
| Battery | the emulator's virtual battery reports AC offline even with no override; `dumpsys battery unplug` and `reset` were still used as the steps say |

Android 11 was not run, for the same reason as in the first run: only the API 37 image is installed, and a new Android 11 AVD would need a fresh pairing through a browser sign-in, which was out of bounds. No signed-in test desktop folder was used; `phone_pairing` and `notification_fixture` were not run.

## Rows

Times are from the proof's log. Receipt-to-worker is the `worker_start` time and receipt-to-post the `posted` time, both from receipt. Native time runs from native entry to `native_done` or the native failure. Renewal is `renew_start` to `renew_done`. A new notice was confirmed in each passing row by a new notification record for id 312 in `dumpsys notification`, and in the shade screenshots.

| Row | Result | Receipt to worker | Native time | Receipt to post | Last step reached |
| --- | --- | --- | --- | --- | --- |
| 0. App open and unlocked, first trigger | pass | 63 ms | 988 ms (renewal 842 ms) | 1,057 ms | `posted` |
| 1. Process death, phone locked | pass | 61 ms | 1,725 ms (renewal 1,499 ms) | 1,813 ms | `posted` |
| 2. Doze, no temporary allowance | no pass: `renew_failed`, no notice | 60 ms | 16 ms | none | `failed` |
| 3. Doze with 60 s allowance | pass, still `IDLE` afterwards | 61 ms | 1,093 ms (renewal 927 ms) | 1,180 ms | `posted` |
| 4. Reboot, before first unlock | pass (deferral as expected), no worker | none | none | none | `deferred_first_unlock` |
| 5. After first unlock, locked again, Chord not opened | pass | 57 ms | 1,856 ms (renewal 1,688 ms) | 1,944 ms | `posted` |
| 5b. Same, with forced idle and 60 s allowance | pass | 63 ms | 1,643 ms (renewal 1,453 ms) | 1,734 ms | `posted` |
| 6a. Overlap, app open and unlocked | pass, app stayed in front | 23 ms | 989 ms | 1,014 ms | `posted` |
| 6b. Overlap, two broadcasts together | pass, both | 22 ms and 15 ms | 572 ms and 576 ms | 598 ms and 594 ms | `posted` twice |
| 7a. Notification permission revoked | control passed: no fetch, no notice | 61 ms | not entered | none | `permission_denied` |
| 7b. Proof channel disabled, app notifications on | control passed: no library load, no fetch, no notice | 64 ms | not entered | none | `channel_denied` |
| 7c. Airplane mode | control passed: no notice | 67 ms | 18 ms | none | `failed` after `renew_failed` |
| 7d. Process killed during renewal, then app opened | control passed: the run came back once on open and stopped before loading Rust | none on return | none on return | none | `discarded` |

In the passing rows, after renewal, key refresh took 79 to 161 ms, the fetch 47 to 62 ms and decryption under 4 ms. Keystore was open 1 to 13 ms and the stores 6 to 26 ms after native entry. Renewal is the whole of the cost, and it is slower with the phone locked and the process cold (1.45 to 1.69 s) than with the app open (0.84 s). The slowest row used 3.1% of the 60-second native allowance.

In row 6b both workers reached `renew_start` within 1 ms of each other and finished renewal at 400 and 413 ms. The log cannot show whether the second took the first's saved result under the account lock or renewed again. The app stayed usable, and after a further process restart it opened behind its prompt, still paired (`r6-app-after-overlap`). A proof run right after row 7d's interrupted renewal also renewed and posted (1,027 ms), so killing the process mid-renewal did not spend the phone's ticket without saving it.

No Activity was opened by the worker in a locked row: the resumed activity stayed the launcher. After each row Chord Dev opened behind its app-lock prompt and the PIN opened it (`r1-app-prompt-after` to `r7d-app-after-kill`).

## Failed and killed runs on reopening

- **Failed runs.** After row 2 and after row 7c the app was opened with a log capture running. No proof step was logged and no crash followed. The failed work stays `FAILED` in WorkManager and is not retried.
- **Killed run (7d).** With the phone locked and the process dead, the broadcast was sent and the app's process killed through its own UID 0.5 s later, while the worker was at `renew_start`. The work was left `RUNNING`. For 60 s with the app closed nothing ran. When Chord Dev was opened, WorkManager ran the leftover work once with attempt count 2; it logged `discarded` 74 s after the original receipt, did not load the library, posted nothing and ended `FAILED`. No crash followed.
- **Force stop** as a separate negative control was not run.

## Observations outside the proof

- In one reopen after row 7c my helper's phone unlock did not take because the screen had gone to sleep, and Chord Dev was started with the lock screen still up. Chord's "Unlock Chord" prompt then appeared while Android still reported the lock screen as showing, and after its PIN the phone's lock screen was in front again. This came from the test harness, not the proof, and was not investigated; the check was repeated with the phone unlocked.
- An emulator hardware service running as system UID 1083 aborted and restarted every 5 seconds throughout (tombstones under `android.hardware`). It is not the app's process and is not related to the proof.

## What the emulator cannot stand in for

- **Keystore and locked-state behavior.** The emulator's KeyMint is software. A phone's TEE or StrongBox keys, and how they behave while locked after first unlock, need a physical phone. The Keystore timings above say nothing about hardware-backed keys.
- **Doze and allowance.** Idle was forced from the shell on an emulator with no real battery, no motion sensors and no OEM battery manager. Rows 2, 3 and 5b show that forced idle blocks the network and that a temporary allowance restores it, but a phone's idle maintenance windows, OEM restrictions and the shell broadcast's own effect on background start are not reproduced.
- **Before first unlock.** adb worked before the first unlock on the emulator; on phones it may not, and the lock screen and credential storage may differ by vendor.
- **Android 11** and its foreground-service path for expedited work were not run.
- **Display.** The notice appeared in the shade, including with the phone locked (`r1-shade-locked`), but heads-up behavior, the public version on a real lock screen and vendor notification policies need a phone.
- **Timing.** The emulator runs on a fast host with the host's network, so receipt-to-worker and native times are lower bounds for a phone on a mobile network.
- **FCM.** A real high-priority message is still needed for quota exemption, priority downgrading and callback lifetime.

## Release isolation

From `phone/src-tauri/gen/android`, `./gradlew --no-daemon :app:verifyUniversalReleaseNotificationSpikeAbsent :app:testUniversalDebugUnitTest :app:lintUniversalDebug -PabiList=arm64-v8a -ParchList=arm64 -PtargetList=aarch64` reported `BUILD SUCCESSFUL`, with all three tasks run against the 9ccfd31a sources.

## Device state after the run

- Doze is `ACTIVE`, no temporary allowance is listed, `dumpsys battery reset` was run after every Doze row, and airplane mode is off.
- Notification permission is granted, and the Notification proof channel is back at default importance.
- The PIN screen lock is unchanged.
- Chord Dev opens behind its app-lock prompt, signed in and paired. Its WorkManager database holds only succeeded, failed and cancelled proof work; nothing is queued or running.
- The last proof notice is still in the shade.

## Verdict

On this emulator, the plan's riskiest assumption **holds**: a cold Android app process, with the phone locked after first unlock and Chord not opened since the reboot, opens the existing Keystore and account stores, renews the phone's ticket, fetches and decrypts a sealed record and posts a generic notice in under 2 seconds, also in forced idle with a temporary allowance, well inside the 60-second allowance. Without an allowance, forced idle blocks the network and the proof fails cleanly. Before first unlock the work is deferred as designed. This is emulator evidence with a software Keystore, forced idle and a shell broadcast. It removes the defect that blocked the first run, but it does not decide chunk 1's gate on its own: the same matrix still has to pass on a physical phone on a current Android version and on Android 11, followed by a real high-priority FCM test. Keep the gate closed until the physical run.
