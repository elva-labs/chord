package com.elvalabs.chord

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.UserManager
import android.util.Log
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.Data
import androidx.work.ExistingWorkPolicy
import androidx.work.ForegroundInfo
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.UUID
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.json.JSONObject

internal val channels = mapOf("question" to "Questions", "permission" to "Permissions", "finished" to "Finished turns", "message" to "Messages not sent")
internal fun noticeChannel(kind: String?) = kind?.takeIf { it in channels } ?: "generic"
internal fun importance(id: String) =
    if (id == "checking") NotificationManager.IMPORTANCE_LOW else NotificationManager.IMPORTANCE_DEFAULT

internal fun noticeTitle(kind: String, harness: String?, place: String, about: String? = null, hidden: Boolean = false): String {
    val agent = when (harness) {
        "claude-code", "claude" -> "Claude"
        "codex" -> "Codex"
        null, "" -> "An agent"
        else -> harness
    }
    if (kind == "finished" && hidden) return "Finished"
    if (kind == "question" && hidden) return "$agent asks"
    if (about != null && kind == "question") return "$agent asks about $about"
    if (about != null && kind == "finished") return "$agent showed $about"
    return when (kind) {
        "question" -> if (place.isBlank()) "$agent asks a question" else "$agent asks in $place"
        "permission" -> "$agent wants to run a command"
        "message" -> if (place.isBlank()) "Message not sent" else "Message not sent to $place"
        else -> "Finished"
    }
}

internal fun needsPrompt(api: Int, granted: Boolean) = api >= 33 && !granted
/** Whether the user has decided on notifications. Android tells one never asked apart from one who refused only through
    `refused`, and not at all once it asks no more, so the app remembers that it asked. */
internal fun wasAsked(api: Int, granted: Boolean, remembered: Boolean, refused: Boolean) =
    !needsPrompt(api, granted) || remembered || refused
internal fun blockedChannels(importance: (String) -> Int?) =
    channels.keys.filter { importance(it) == NotificationManager.IMPORTANCE_NONE }

// A notice without a kind is never of a message.
internal fun mayBeBlocked(blocked: List<String>) = blocked.any { it != "message" }

/** Looks at the messages that ran out, at `at` by the phone's clock. The
    request holds nothing of them. WorkManager keeps it over a restart of
    the phone and an update of the app. */
internal fun messagesRequest(at: Long, now: Long, network: Boolean): OneTimeWorkRequest {
    val work = OneTimeWorkRequestBuilder<NotificationWorker>()
        .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 1, TimeUnit.MINUTES)
        .setInitialDelay((at - now).coerceAtLeast(0), TimeUnit.MILLISECONDS)
        .setInputData(Data.Builder().putString("id", "messages").build())
    if (network) work.setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
    return work.build()
}

private fun registrationRequest(seconds: Long?): OneTimeWorkRequest {
    val work = OneTimeWorkRequestBuilder<NotificationWorker>()
        .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 1, TimeUnit.MINUTES)
        .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
        .setInputData(Data.Builder().putString("id", "registration").build())
    if (seconds != null) work.setInitialDelay(refreshDelay(seconds), TimeUnit.SECONDS)
    return work.build()
}

/** What is asked for as the app starts and as its permission may have
    changed. A look at messages does nothing while notices are not allowed
    and plans no other, so where they are one runs now. It plans the next. */
internal fun registers(allowed: Boolean, now: Long, enqueue: (String, OneTimeWorkRequest) -> Unit) {
    enqueue("push-now", registrationRequest(null))
    if (allowed) enqueue(MESSAGES, messagesRequest(now, now, false))
}

private const val NOTICE = 312
private const val MESSAGES = "messages"
/** The look at those for which the account was not reached. */
private const val MESSAGES_ONLINE = "messages-online"
private const val UNTIL = "chord.until"
private const val WINDOW_MS = 900_000L

// The provider passes application data only. Wire ids are 16 bytes of
// unpadded base64url, with four zero bits in the last character.
internal fun wakeId(data: Map<String, String>): String? =
    data["id"]?.takeIf { data.size == 1 && it.matches(Regex("[A-Za-z0-9_-]{21}[AQgw]")) }

// A provider-free build has no address. A temporary provider failure
// must retry the job instead of retiring the existing refresh schedule.
internal fun resolveAddress(provider: () -> String?): String? =
    try { provider() } catch (_: Exception) { "" }

/** How long a notice still stands at `now` that goes at `until`. A notice
    posted anew counts from then. Null for one that does not say. */
internal fun left(until: Long, now: Long): Long? =
    if (until == 0L) null else (until - now).coerceAtLeast(1L)

internal fun refreshDelay(seconds: Long): Long =
    (seconds - minOf(seconds / 10, 86400L)).coerceAtLeast(1L)

// Android tells the package when its app-wide permission changes, even
// when no activity is visible.
class NotificationPermissionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED) Notifications.register(context)
    }
}

