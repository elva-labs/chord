package com.elvalabs.chord

import android.app.Notification
import android.app.NotificationManager
import android.util.Base64
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.WorkInfo
import androidx.work.WorkManager
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationWorkerTest {
    // The device test build has no issuer. This exercises the real worker,
    // trust store and Keystore without an Activity or an account.
    @Test fun coldWakeWithoutAnAccountStaysSilent() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = app.getSystemService(NotificationManager::class.java)
        assertTrue(manager.areNotificationsEnabled())
        val id = "AQEBAQEBAQEBAQEBAQEBAQ"
        wake(id)
        assertTrue(manager.activeNotifications.none { it.tag == id })
    }

    @Test fun genericNoticeIsPrivateAndWithdrawnById() = checkWithdrawal(false)

    @Test fun aStoppedWorkerStillClearsNotices() = checkWithdrawal(true)

    private fun checkWithdrawal(clear: Boolean) {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = app.getSystemService(NotificationManager::class.java)
        val notices = Notices(app)
        val id = java.util.UUID.randomUUID().toString()
        val replacement = java.util.UUID.randomUUID().toString()
        fun posted() = manager.activeNotifications.firstOrNull { it.tag == id }?.notification
        try {
            notices.deliver("""{"show":["$id",60],"clear":false,"cancel":[]}""")
            runBlocking {
                withTimeout(10_000) {
                    while (posted() == null) kotlinx.coroutines.yield()
                }
            }
            val notice = requireNotNull(posted())
            assertEquals(Notification.VISIBILITY_PRIVATE, notice.visibility)
            for (version in listOf(notice, notice.publicVersion)) {
                assertEquals("A session needs you", version.extras.getString(Notification.EXTRA_TEXT))
                assertTrue(version.contentIntent != null)
            }
        } finally {
            val cancel = if (clear) "[]" else """["$id"]"""
            notices.deliver("""{"clear":$clear,"cancel":$cancel,"show":["$replacement",60]}""", stopped = true)
        }
        runBlocking {
            withTimeout(10_000) {
                while (posted() != null) kotlinx.coroutines.yield()
            }
        }
        assertTrue(manager.activeNotifications.none { it.tag == replacement })
    }
}

private fun wake(id: String) {
    val app = InstrumentationRegistry.getInstrumentation().targetContext
    val work = requireNotNull(Notifications.receive(app, mapOf("id" to id)))
    val result = runBlocking {
        withTimeout(60_000) {
            WorkManager.getInstance(app).getWorkInfoByIdFlow(work)
                .first { it?.state?.isFinished == true }
        }
    }
    assertEquals(WorkInfo.State.SUCCEEDED, result?.state)
}

@SdkSuppress(maxSdkVersion = 30)
class NotificationTapTest {
    // The device check taps the notice after instrumentation exits. Each
    // id goes through the same expedited work as a data-only FCM wake.
    // The build has no issuer, so replay the Rust inbox's delivery here.
    @Test
    fun permissionWakes() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = app.getSystemService(NotificationManager::class.java)
        val notices = Notices(app)
        val encoded = requireNotNull(InstrumentationRegistry.getArguments().getString("inbox"))
        val wakes = JSONObject(String(Base64.decode(encoded, Base64.DEFAULT))).getJSONArray("wakes")
        assertEquals(5, wakes.length())
        fun active() = manager.activeNotifications.filter { it.tag != null }
        val id = wakes.getJSONObject(3).getString("id")
        for (i in 0 until wakes.length()) {
            val answer = wakes.getJSONObject(i)
            wake(answer.getString("id"))
            if (i < 3) assertTrue(answer.isNull("show"))
            notices.deliver(answer.toString())
            if (i < 3) {
                assertTrue(active().isEmpty())
                continue
            }
            runBlocking {
                withTimeout(10_000) {
                    while (active().none { it.tag == id }) kotlinx.coroutines.delay(50)
                }
            }
            val posted = active().single()
            assertEquals(id, posted.tag)
            val notice = posted.notification
            assertEquals("permission", notice.channelId)
            assertEquals(Notification.VISIBILITY_PRIVATE, notice.visibility)
            assertTrue(notice.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
            for (version in listOf(notice, notice.publicVersion)) {
                assertEquals("A session needs you", version.extras.getString(Notification.EXTRA_TEXT))
                assertTrue(version.extras.getCharSequence(Notification.EXTRA_TITLE).isNullOrEmpty())
                assertEquals("Open", version.actions.single().title.toString())
                assertEquals(notice.contentIntent, version.contentIntent)
            }
        }
    }
}
