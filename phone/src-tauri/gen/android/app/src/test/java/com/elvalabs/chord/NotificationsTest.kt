package com.elvalabs.chord

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class NotificationsTest {
    @Test fun onlyOneCanonicalWireIdReachesWorkManager() {
        val id = "AQEBAQEBAQEBAQEBAQEBAQ"
        assertEquals(id, wakeId(mapOf("id" to id)))
        assertNull(wakeId(mapOf("id" to id, "text" to "private")))
        assertNull(wakeId(mapOf("id" to id.dropLast(1) + "R")))
        assertNull(wakeId(mapOf("id" to "../")))
        assertNull(wakeId(emptyMap()))
    }
}
