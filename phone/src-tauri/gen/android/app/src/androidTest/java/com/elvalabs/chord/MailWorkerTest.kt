package com.elvalabs.chord

import androidx.test.platform.app.InstrumentationRegistry
import androidx.work.WorkInfo
import androidx.work.WorkManager
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MailWorkerTest {
    // The real worker, without an Activity, an account or a message.
    @Test fun workWithNothingToHandOverEnds() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        assertTrue(Mailing.schedule(app))
        val done = runBlocking {
            withTimeout(60_000) {
                WorkManager.getInstance(app).getWorkInfosForUniqueWorkFlow("mail")
                    .first { it.isNotEmpty() && it.all { work -> work.state.isFinished } }
            }
        }
        assertEquals(listOf(WorkInfo.State.SUCCEEDED), done.map { it.state })
    }
}
