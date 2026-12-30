package com.elvalabs.chord

import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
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
        assertEquals("Claude asks about 2 mockups", noticeTitle("question", "claude-code", "studio", "2 mockups"))
        assertEquals("Claude asks", noticeTitle("question", "claude-code", "studio", "an image", true))
        assertEquals("Claude asks in chord on studio", noticeTitle("question", "claude-code", "chord on studio"))
        assertEquals("Claude wants to run a command", noticeTitle("permission", "claude", ""))
        assertEquals("Codex asks a question", noticeTitle("question", "codex", ""))
        assertEquals("Finished", noticeTitle("finished", null, ""))
        assertEquals("Finished", noticeTitle("finished", "claude", "secret", "2 mockups", true))
        assertEquals("Message not sent to chord on studio", noticeTitle("message", "claude", "chord on studio"))
        assertEquals("Message not sent", noticeTitle("message", null, ""))
    }

    @Test fun permissionAndChannels() {
        assertEquals(false, needsPrompt(32, false))
        assertEquals(true, needsPrompt(33, false))
        assertEquals(false, needsPrompt(37, true))
        assertEquals("never asked", false, wasAsked(33, false, false, false))
        assertEquals("asked by this app", true, wasAsked(33, false, true, false))
        assertEquals("refused before", true, wasAsked(33, false, false, true))
        assertEquals("allowed", true, wasAsked(33, true, false, false))
        assertEquals("nothing to ask", true, wasAsked(32, false, false, false))
        assertEquals(listOf("Questions", "Permissions", "Finished turns", "Messages not sent"), channels.values.toList())
        assertEquals(listOf("permission"), blockedChannels { if (it == "permission") 0 else 3 })
        assertEquals(emptyList<String>(), blockedChannels { null })
        assertEquals(false, mayBeBlocked(listOf("message")))
        assertEquals(true, mayBeBlocked(listOf("message", "finished")))
    }

    @Test fun messagesAreLookedAtAtTheirTimeAlsoWithoutANetwork() {
        val work = messagesRequest(90_000, 30_000, false).workSpec
        assertEquals(60_000L, work.initialDelay)
        assertEquals(NetworkType.NOT_REQUIRED, work.constraints.requiredNetworkType)
        assertEquals(mapOf<String, Any?>("id" to "messages"), work.input.keyValueMap)
        val again = messagesRequest(0, 30_000, true).workSpec
        assertEquals(0L, again.initialDelay)
        assertEquals(NetworkType.CONNECTED, again.constraints.requiredNetworkType)
        assertNull(wakeId(mapOf("id" to "messages")))
    }

    // A look that ran while they were off has used up the time it was planned at.
    @Test fun messagesAreLookedAtOnceNoticesAreAllowedAgain() {
        fun asked(allowed: Boolean) = mutableMapOf<String, OneTimeWorkRequest>().also { registers(allowed, 30_000, it::put) }
        assertEquals(setOf("push-now"), asked(false).keys)
        val asked = asked(true)
        assertEquals(setOf("push-now", "messages"), asked.keys)
        val look = asked.getValue("messages").workSpec
        assertEquals(0L, look.initialDelay)
        assertEquals(NetworkType.NOT_REQUIRED, look.constraints.requiredNetworkType)
        assertEquals("messages", look.input.getString("id"))
        assertEquals("registration", asked.getValue("push-now").workSpec.input.getString("id"))
    }

    @Test fun aNoticePostedAnewKeepsTheTimeItGoes() {
        assertEquals(40_000L, left(100_000, 60_000))
        assertEquals(1L, left(100_000, 200_000))
        assertNull(left(0, 60_000))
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
