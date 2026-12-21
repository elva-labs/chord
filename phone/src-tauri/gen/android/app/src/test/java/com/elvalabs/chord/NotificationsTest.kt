package com.elvalabs.chord

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotificationsTest {
    @Test fun aProviderChangeReadsTheCurrentAddress() {
        var address: String? = null
        val provider = { address }
        assertNull(resolveAddress(provider))
        address = "first"
        assertEquals("first", resolveAddress(provider))
        address = "replacement"
        assertEquals("replacement", resolveAddress(provider))
        assertEquals("", resolveAddress { error("temporary failure") })
    }

    @Test fun refreshPrecedesTheServerDeadline() {
        assertEquals(29 * 86400L, refreshDelay(30 * 86400L))
        assertEquals(90L, refreshDelay(100))
        assertEquals(1L, refreshDelay(0))
    }

    @Test fun onlyWorkIsSilent() {
        assertEquals(2, importance("checking"))
        for (kind in channels.keys + listOf(null, "unknown")) {
            assertEquals(kind?.takeIf { it in channels } ?: "generic", noticeChannel(kind))
            assertEquals(3, importance(noticeChannel(kind)))
        }
    }

    @Test fun titlesUseTheSessionAgent() {
        assertEquals("Claude asks in chord on studio", noticeTitle("question", "claude-code", "chord on studio"))
        assertEquals("Claude wants to run a command", noticeTitle("permission", "claude", ""))
        assertEquals("Codex asks a question", noticeTitle("question", "codex", ""))
        assertEquals("Finished", noticeTitle("finished", null, ""))
    }

    @Test fun permissionAndChannels() {
        assertEquals(false, needsPrompt(32, false))
        assertEquals(true, needsPrompt(33, false))
        assertEquals(false, needsPrompt(37, true))
        assertEquals(listOf("Questions", "Permissions", "Finished turns"), channels.values.toList())
        assertEquals(listOf("permission"), blockedChannels { if (it == "permission") 0 else 3 })
        assertEquals(emptyList<String>(), blockedChannels { null })
    }

    @Test fun onlyOneCanonicalWireIdReachesWorkManager() {
        val id = "AQEBAQEBAQEBAQEBAQEBAQ"
        assertEquals(id, wakeId(mapOf("id" to id)))
        assertNull(wakeId(mapOf("id" to id, "text" to "private")))
        assertNull(wakeId(mapOf("id" to id.dropLast(1) + "R")))
        assertNull(wakeId(mapOf("id" to "../")))
        assertNull(wakeId(emptyMap()))
    }
}
