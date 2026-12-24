package com.elvalabs.chord

import android.content.Context
import android.os.Build
import android.util.Log
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.concurrent.ExecutionException
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit

private const val MAIL = "mail"
private const val BACKOFF_SECONDS = 30L
private const val STORE_SECONDS = 2L

/** Android 11 runs expedited work only behind a notification, so there it
    is ordinary work. */
internal fun mailRequest(api: Int): OneTimeWorkRequest {
    val work = OneTimeWorkRequestBuilder<MailWorker>()
        .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, BACKOFF_SECONDS, TimeUnit.SECONDS)
        .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
    if (api >= Build.VERSION_CODES.S) work.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
    return work.build()
}

/** Waits until the request that `enqueue` makes is stored. Where it is not,
    the log gets the kind of failure alone, and the caller asks again. */
internal fun stored(log: (String) -> Unit, wait: Long = STORE_SECONDS, enqueue: () -> Future<*>): Boolean = try {
    enqueue().get(wait, TimeUnit.SECONDS)
    true
} catch (failure: Exception) {
    val why = (failure as? ExecutionException)?.cause ?: failure
    log("Android did not store the work for sealed messages: ${why.javaClass.name}")
    false
}

/** Asks Android to hand the sealed messages over to the account once there
    is a network, whether or not the app is open by then. The request holds
    nothing of the messages. */
internal object Mailing {
    /** Whether Android stored the request, which it does off the calling
        thread. Never called on the main thread. */
    // What waits after a failure starts over, so a new message goes at once.
    @JvmStatic fun schedule(context: Context): Boolean = stored({ Log.w("chord-phone", it) }) {
        WorkManager.getInstance(context.applicationContext)
            .enqueueUniqueWork(MAIL, ExistingWorkPolicy.REPLACE, mailRequest(Build.VERSION.SDK_INT))
            .result
    }

    fun stop(context: Context) {
        WorkManager.getInstance(context.applicationContext).cancelUniqueWork(MAIL)
    }
}

/** Sends the files the app sealed. It needs no key, sign-in or open app. */
class MailWorker(context: Context, parameters: WorkerParameters) : Worker(context, parameters) {
    /** Whether something is still to be handed over. */
    private external fun run(app: Context, messages: String, account: String): Boolean

    override fun doWork(): Result = try {
        System.loadLibrary("chord_phone_lib")
        val app = applicationContext
        if (run(app, app.noBackupFilesDir.absolutePath, app.dataDir.absolutePath)) Result.retry()
        else Result.success()
    } catch (_: Exception) {
        Result.retry()
    }

    // Rust asks before each message.
    fun stopped() = isStopped
}
