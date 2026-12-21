package com.elvalabs.chord

import android.app.Notification
import android.app.NotificationManager
import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.WorkInfo
import androidx.work.WorkManager
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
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
        val work = requireNotNull(Notifications.receive(app, mapOf("id" to id)))
        val result = runBlocking {
            withTimeout(60_000) {
                WorkManager.getInstance(app).getWorkInfoByIdFlow(work)
                    .first { it?.state?.isFinished == true }
            }
        }
        assertEquals(WorkInfo.State.SUCCEEDED, result?.state)
        assertTrue(manager.activeNotifications.none { it.tag == id })
    }

    @Test fun genericNoticeIsPrivateAndWithdrawnById() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = app.getSystemService(NotificationManager::class.java)
        val notices = Notices(app)
        val id = java.util.UUID.randomUUID().toString()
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
                assertEquals(null, version.contentIntent)
            }
        } finally {
            notices.deliver("""{"clear":false,"cancel":["$id"]}""")
        }
        runBlocking {
            withTimeout(10_000) {
                while (posted() != null) kotlinx.coroutines.yield()
            }
        }
    }
}
