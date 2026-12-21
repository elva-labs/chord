package com.elvalabs.chord

import com.google.android.gms.tasks.Tasks
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import java.util.concurrent.TimeUnit

class ChordMessagingService : FirebaseMessagingService() {
    // Resolve the latest address in the worker. A stale queued change
    // must not replace a newer token, even across process death.
    override fun onNewToken(token: String) = Notifications.register(applicationContext)

    override fun onMessageReceived(message: RemoteMessage) {
        if (message.notification == null) Notifications.receive(this, message.data)
    }
}

internal object PushAddress {
    const val available = true
    fun current(): String = Tasks.await(FirebaseMessaging.getInstance().token, 10, TimeUnit.SECONDS)
}
