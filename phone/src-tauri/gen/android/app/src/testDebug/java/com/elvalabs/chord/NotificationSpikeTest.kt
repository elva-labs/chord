package com.elvalabs.chord

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationSpikeTest {
    @Test
    fun onlyFreshWorkFromThisProcessCanRun() {
        assertTrue(firstSpikeAttempt(processId, 0))
        assertFalse(firstSpikeAttempt(processId, 1))
        assertFalse(firstSpikeAttempt("another process", 0))
        assertFalse(firstSpikeAttempt(null, 0))
    }

    @Test
    fun acceptsExactlyOneOpaqueId() {
        val id = "0123456789abcdef0123456789abcdef"
        assertTrue(validSpikeId(setOf("id"), id))
        assertFalse(validSpikeId(setOf("id", "text"), id))
        assertFalse(validSpikeId(emptySet(), id))
        assertFalse(validSpikeId(setOf("id"), null))
        assertFalse(validSpikeId(setOf("id"), ""))
        assertFalse(validSpikeId(setOf("id"), "https://example.com"))
        assertFalse(validSpikeId(setOf("id"), id + "0"))
    }
}
