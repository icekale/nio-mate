package io.github.icekale.niomate

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import java.net.Inet4Address
import java.net.InetAddress
import java.net.Proxy
import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** 在局域网里找服务器，逐个地址问一遍。Docker 版在桥接网络里，发不出自动发现的广播，所以由手机来找。 */
fun findServers(context: Context): List<String> {
    val tries = homeAddresses(context).distinct().map { address ->
        Callable {
            val url = "http://$address:17861"
            val health = open("$url/health", Proxy.NO_PROXY)
            health.connectTimeout = 800
            health.readTimeout = 1_000
            url.takeIf { isMate(health) }
        }
    }
    val pool = Executors.newFixedThreadPool(64)
    try {
        return pool.invokeAll(tries, 8, TimeUnit.SECONDS).mapNotNull { runCatching { it.get() }.getOrNull() }
    } finally {
        pool.shutdownNow()
    }
}

/** 开着 VPN 时，当前网络是 VPN 的，要找的是它下面的 Wi-Fi。 */
@Suppress("DEPRECATION")
private fun homeAddresses(context: Context): List<String> {
    val networks = context.getSystemService(ConnectivityManager::class.java)
    return networks.allNetworks.filter { network ->
        val can = networks.getNetworkCapabilities(network)
        can != null && !can.hasTransport(NetworkCapabilities.TRANSPORT_VPN) && !can.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)
    }.flatMap { networks.getLinkProperties(it)?.linkAddresses.orEmpty() }.flatMap { neighbours(it.address, it.prefixLength) }
}

/** 同一个局域网里的地址。网络很大时只找离得最近的 254 个。 */
fun neighbours(address: InetAddress, prefix: Int): List<String> {
    if (address !is Inet4Address || !address.isSiteLocalAddress || prefix > 30) return emptyList()
    val size = 1 shl (32 - maxOf(prefix, 24))
    val bytes = address.address.map { it.toInt() and 255 }
    val first = bytes[3] / size * size
    return (first + 1..first + size - 2).map { "${bytes[0]}.${bytes[1]}.${bytes[2]}.$it" }
}
