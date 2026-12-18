# Chord on Android

## Android preview

The Android app is a preview, distributed as an APK on each
[beta release](https://github.com/elva-labs/chord/releases). It needs an
arm64 phone running Android 11 or later and a screen lock using a PIN,
password or pattern. There is no Play Store or iOS download.

Pair the phone from the desktop's Add a phone code, using the camera or
by typing the code. It lists and follows sessions on connected machines
and sends messages and images. Agents run on those machines. Answering
questions and permissions, stopping sessions, and phone settings are not
part of the preview.

## Install

1. Open the releases page above in the phone's browser and choose the newest
   beta. Expand **Assets** and download
   `Chord.Android.preview.<version>.arm64.apk`.
2. Open the downloaded APK. Android may ask to allow this browser or file
   manager to install unknown apps. Allow it for this installation, then
   choose **Install**. The permission can be turned off afterwards.
3. Open **Chord** and unlock it with the phone's fingerprint, face or screen
   lock. A phone without a screen lock asks for one first.
4. On the desktop, open Settings › Chord account › Add a phone and show
   the code. On the phone, scan it or type the eight characters. Check the
   six digits on both devices and choose **Add** on the desktop.

Android may display an additional installation check. Follow the phone's
instructions. A work or school administrator may prevent APK installation.
The APK's `.sha256` asset gives its SHA-256 checksum.

## Update

Download the APK from a newer beta and open it as above. Choose **Update**
to install over Chord and keep its data. Release APKs use the same signing
key and increasing Android version codes. Android refuses an older code or
a different signing key. Do not uninstall Chord to update it: uninstalling
removes its local data and keys. Chord Dev is a separate app and uses the
development service; installing the preview does not update it.

## Privacy

Chord keeps its device secrets in app-private storage, encrypted with a key
held by Android Keystore. That key cannot be moved to another phone. Cloud
backup and phone-to-phone transfer of app data are disabled. The app asks
for fingerprint, face or the phone's screen lock through Android; it does
not receive biometric data or the phone's PIN.

When a phone follows an account, local account data includes device identity,
tokens and encrypted copies of synced records. Records are opened in memory.
Conversation contents and unsent messages are held in memory while the app
is running. The app clears its conversation and outgoing messages when it
no longer follows the account or the phone has no screen lock.

The account service handles device registration, public keys, tokens and
connection information. Synced record contents are end-to-end encrypted;
the service stores ciphertext. The relay carries end-to-end encrypted
session traffic between the phone and the machine running the agent. Neither
service can read those encrypted contents. They still receive the network
addresses and routing information needed to deliver them. The agent and its
provider receive messages on the machine under that agent's own terms.

Camera access is requested only to read a pairing code. Scanning uses Google's
ML Kit barcode scanner through Google Play services. Camera images and scan
results are processed on the phone, as [Google's ML Kit privacy
terms](https://developers.google.com/ml-kit/terms#privacy) describe. The typed
code works without a camera or Google Play services.

ML Kit includes Google's datatransport libraries, which can store diagnostic
events on the phone and send Google usage figures over HTTPS. Google's
[data disclosure](https://developers.google.com/ml-kit/android-data-disclosure)
includes device and app information, installation identifiers, performance
metrics and SDK events. These reports are separate from Chord's end-to-end
encrypted account and relay traffic. Chord adds no analytics of its own.

The included ML Kit initializer and component-discovery service, and
datatransport's backend-discovery service, job service and alarm receiver,
are all non-exported. The job service also requires Android's
`BIND_JOB_SERVICE` permission. These components are enabled in the APK.
Neither Chord nor its scanner plugin offers a switch to turn this reporting
off. Removing the datatransport libraries outright would leave ML Kit's
references to them unresolved.