internal object Notifications {
    @Volatile var problem = ""
    @Volatile var changed: (() -> Unit)? = null

    private var started = false

    @Synchronized fun start(context: Context) {
        if (started) return
        started = true
        context.getSystemService(NotificationManager::class.java).deleteNotificationChannel("sessions")
        register(context)
    }

    @JvmStatic fun register(context: Context) {
        val app = context.applicationContext
        registers(Notices(app).eligible(), System.currentTimeMillis()) { name, work -> replace(app, name, work) }
    }

    fun schedule(context: Context, seconds: Long) = replace(context, "push-refresh", registrationRequest(seconds))

    private fun replace(context: Context, name: String, work: OneTimeWorkRequest) {
        WorkManager.getInstance(context).enqueueUniqueWork(name, ExistingWorkPolicy.REPLACE, work)
    }

    /** Takes away the notices of `withdraw`, and where `times` says so has
        the messages looked at at `at`, and at `online` once there is a
        network, or never where one is negative. Answers whether Android
        stored that. Nothing is thrown into the caller. Never called on the
        main thread. */
    @JvmStatic fun messages(context: Context, withdraw: String, times: Boolean, at: Long, online: Long): Boolean = try {
        val app = context.applicationContext
        val manager = app.getSystemService(NotificationManager::class.java)
        val gone = JSONArray(withdraw)
        for (i in 0 until gone.length()) manager.cancel(gone.getString(i), NOTICE)
        !times || listOf(looks(app, MESSAGES, at, false), looks(app, MESSAGES_ONLINE, online, true)).all { it }
    } catch (failure: Exception) {
        Log.w("chord-phone", "Android did not take what it was asked of messages: ${failure.javaClass.name}")
        false
    }

    private fun looks(app: Context, name: String, at: Long, network: Boolean): Boolean = stored({ Log.w("chord-phone", it) }) {
        val queue = WorkManager.getInstance(app)
        val asked = if (at < 0) queue.cancelUniqueWork(name)
            else queue.enqueueUniqueWork(name, ExistingWorkPolicy.REPLACE, messagesRequest(at, System.currentTimeMillis(), network))
        asked.result
    }

    @Volatile var unlocked = false

    @Synchronized fun lock(app: Context, locked: Boolean) {
        if (unlocked == !locked) return
        unlocked = !locked
        val manager = app.getSystemService(NotificationManager::class.java)
        manager.activeNotifications.filter { it.id == NOTICE }.forEach {
            if (locked) {
                val hidden = it.notification.publicVersion ?: return@forEach
                val left = left(hidden.extras.getLong(UNTIL), System.currentTimeMillis())
                manager.notify(it.tag, NOTICE, if (left == null) hidden
                    else Notification.Builder.recoverBuilder(app, hidden).setTimeoutAfter(left).build())
            } else receive(app, mapOf("id" to it.tag))
        }
    }

    fun receive(context: Context, data: Map<String, String>): UUID? {
        val id = wakeId(data) ?: return null
        return enqueue(context.applicationContext, id)
    }

    fun clearNotices(app: Context) {
        val manager = app.getSystemService(NotificationManager::class.java)
        manager.activeNotifications.filter { it.id == NOTICE }.forEach { manager.cancel(it.tag, NOTICE) }
    }

