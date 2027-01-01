package io.github.icekale.niomate

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.net.InetSocketAddress
import java.net.Proxy
import java.util.concurrent.Executor

/** 在外面连到服务器：经应用内的 Tailscale，或走外网地址，见 tailnet/tailnet.go。都没有设置时，这个库不会载入。 */
object Tailnet {
    @JvmStatic private external fun open(dir: String, name: String, english: Boolean): Int
    @JvmStatic private external fun allow(server: String, device: String, public: String)
    @JvmStatic private external fun networkChanged()
    @JvmStatic private external fun logout()
    /** 开始登录。返回失败的原因，成功时为空。 */
    @JvmStatic external fun start(): String
    @JvmStatic external fun status(): String
    /** 经 Tailscale 连一次服务器。返回失败的原因，成功时为空。 */
    @JvmStatic external fun check(server: String): String

    private var port = 0
    private var webView = false

    /** 老的 WebView 不能设置代理。查询会载入 WebView，没有打开外网访问时后台任务不用查。 */
    val supported by lazy {
        WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE) &&
            WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE_REVERSE_BYPASS)
    }

    /** 打开了应用内的 Tailscale。填了外网地址时不用它，但保留登录。 */
    fun loggedIn(context: Context) = context.settings().getBoolean("tailnet", false) && supported

    /** 服务器在外网的 https 地址，例如 Cloudflare Tunnel。 */
    fun outside(context: Context): String? = context.settings().getString("outside", null)?.takeIf { supported }

    fun setOutside(context: Context, address: String?) = context.settings().edit().putString("outside", address).apply()

    fun enabled(context: Context) = loggedIn(context) || outside(context) != null

    /** 服务器在 Tailscale 里的地址；空的表示就用填的地址，null 表示还没有选过。 */
    fun device(context: Context): String? = context.settings().getString("device", null)

    /** 代理连不上服务器的原因；没有打开外网访问时为空。 */
    fun problem(context: Context) = if (enabled(context) && port > 0) statusIn(status()).problem else ""

    fun enable(context: Context) = context.settings().edit().putBoolean("tailnet", true).apply()

    /** 直接填 Tailscale 地址、或家里开了子网路由时，不用选设备。 */
    fun choose(context: Context, address: String) {
        context.settings().edit().putString("device", address).apply()
        Server.load(context)?.let { proxy(context, it.url) }
    }

    fun disable(context: Context) {
        context.settings().edit().remove("tailnet").remove("device").apply()
        if (port > 0) logout()
    }

    /** 访问服务器要经过的本机代理；没有打开外网访问时直接连接。人在外面第一次设置时，还没有服务器。 */
    @Synchronized
    fun proxy(context: Context, server: String?): Proxy {
        // 选的设备和外网地址只属于现在这台服务器；正在连接另一台时不能用，不然密码会发给原来那台
        val mine = Server.load(context)?.url == server
        val outside = if (mine) outside(context) else null
        if (outside == null && !loggedIn(context)) return Proxy.NO_PROXY
        if (port == 0) {
            System.loadLibrary("tailnet")
            val name = "nio-mate-" + Build.MODEL.lowercase().replace(Regex("[^a-z0-9]+"), "-")
            // 与界面用的是同一种语言；手机设了几种语言时，不一定是排在第一的
            val english = context.resources.configuration.locales[0].language != "zh"
            port = open(context.filesDir.path + "/tailnet", name.trim('-'), english)
            if (port > 0) watch(context.applicationContext)
        }
        if (port <= 0) return Proxy.NO_PROXY
        allow(server.orEmpty(), if (mine) device(context).orEmpty() else "", outside.orEmpty())
        return Proxy(Proxy.Type.HTTP, InetSocketAddress.createUnresolved("127.0.0.1", port))
    }

    /** 网页也走同一个代理。只代理服务器，地图和安全验证照常直接连接。设好以后才调用 ready。 */
    fun proxyWebView(context: Context, server: String, ready: () -> Unit) {
        val proxy = proxy(context, server).address() as InetSocketAddress?
        if (proxy == null) {
            useInWebView(null)
            return ready()
        }
        val rules = ProxyConfig.Builder()
            .addProxyRule("${proxy.hostString}:${proxy.port}")
            .addBypassRule(server.substringAfter("://"))
            .setReverseBypassEnabled(true)
            .build()
        useInWebView(rules, context.mainExecutor, ready)
    }

    private fun useInWebView(rules: ProxyConfig?, executor: Executor = Executor(Runnable::run), ready: () -> Unit = {}) {
        if (rules == null) {
            if (webView) ProxyController.getInstance().clearProxyOverride(executor) {}
        } else {
            ProxyController.getInstance().setProxyOverride(rules, executor, ready)
        }
        webView = rules != null
    }

    private fun watch(context: Context) {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = networkChanged()
            override fun onLost(network: Network) = networkChanged()
        }
        context.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
    }
}

class TailnetStatus(val state: String, val login: String, val problem: String, val devices: List<Device>) {
    class Device(val name: String, val address: String, val online: Boolean)

    val running get() = state == "Running"
}

fun statusIn(answer: String): TailnetStatus {
    val status = JSONObject(answer)
    val devices = status.getJSONArray("devices")
    return TailnetStatus(
        status.getString("state"), status.getString("login"), status.getString("problem"),
        List(devices.length()) { devices.getJSONObject(it) }
            .map { TailnetStatus.Device(it.getString("name"), it.getString("address"), it.getBoolean("online")) }
            .sortedWith(compareBy({ !it.online }, { it.name.lowercase() })),
    )
}
