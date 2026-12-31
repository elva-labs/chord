package com.elvalabs.chord

import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import app.tauri.plugin.JSObject
import java.net.Inet4Address
import java.net.NetworkInterface
import org.json.JSONArray

internal const val LOCAL = "android.permission.ACCESS_LOCAL_NETWORK"

internal enum class LocalPermission { ALLOWED, FIRST, RETRY, SETTINGS }

/** The page sends + for a free conversation, - for a busy one, and an empty string on close. */
internal class LocalQuestion {
  private var device = ""
  private var free = false
  private var viewing: ((String) -> Unit)? = null

  /** A replacement activity can hear the page before the plugin attaches. */
  fun follow(listener: ((String) -> Unit)?) {
    viewing = listener
    listener?.invoke(device)
  }

  fun view(view: String) {
    val next = view.drop(1)
    // A replacement activity starts empty while the relay can still hold a selection.
    if (device != next || view.isEmpty()) {
      device = next
      free = view.startsWith("+")
      viewing?.invoke(device)
    } else if (!view.startsWith("+")) free = false
  }

  fun take(offer: String, keyboardHidden: Boolean): Boolean {
    if (offer.isEmpty() || device != offer || !free) return false
    free = false
    return keyboardHidden
  }
}

internal fun localPermission(sdk: Int, granted: Boolean, asked: Boolean, rationale: Boolean) = when {
  sdk < 37 || granted -> LocalPermission.ALLOWED
  !asked -> LocalPermission.FIRST
  rationale -> LocalPermission.RETRY
  else -> LocalPermission.SETTINGS
}

internal fun physicalNetwork(wifi: Boolean, ethernet: Boolean, cellular: Boolean, vpn: Boolean, trusted: Boolean) =
  (wifi || ethernet) && !cellular && !vpn && trusted

internal data class LocalAddress(val ip: Inet4Address, val prefix: Int)

internal fun localAddress(addresses: List<LocalAddress>): LocalAddress? =
  addresses.filter { it.ip.isSiteLocalAddress }.singleOrNull()?.takeIf { it.prefix in 16..30 }

internal data class LocalNetwork(
  val handle: Long, val index: Int, val local: LocalAddress, val others: List<String>
) {
  fun report(allowed: Boolean) = JSObject().put("handle", handle).put("index", index)
    .put("ip", local.ip.hostAddress).put("prefix", local.prefix).put("others", JSONArray(others)).put("allowed", allowed)
}

/** A Network can change properties without a change of handle. */
internal fun localNetwork(manager: ConnectivityManager, blocked: (String) -> Unit = {}): LocalNetwork? {
  fun stop(reason: String): LocalNetwork? {
    blocked(reason)
    return null
  }
  return runCatching {
    val network = manager.activeNetwork ?: return stop("offline")
    val caps = manager.getNetworkCapabilities(network) ?: return stop("offline")
    val trusted = listOf(
      NetworkCapabilities.NET_CAPABILITY_TRUSTED, NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED,
      NetworkCapabilities.NET_CAPABILITY_VALIDATED, NetworkCapabilities.NET_CAPABILITY_INTERNET,
      NetworkCapabilities.NET_CAPABILITY_NOT_VPN
    ).all { caps.hasCapability(it) } && !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_CAPTIVE_PORTAL)
    if (!physicalNetwork(
        caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI), caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
        caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR), caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN), trusted
      )) return stop(if (trusted) "transport" else "untrusted")
    val properties = manager.getLinkProperties(network) ?: return stop("interface")
    val iface = NetworkInterface.getByName(properties.interfaceName ?: return stop("interface")) ?: return stop("interface")
    if (iface.index <= 0 || !iface.isUp || iface.isLoopback || iface.isPointToPoint || iface.isVirtual) return stop("interface")
    val address = localAddress(properties.linkAddresses.mapNotNull {
      val ip = it.address as? Inet4Address ?: return@mapNotNull null
      LocalAddress(ip, it.prefixLength)
    }) ?: return stop("address")
    val others = NetworkInterface.getNetworkInterfaces().toList().flatMap { it.inetAddresses.toList() }
      .filterIsInstance<Inet4Address>().map { it.hostAddress ?: return stop("address") }.sorted()
    val ip = address.ip.hostAddress ?: return stop("address")
    if (ip !in others || manager.activeNetwork != network) return stop("changed")
    LocalNetwork(network.networkHandle, iface.index, address, others)
  }.getOrElse { stop("interface") }
}
