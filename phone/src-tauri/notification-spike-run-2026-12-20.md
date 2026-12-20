# Headless notification proof, emulator run of 20 December

Every result here is an emulator result. The proof did not pass any row that needs a fetch. In every row where the worker reached the network, the app's process crashed with a stack overflow about 0.2 to 1.4 seconds after `renew_start`, inside the account store's record decoding during ticket renewal. No renewal, fetch or decryption completed in any row, and no "A session needs you" notice was posted. The receiver, the expedited scheduling, the deferral before first unlock, Keystore and store opening while the phone is locked, and the permission and offline controls behaved as the steps expect.

## Device and build

| Fact | Value |
| --- | --- |
| Device | Android emulator, AVD `chord_phone`, model `sdk_gphone16k_arm64` (Google APIs, 16 KB pages, arm64) on this MacBook |
| Android | 17, API 37, security patch 2026-10-05 |
| Fingerprint | `google/sdk_gphone16k_arm64/emu64a16k:17/CP41.260831.015/16516427:userdebug/dev-keys` |
| Keystore | the emulator's software KeyMint; no TEE or StrongBox hardware |
| APK | debug `com.elvalabs.chord.dev` 1.0.0-beta.30, aarch64, built from 77ecbb84 (`spike/312-headless-notifications`) with the development issuer `https://chord-dev.elva.land/` |
| Install | `adb install -r` over the 20 December build; data and pairing kept. The release package `com.elvalabs.chord` is not installed and was not addressed. |
| Account | the app was still signed in to the development account and paired (both earlier machines listed) before and after the run (`01-app-unlocked`, `r6-app-after-overlap`) |
| Screen lock | PIN, set throughout; never removed |
| Notification permission | granted, except in row 7a |
| Proof channel | never created: the worker creates it only when it posts, which it never reached |
| Battery | the emulator's virtual battery reports AC offline and not charging even with no override; `dumpsys battery unplug` and `reset` were still used as the steps say |

Android 11 was not run. Only the API 37 image is installed, and a new Android 11 AVD would hold a fresh app with no pairing. Pairing it needs a browser sign-in, which was out of bounds for this run.

No signed-in test desktop folder was available (the 20 December scratch desktop was signed out at the end of that run), so `phone_pairing` and `notification_fixture` were not run. Whether the account holds a `look/main` record is not known: every fetching row crashed before `fetch_start`, so `record_unavailable` could neither appear nor be ruled out.

## Rows

Times are from the proof's log. Receipt-to-worker is the `worker_start` time. Native time runs from `native_start` to the crash or the native result. No row reached `posted`, so receipt-to-post is empty throughout.

| Row | Result | Receipt to worker | Native time | Receipt to post | Last step reached |
| --- | --- | --- | --- | --- | --- |
| 0. App open and unlocked, first trigger | fail: process crash | 66 ms | 745 ms to crash | none | `renew_start` |
| 1. Process death, phone locked | fail: process crash | 64 ms | 1,282 ms to crash | none | `renew_start` |
| 2. Doze, no temporary allowance | no pass: `renew_failed`, no notice | 53 ms | 17 ms | none | `renew_failed` |
| 3. Doze with 60 s allowance | fail: process crash | 56 ms | 1,239 ms to crash | none | `renew_start` |
| 4. Reboot, before first unlock | pass (deferral as expected) | no worker | none | none | `deferred_first_unlock` |
| 5. After first unlock, locked again, Chord not opened | fail: process crash | 61 ms | 1,356 ms to crash | none | `renew_start` |
| 5b. Same, with forced idle and 60 s allowance | fail: process crash | 53 ms | 1,311 ms to crash | none | `renew_start` |
| 6a. Overlap, app open and unlocked | fail: process crash, app closed under the user | 69 ms | 697 ms to crash | none | `renew_start` |
| 6b. Overlap, two broadcasts together | fail: process crash | 22 ms and 18 ms | 187 ms to crash (first worker) | none | first `renew_start`; second waiting at `renew_start` |
| 7a. Notification permission revoked | control passed: `permission_denied`, no fetch, no notice | 59 ms | not entered | none | `permission_denied` |
| 7b. Proof channel disabled | not run: the channel does not exist on the device | | | | |
| 7c. Airplane mode | control passed: `renew_failed`, no notice | 58 ms | 16 ms | none | `renew_failed` |

In every row where the worker ran, Keystore opened in 0 to 13 ms and the stores in 4 to 28 ms after native entry, including with the phone locked, in forced idle, and after a reboot with one unlock and the screen locked again without opening Chord (rows 1, 3, 5, 5b). On this emulator's software Keystore, that part of the path works cold and locked.

In every row a notification shade screenshot showed no proof notice (`r1-shade-locked`, `r2-shade`, `r3-shade`, `r5-shade`, `r7-shade`). No Activity was opened by the worker in a locked row: the resumed activity stayed the launcher. After each row, Chord Dev opened behind its app-lock prompt and the PIN opened it (`r1-app-prompt-after` to `r7-app-prompt-after`).

## Failures

### Process crash during ticket renewal (rows 0, 1, 3, 5, 5b, 6a, 6b)

