package com.elvalabs.chord

import java.net.Inet4Address
import java.net.InetAddress
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DirectTest {
  @Test fun anActivityThatReportsBeforeThePluginAttachesKeepsTheLatestView() {
    val changes = mutableListOf<String>()
    val question = LocalQuestion()
    question.view("+first")
    question.view("")
    question.view("+current")
    question.view("-current")
    question.follow { changes += it }
    assertEquals(listOf("current"), changes)
    assertFalse(question.take("current", true))
    question.view("-current")
    question.view("")
    assertEquals(listOf("current", ""), changes)
  }

  @Test fun aNewPageClearsTheSelectionEvenAfterTheActivityWasReplaced() {
    val changes = mutableListOf<String>()
    val first = LocalQuestion()
    first.follow { changes += it }
    first.view("+a")
    first.view("")
    assertFalse(first.take("a", true))
    first.view("+b")
    first.follow(null)
    LocalQuestion().follow { changes += it }
    first.view("+late")
    assertEquals(listOf("", "a", "", "b", ""), changes)
  }

  @Test fun onlyAnOfferForTheFreeConversationCanUseItsOneQuestion() {
    val question = LocalQuestion()
    val changes = mutableListOf<String>()
    question.follow { changes += it }
    fun view(value: String) = question.view(value)
    view("+a")
    assertFalse(question.take("b", true))
    assertFalse(question.take("a", false))
    assertFalse(question.take("a", true))
    view("+b")
    view("-b")
    view("+b")
    assertFalse(question.take("b", true))
    view("")
    view("+b")
    assertTrue(question.take("b", true))
    assertFalse(question.take("b", true))
    assertEquals(listOf("", "a", "b", "", "b"), changes)
  }

  @Test fun onlyAndroid17CanAskAndOnlyOnceByItself() {
    for (sdk in 30..36) assertEquals(LocalPermission.ALLOWED, localPermission(sdk, false, false, false))
    assertEquals(LocalPermission.FIRST, localPermission(37, false, false, false))
    assertEquals(LocalPermission.ALLOWED, localPermission(37, true, true, false))
    assertEquals(LocalPermission.RETRY, localPermission(37, false, true, true))
    assertEquals(LocalPermission.SETTINGS, localPermission(37, false, true, false))
  }

  @Test fun aVpnOrCellularTransportDisqualifiesTheUnderlyingWifi() {
    assertTrue(physicalNetwork(true, false, false, false, true))
    assertTrue(physicalNetwork(false, true, false, false, true))
    assertFalse(physicalNetwork(false, false, false, false, true))
    assertFalse(physicalNetwork(true, false, true, false, true))
    assertFalse(physicalNetwork(true, false, false, true, true))
    assertFalse(physicalNetwork(false, true, false, false, false))
  }

  @Test fun onlyOnePrivateIpv4EvenBeforeCheckingItsPrefix() {
    fun address(ip: String, prefix: Int) = LocalAddress(InetAddress.getByName(ip) as Inet4Address, prefix)
    val local = address("192.168.10.3", 24)
    val other = address("172.16.0.4", 31)
    val public = address("192.0.2.1", 24)
    assertEquals(local, localAddress(listOf(local, public)))
    assertNull(localAddress(listOf(public)))
    assertNull(localAddress(listOf(local, other)))
    assertNull(localAddress(listOf(other)))
    assertNull(localAddress(listOf(address("10.0.1.1", 15))))
  }
}
