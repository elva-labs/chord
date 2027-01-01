package com.elvalabs.chord

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayDiagnosticsTest {
  @Test fun elapsedTimesAreLimitedToKnownStages() {
    for (event in listOf("renewed", "renewed 0", "renewed 27", "follow-hello 15ms", "follow-live 830ms", "follow-retry 5000ms",
                         "conversation-drawn 102ms cache 4ms follow 12ms snapshot - history -", "follow-list", "follow-replay", "session-ended gap")) {
      assertTrue("1234 $event".matches(diagnosticLine))
    }
    for (event in listOf("conversation-drawn 12ms cache a follow - snapshot - history -", "renewed 2ms", "renewed 2 peer", "connected 12ms", "follow-hello peer2", "follow-live 20ms /path", "follow-retry 10.1.1.1")) {
      assertFalse("1234 $event".matches(diagnosticLine))
    }
  }
}