    @JvmStatic fun sync(context: Context, clear: Boolean) {
        val app = context.applicationContext
        if (clear) {
            problem = ""
            val queue = WorkManager.getInstance(app)
            queue.cancelUniqueWork("push-now")
            queue.cancelUniqueWork("push-refresh")
            queue.cancelUniqueWork(MESSAGES)
            queue.cancelUniqueWork(MESSAGES_ONLINE)
            Mailing.stop(app)
            clearNotices(app)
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
    private external fun run(app: Context, folder: String, messages: String, wake: String): Boolean

    // Android 11 requires a foreground notice for expedited work.
    override fun getForegroundInfo() = ForegroundInfo(313, notices.notice("checking")
        .setContentText("Checking notifications").build())

    override fun doWork(): Result {
        val id = inputData.getString("id") ?: return Result.failure()
        val age = System.currentTimeMillis() - inputData.getLong("received", 0)
        val registration = id == "registration"
        // A wake grows old. What is looked at by a clock does not.
        if (!registration && id != MESSAGES && (age !in 0 until WINDOW_MS || runAttemptCount >= 6)) return Result.success()
        if (!applicationContext.getSystemService(UserManager::class.java).isUserUnlocked) return Result.retry()
        if (!registration && id.isNotEmpty() && !notices.eligible()) {
            Notifications.register(applicationContext)
            return Result.success()
        }
        return try {
            System.loadLibrary("chord_phone_lib")
            if (run(applicationContext, applicationContext.dataDir.absolutePath, applicationContext.noBackupFilesDir.absolutePath, id)) Result.retry()
            else Result.success()
        } catch (_: Exception) {
            Result.retry()
        }
    }

    fun allowed() = PushAddress.available && notices.eligible() && notices.services()

    fun stillAllowed() = !isStopped && allowed()

    fun address(): String? = resolveAddress(PushAddress::current)

    fun registered(result: String) {
        val seconds = result.toLongOrNull()
        Notifications.problem = if (seconds == null) result else ""
        Notifications.changed?.invoke()
        if (seconds != null) Notifications.schedule(applicationContext, seconds)
        else WorkManager.getInstance(applicationContext).cancelUniqueWork("push-refresh")
    }

    // Rust calls this before releasing the account lock. Details are used only to build the private notice.
    fun deliver(actions: String) {
        notices.deliver(actions, stopped = isStopped)
    }

    /** Shows a notice of a message. Answers whether that is done, which it
        also is where the user blocks its channel. With all notices off it is
        shown once they are allowed. */
    fun tell(actions: String): Boolean = try {
        !isStopped && notices.eligible() && run { notices.deliver(actions); true }
    } catch (failure: Exception) {
        Log.w("chord-phone", "Android did not take a notice: ${failure.javaClass.name}")
        false
    }
}

internal class Notices(private val app: Context) {
    private val manager = app.getSystemService(NotificationManager::class.java)

    fun services() = runCatching { app.packageManager.getApplicationInfo("com.google.android.gms", 0).enabled }.getOrDefault(false)

    fun state(asked: Boolean): String {
        channels.keys.forEach { channel(it) }
        return JSONObject().put("problem", if (PushAddress.available) Notifications.problem else "noFcm").put("services", services()).put("enabled", eligible()).put("asked", asked)
            .put("blocked", JSONArray(blockedChannels { manager.getNotificationChannel(it)?.importance }))
            .toString()
    }

    private fun channel(id: String) {
        manager.createNotificationChannel(NotificationChannel(id, channels[id] ?: if (id == "checking") "Checking notifications" else "Session alerts", importance(id)))
    }

    fun notice(id: String): Notification.Builder {
        channel(id)
        return Notification.Builder(app, id)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setOnlyAlertOnce(true)
    }

    fun eligible() = manager.areNotificationsEnabled()

    fun deliver(actions: String, stopped: Boolean = false) = synchronized(Notifications) {
        val result = JSONObject(actions)
        if (result.getBoolean("clear")) Notifications.clearNotices(app)
        val cancel = result.getJSONArray("cancel")
        for (i in 0 until cancel.length()) manager.cancel(cancel.getString(i), NOTICE)
        if (stopped || !eligible()) return@synchronized
        val show = result.optJSONArray("show")
        val id = show?.getString(0) ?: result.optString("update", "")
        if (show == null && manager.activeNotifications.none { it.id == NOTICE && it.tag == id }) return@synchronized
        val details = result.optJSONObject("details")
        val kind = noticeChannel(details?.optString("kind") ?: result.optString("cachedKind"))
        if (kind == "generic" && mayBeBlocked(blockedChannels { manager.getNotificationChannel(it)?.importance })) return@synchronized
        if (manager.getNotificationChannel(kind)?.importance == NotificationManager.IMPORTANCE_NONE) {
            manager.cancel(id, NOTICE)
            return@synchronized
        }
        val tap = PendingIntent.getActivity(app, 0,
            Intent(app, MainActivity::class.java).setAction("chord.open").setIdentifier(id),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val timeout = (show?.getLong(1) ?: details!!.getLong("remaining")) * 1000
        val until = Bundle().apply { putLong(UNTIL, System.currentTimeMillis() + timeout) }
        fun base() = notice(kind).setContentIntent(tap).setAutoCancel(true).setTimeoutAfter(timeout).addExtras(until)
            .setAllowSystemGeneratedContextualActions(false)
            .addAction(Notification.Action.Builder(null, "Open", tap).build())
        val publicNotice = base().setContentText("A session needs you").build()
        val builder = base().setPublicVersion(publicNotice)
        if (details != null && Notifications.unlocked && !deviceLocked(app)) {
            val hidden = details.optBoolean("hidden") && (kind == "question" || kind == "finished")
            val about = if (details.isNull("about")) null else details.getString("about")
            val fields = if (about == null) listOf("title", "text") else listOf("text", "title")
            val text = if (hidden) "" else fields.mapNotNull { if (details.isNull(it)) null else details.getString(it) }
                .filter { it.isNotBlank() }.joinToString(if (about == null) ": " else "\n")
            val place = listOf("project", "name").mapNotNull { if (details.isNull(it)) null else details.getString(it) }.joinToString(" on ")
            val harness = if (details.isNull("harness")) null else details.getString("harness")
            builder.setSubText(if (hidden) null else place)
                .setContentTitle(noticeTitle(kind, harness, place, about, hidden))
                .setContentText(text).setStyle(Notification.BigTextStyle().bigText(text))
        } else builder.setContentText("A session needs you")
        manager.notify(id, NOTICE, builder.build())
    }
}