- **Done.** The synthetic broadcast from the steps, with the app's process dead and the phone locked (rows 1, 3, 5, 5b), or with the app open and unlocked (rows 0, 6a, 6b).
- **Expected.** The complete pass sequence through `posted`, and a generic notice in the shade.
- **Happened.** The worker reached `renew_start`, and the app's process then died with `SIGSEGV` (`SEGV_ACCERR`) on the worker thread (`DefaultDispatch`). The system's crash report says "stack pointer is not in a rw map; likely due to stack overflow". The top frames are `chord_link::account_store::record::decode_account_with` (at its entry), `account_store::read_record`, `read_account`, `AccountStore::change_locked` and `update_waiting` for `account_signin::Client::token_other_than`, `Client::renew_access_token`, then `notification_spike::fetch` and `Java_com_elvalabs_chord_NotificationNative_run`, called from `NotificationSpikeWorker.doWork`. The overflow is at the entry of a function, which suggests one large stack frame in account decoding on a worker thread whose stack is smaller than the threads the app normally renews on. That reading is a likely cause, not a confirmed one. With no network (rows 2 and 7c) renewal failed in about 5 ms after `renew_start` without crashing, so the crash comes after renewal has reached the network.
- **Log (row 1).**

  ```
  ChordNotifySpike: received 0ms
  ChordNotifySpike: enqueued 56ms
  ChordNotifySpike: worker_start 64ms
  ChordNotifySpike: phone_locked 66ms
  ChordNotifySpike: library_load_start 66ms
  ChordNotifySpike: library_load_done 81ms
  ChordNotifySpike: native_start 0ms
  ChordNotifySpike: trust_start 0ms
  ChordNotifySpike: trust_open 1ms
  ChordNotifySpike: keystore_start 1ms
  ChordNotifySpike: keystore_open 6ms
  ChordNotifySpike: stores_open 12ms
  ChordNotifySpike: renew_start 12ms
  ```

  Rows 3, 5 and 5b log the same steps with the times in the table. In row 6b the second worker logged `renew_start` 11 ms after the first and was waiting on the account lock when the process died.
- **Screenshots.** `r1-shade-locked` (no notice), `r6-after-crash-launcher` (row 6a: the open app was gone and the launcher showed).

### Crashed work keeps coming back

- **Happened.** WorkManager keeps the crashed work enqueued and runs it again on backoff. After row 0 the work ran again in a new process 51.7 s after receipt and crashed again, and Android then killed the app for crashing too often. After row 1, opening Chord Dev started the two leftover works (245 s and 120 s after their receipts), and both crashed the app within about 5 seconds of opening it. Left alone, every crashed broadcast would go on closing the app at intervals.
- **What was done about it.** Between rows, and at the end, with the app's process dead, the queued and running `NotificationSpikeWorker` rows in the app's WorkManager database were marked cancelled through `run-as` and `sqlite3`. No other work, no account data and no app setting was touched. After the last row the database holds only cancelled and failed proof work, and no further crash came in the following minute.

### Proof channel row not run (7b)

The `notification-spike` channel is created only when the worker builds a notice, which happens on success or on Android 11's foreground notice. Neither happened, so there was no channel to disable. In this build the channel check also runs after the native fetch, so with the crash above the row could not reach `channel_denied` in any case.

## What the emulator cannot stand in for

- **Keystore and locked-state behavior.** The emulator's KeyMint is software. A phone's TEE or StrongBox keys, and how they behave while locked after first unlock, need a physical phone. The Keystore timings above say nothing about hardware-backed keys.
- **Doze and allowance.** Idle was forced from the shell on an emulator with no real battery, no motion sensors and no OEM battery manager. In row 2 the expedited worker started within 53 ms in forced idle, but network access was blocked; a phone's idle maintenance windows, OEM restrictions and the shell broadcast's own effect on background start are not reproduced.
- **Before first unlock.** adb worked before the first unlock on the emulator; on phones it may not, and the lock screen and credential storage may differ by vendor.
- **Android 11** and its foreground-service path for expedited work were not run.
- **Display.** Whether a posted notice shows on a real lock screen (public version, heads-up) was not reached.
- **Timing.** The emulator runs on a fast host with the host's network, so receipt-to-worker and native times are lower bounds for a phone.
- **FCM.** A real high-priority message is still needed for quota exemption and callback lifetime.

## Release isolation

From `phone/src-tauri/gen/android`, `./gradlew --no-daemon :app:verifyUniversalReleaseNotificationSpikeAbsent :app:testUniversalDebugUnitTest :app:lintUniversalDebug -PabiList=arm64-v8a -ParchList=arm64 -PtargetList=aarch64` reported `BUILD SUCCESSFUL`.

## Device state after the run

- Doze is `ACTIVE`, no temporary allowance is listed, `dumpsys battery reset` was run after every Doze row and the airplane row, and airplane mode is off.
- Notification permission is granted. The PIN screen lock is unchanged.
- Chord Dev opens behind its app-lock prompt, signed in and paired, with no proof work left queued.
- One stray input: during row 1's prompt check the launcher was in front instead of Chord, and the PIN digits and Enter went into the launcher's search field, which opened the Google app's search. Nothing else was affected.
- An empty `databases/androidx.work.workdb` file that a mistyped read created in the app's data was removed; WorkManager's real database is under `no_backup`.

## Verdict

The plan's riskiest assumption, that a cold, locked Android app can open the existing account and Keystore path, renew, fetch and decrypt within the allowance, is **not answered by this run**. On the emulator, the cold and locked worker starts within about 70 ms of the broadcast, also in forced idle, and opens the Keystore and the account stores while the phone is locked after first unlock. It then crashes the app's process with a stack overflow in account decoding during renewal, so renewal, fetch and decryption were never measured. The crash looks like a defect in how the proof runs the existing path on a worker thread rather than evidence against the plan: the same renewal works in the app. It must be fixed in the proof, the run repeated (on this emulator first, then on physical phones on Android 11 and a current version), and the account's `look/main` record confirmed before chunk 1's gate can be decided. Keep the gate closed until then.
