package com.elvalabs.chord

import androidx.work.BackoffPolicy
import androidx.work.NetworkType
import androidx.work.OutOfQuotaPolicy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CompletableFuture

class MailingTest {
    @Test fun itWaitsForANetworkAndBacksOff() {
        val work = mailRequest(37).workSpec
        assertEquals(NetworkType.CONNECTED, work.constraints.requiredNetworkType)
        assertEquals(BackoffPolicy.EXPONENTIAL, work.backoffPolicy)
        assertEquals(30_000L, work.backoffDelayDuration)
        assertEquals(MailWorker::class.java.name, work.workerClassName)
    }

    @Test fun theRequestSaysNothingOfTheMessages() {
        val work = mailRequest(37)
        assertEquals(0, work.workSpec.input.size())
        assertEquals(setOf(MailWorker::class.java.name), work.tags)
    }

    @Test fun aRequestThatIsNotStoredIsSaidWithoutWhatItHolds() {
        val said = mutableListOf<String>()
        val failed = CompletableFuture<Unit>().apply { completeExceptionally(IllegalStateException("secret words")) }
        assertFalse(stored(said::add) { failed })
        assertFalse(stored(said::add) { throw IllegalArgumentException("secret words") })
        assertFalse(stored(said::add, wait = 0) { CompletableFuture<Unit>() })
        assertEquals(
            listOf("java.lang.IllegalStateException", "java.lang.IllegalArgumentException", "java.util.concurrent.TimeoutException"),
            said.map { it.substringAfterLast(": ") },
        )
        assertFalse(said.any { "secret" in it })
    }

    @Test fun aRequestThatIsStoredIsNotSaid() {
        assertTrue(stored({ error(it) }) { CompletableFuture.completedFuture(Unit) })
    }

    @Test fun itIsExpeditedOnlyWhereThatShowsNoNotification() {
        assertFalse(mailRequest(30).workSpec.expedited)
        val work = mailRequest(31).workSpec
        assertTrue(work.expedited)
        assertEquals(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST, work.outOfQuotaPolicy)
    }
}
