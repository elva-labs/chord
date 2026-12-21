package com.elvalabs.chord

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.os.UserManager
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.UUID
import org.json.JSONObject

private const val CHANNEL = "sessions"
private const val NOTICE = 312
private const val WINDOW_MS = 900_000L

// The provider passes application data only. Wire ids are 16 bytes of
// unpadded base64url, with four zero bits in the last character.
internal fun wakeId(data: Map<String, String>): String? =
    data["id"]?.takeIf { data.size == 1 && it.matches(Regex("[A-Za-z0-9_-]{21}[AQgw]")) }

internal object Notifications {
    fun receive(context: Context, data: Map<String, String>): UUID? {
        val id = wakeId(data) ?: return null
        return enqueue(context.applicationContext, id)
    }

    @JvmStatic fun sync(context: Context, clear: Boolean) {
        val app = context.applicationContext
        if (clear) {
            val manager = app.getSystemService(NotificationManager::class.java)
            manager.activeNotifications.filter { it.id == NOTICE }.forEach { manager.cancel(it.tag, NOTICE) }
        } else {
            enqueue(app, "")
        }
    }

    private fun enqueue(app: Context, id: String): UUID? {
        // The provider service is credential protected. No Direct Boot receiver.
        if (!app.getSystemService(UserManager::class.java).isUserUnlocked) return null
        val request = OneTimeWorkRequestBuilder<NotificationWorker>()
            .setInputData(Data.Builder().putString("id", id)
                .putLong("received", System.currentTimeMillis()).build())
        if (id.isNotEmpty()) {
            request.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
        }
        val work = request.build()
        val queue = WorkManager.getInstance(app)
        if (id.isEmpty()) queue.enqueueUniqueWork("inbox", ExistingWorkPolicy.KEEP, work)
        else queue.enqueue(work)
        return work.id
    }
}

class NotificationWorker(context: Context, parameters: WorkerParameters) : Worker(context, parameters) {
    private val notices = Notices(applicationContext)
    private external fun run(app: Context, folder: String, wake: String): Boolean

    // Android 11 requires a foreground notice for expedited work.
    override fun getForegroundInfo() = ForegroundInfo(313, notices.notice("checking")
        .setContentText("Checking notifications").build())

    override fun doWork(): Result {
        val id = inputData.getString("id") ?: return Result.failure()
        val age = System.currentTimeMillis() - inputData.getLong("received", 0)
        if (age !in 0 until WINDOW_MS || runAttemptCount >= 6) return Result.success()
        if (!applicationContext.getSystemService(UserManager::class.java).isUserUnlocked) return Result.retry()
        if (id.isNotEmpty() && !notices.eligible()) return Result.success()
        return try {
            System.loadLibrary("chord_phone_lib")
            if (run(applicationContext, applicationContext.dataDir.absolutePath, id)) Result.retry()
            else Result.success()
        } catch (_: Exception) {
            Result.retry()
        }
    }

    // Rust calls this before releasing the account lock. No plaintext crosses JNI.
    fun deliver(actions: String) {
        notices.deliver(actions, stopped = isStopped)
    }
}

internal class Notices(private val app: Context) {
    private val manager = app.getSystemService(NotificationManager::class.java)

    fun notice(channel: String = CHANNEL): Notification.Builder {
        manager.createNotificationChannel(NotificationChannel(channel, if (channel == CHANNEL) "Sessions" else "Checking notifications",
            if (channel == CHANNEL) NotificationManager.IMPORTANCE_DEFAULT else NotificationManager.IMPORTANCE_LOW))
        return Notification.Builder(app, channel)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setOnlyAlertOnce(true)
    }

    fun eligible() = manager.areNotificationsEnabled() &&
        manager.getNotificationChannel(CHANNEL)?.importance != NotificationManager.IMPORTANCE_NONE

    fun deliver(actions: String, stopped: Boolean = false) {
        val result = JSONObject(actions)
        if (result.getBoolean("clear")) Notifications.sync(app, true)
        val cancel = result.getJSONArray("cancel")
        for (i in 0 until cancel.length()) manager.cancel(cancel.getString(i), NOTICE)
        val show = result.optJSONArray("show") ?: return
        if (stopped || !eligible()) return
        val generic = "A session needs you"
        manager.notify(show.getString(0), NOTICE, notice().setContentText(generic)
            .setPublicVersion(notice().setContentText(generic).build())
            .setTimeoutAfter(show.getLong(1) * 1000).build())
    }
}
