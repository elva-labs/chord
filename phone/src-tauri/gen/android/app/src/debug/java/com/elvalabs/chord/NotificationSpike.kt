package com.elvalabs.chord

import android.app.Application
import android.app.KeyguardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.os.UserManager
import android.util.Log
import androidx.work.Configuration
import androidx.work.Data
import androidx.work.ForegroundInfo
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.UUID

private const val CHANNEL = "notification-spike"
internal val processId = UUID.randomUUID().toString()

internal fun firstSpikeAttempt(process: String?, attempt: Int): Boolean =
    process == processId && attempt == 0

// On-demand initialization also leaves credential storage unopened in Direct Boot.
class NotificationSpikeApplication : Application(), Configuration.Provider {
    override val workManagerConfiguration: Configuration
        get() = Configuration.Builder().setMinimumLoggingLevel(Log.ASSERT).build()
}

private fun NotificationManager.channelDenied(): Boolean =
    (getNotificationChannel(CHANNEL)?.importance ?: NotificationManager.IMPORTANCE_NONE) == NotificationManager.IMPORTANCE_NONE

internal fun validSpikeId(keys: Set<String>?, id: String?): Boolean =
    keys == setOf("id") && id != null && id.matches(Regex("[0-9a-f]{32}"))

internal object SpikeLog {
    fun step(name: String, start: Long) {
        Log.i("ChordNotifySpike", "$name ${SystemClock.elapsedRealtime() - start}ms")
    }
}

class NotificationSpikeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val start = SystemClock.elapsedRealtime()
        SpikeLog.step("received", start)
        if (!context.getSystemService(UserManager::class.java).isUserUnlocked) {
            SpikeLog.step("deferred_first_unlock", start)
            return
        }
        val id = intent.getStringExtra("id")
        if (!validSpikeId(intent.extras?.keySet(), id)) {
            SpikeLog.step("invalid_input", start)
            return
        }
        val pending = goAsync()
        try {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, "Notification proof", NotificationManager.IMPORTANCE_DEFAULT)
            )
            val work = OneTimeWorkRequestBuilder<NotificationSpikeWorker>()
                .setInputData(Data.Builder()
                    .putString("id", id)
                    .putLong("received", start)
                    .putString("process", processId)
                    .build())
                .setExpedited(OutOfQuotaPolicy.DROP_WORK_REQUEST)
                .build()
            val operation = WorkManager.getInstance(context.applicationContext).enqueue(work)
            operation.result.addListener({
                try {
                    operation.result.get()
                    SpikeLog.step("enqueued", start)
                } catch (_: Exception) {
                    SpikeLog.step("enqueue_failed", start)
                } finally {
                    pending.finish()
                }
            }, androidx.core.content.ContextCompat.getMainExecutor(context))
        } catch (_: Exception) {
            SpikeLog.step("enqueue_failed", start)
            pending.finish()
        }
    }
}

internal object NotificationNative {
    init { System.loadLibrary("chord_phone_lib") }
    external fun run(context: Context, id: String): Boolean
    fun step(name: String, elapsed: Long) {
        Log.i("ChordNotifySpike", "$name ${elapsed}ms")
    }
}

class NotificationSpikeWorker(context: Context, parameters: WorkerParameters) : Worker(context, parameters) {
    private val start = inputData.getLong("received", SystemClock.elapsedRealtime())

    private fun notification(text: String): Notification {
        val public = Notification.Builder(applicationContext, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentText("A session needs you").build()
        return Notification.Builder(applicationContext, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentText(text)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .build()
    }

    private fun fresh(): Boolean {
        val accepted = firstSpikeAttempt(inputData.getString("process"), runAttemptCount)
        if (!accepted) SpikeLog.step("discarded", start)
        return accepted
    }

    // On Android 11 WorkManager requests this future before doWork. Fail
    // the request before starting a foreground service for stale work.
    override fun getForegroundInfo(): ForegroundInfo {
        check(fresh())
        return ForegroundInfo(3120, notification("Running notification proof"))
    }

    override fun doWork(): Result {
        if (!fresh()) return Result.failure()
        SpikeLog.step("worker_start", start)
        val context = applicationContext
        if (!context.getSystemService(UserManager::class.java).isUserUnlocked) {
            SpikeLog.step("deferred_first_unlock", start)
            return Result.failure()
        }
        if (!context.getSystemService(KeyguardManager::class.java).isDeviceSecure) {
            SpikeLog.step("no_screen_lock", start)
            return Result.failure()
        }
        SpikeLog.step(if (context.getSystemService(KeyguardManager::class.java).isDeviceLocked) "phone_locked" else "phone_unlocked", start)
        val manager = context.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) {
            SpikeLog.step("permission_denied", start)
            return Result.failure()
        }
        return try {
            if (manager.channelDenied()) {
                SpikeLog.step("channel_denied", start)
                return Result.failure()
            }
            val id = inputData.getString("id") ?: return Result.failure()
            SpikeLog.step("library_load_start", start)
            val native = NotificationNative
            SpikeLog.step("library_load_done", start)
            if (!native.run(context, id) || isStopped) {
                SpikeLog.step("failed", start)
                Result.failure()
            } else {
                val notice = notification("A session needs you")
                if (manager.channelDenied()) {
                    SpikeLog.step("channel_denied", start)
                    return Result.failure()
                }
                manager.notify(312, notice)
                SpikeLog.step("posted", start)
                Result.success()
            }
        } catch (_: Throwable) {
            SpikeLog.step("failed", start)
            Result.failure()
        }
    }

    override fun onStopped() { SpikeLog.step("stopped", start) }
}
