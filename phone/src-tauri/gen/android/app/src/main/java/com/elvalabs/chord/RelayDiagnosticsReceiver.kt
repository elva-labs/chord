package com.elvalabs.chord

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import java.io.File

internal val diagnosticLine = Regex("[0-9]+ (?:[a-z -]+|renewed [0-9]+|follow-(?:hello|live|retry) [0-9]+ms|conversation-drawn [0-9]+ms cache (?:[0-9]+ms|-) follow (?:[0-9]+ms|-) snapshot (?:[0-9]+ms|-) history (?:[0-9]+ms|-))")

/** A DUMP-permission caller can copy the bounded connection journal to logcat. */
class RelayDiagnosticsReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action != "com.elvalabs.chord.RELAY_DIAGNOSTICS") return
    val file = File(context.noBackupFilesDir, "relay-events.log")
    try {
      val bytes = ByteArray(32 * 1024)
      val count = file.inputStream().use { input ->
        input.channel.position(maxOf(0L, input.channel.size() - bytes.size))
        var count = 0
        while (count < bytes.size) {
          val read = input.read(bytes, count, bytes.size - count)
          if (read < 0) break
          count += read
        }
        count
      }
      String(bytes, 0, count, Charsets.UTF_8).lineSequence()
        .filter { it.matches(diagnosticLine) }
        .forEach { Log.i("ChordRelay", it) }
    } catch (_: Exception) {
      Log.i("ChordRelay", "journal-unavailable")
    }
  }
}
