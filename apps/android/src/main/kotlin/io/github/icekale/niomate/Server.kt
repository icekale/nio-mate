package io.github.icekale.niomate

import android.content.Context
import android.content.SharedPreferences
import android.webkit.CookieManager
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.Proxy
import java.net.URI
import java.net.URL
import javax.net.ssl.SSLException

/** 连接的服务器。token 是服务器登录后发的凭据，不保存密码。 */
class Server(val url: String, val token: String) {
    fun save(context: Context) {
        val edit = context.settings().edit().putString("url", url).putString("token", token)
        // 提醒的编号、选的车和外网访问的设置，每台服务器各算各的
        if (load(context)?.url != url) {
            edit.remove("seen").remove("car").remove("device").remove("outside")
            CarWidget.forget(context)
        }
        edit.apply()
    }

    /** 读一个接口。X-Desktop 表示不指定车辆；X-Client 表示按这台手机上选的车回答。 */
    fun get(context: Context, path: String): ByteArray {
        val connection = open(url + path, Tailnet.proxy(context, url))
        // 读 Cookie 会载入整个 WebView，所以平时用应用里记下的；只有更新应用后还没打开过时才读
        val car = context.settings().getString("car", null) ?: cookieIn(CookieManager.getInstance().getCookie(url), "nio_car")
        connection.setRequestProperty("Cookie", "dash_auth=$token" + if (car.isNullOrEmpty()) "" else "; nio_car=$car")
        connection.setRequestProperty("X-Desktop", "1")
        connection.setRequestProperty("X-Client", "1")
        when (val status = connection.responseCode) {
            200 -> return connection.inputStream.use { it.readBytes() }
            401 -> {
                val locked = "unauthorized" in connection.errorStream?.use { it.readBytes().decodeToString() }.orEmpty()
                throw Refused(if (locked) R.string.password_changed else R.string.login_needed)
            }
            else -> throw IOException("HTTP $status")
        }
    }

    companion object {
        fun load(context: Context): Server? = with(context.settings()) {
            Server(getString("url", null) ?: return null, getString("token", null) ?: return null)
        }
    }
}

fun Context.settings(): SharedPreferences = getSharedPreferences("server", Context.MODE_PRIVATE)

class Refused(id: Int, vararg values: Any) : Exception() {
    val words = Words(id, *values)
}

/** 中文输入法打出的全角句号和冒号也认。 */
private fun typed(input: String) = input.trim().replace('。', '.').replace('：', ':')

/** 只留协议、主机和端口；没写协议时按 http。 */
fun originOf(input: String): String? {
    val text = typed(input)
    val uri = runCatching { URI(if ("://" in text) text else "http://$text") }.getOrNull() ?: return null
    val scheme = uri.scheme.lowercase()
    if (scheme != "http" && scheme != "https" || uri.host == null || uri.userInfo != null) return null
    val port = if (uri.port == -1 || uri.port == (if (scheme == "http") 80 else 443)) "" else ":${uri.port}"
    return "$scheme://${uri.host.lowercase()}$port"
}

fun tokenIn(cookies: String?): String? = cookieIn(cookies, "dash_auth")

fun cookieIn(cookies: String?, name: String): String? =
    cookies?.split(';')?.map(String::trim)?.find { it.startsWith("$name=") }?.substringAfter('=')

/** 与 Mac 版连接服务器的做法相同。先确认对方是 NIO Mate，再发送密码。 */
fun connect(context: Context, address: String, password: String): Server {
    var url = originOf(address) ?: throw Refused(R.string.bad_address)
    try {
        var health = open("$url/health", Tailnet.proxy(context, url))
        // 反向代理常把 http 转到 https
        val moved = health.getHeaderField("Location")?.let(::originOf)
        if (health.responseCode in 301..308 && moved != null && URI(moved).host == URI(url).host) {
            url = moved
            health = open("$url/health", Tailnet.proxy(context, url))
        }
        if (health.responseCode == 403) {
            throw Refused(R.string.no_account)
        }
        // 打开外网访问时，连不上是由应用里的代理回答的
        val problem = if (health.responseCode == 502) Tailnet.problem(context) else ""
        if (problem.isNotEmpty()) throw Refused(R.string.no_connection, url, problem)
        if (!isMate(health)) throw Refused(R.string.not_mate, url)

        val login = open("$url/auth/login", Tailnet.proxy(context, url))
        login.requestMethod = "POST"
        login.doOutput = true
        login.setRequestProperty("Content-Type", "application/json")
        login.outputStream.use { it.write(JSONObject().put("password", password).toString().toByteArray()) }
        val token = login.headerFields.filterKeys { it.equals("Set-Cookie", ignoreCase = true) }
            .values.flatten().firstNotNullOfOrNull(::tokenIn)
        return when (login.responseCode) {
            303 -> Server(url, token ?: throw Refused(R.string.no_token))
            401 -> throw Refused(R.string.wrong_password)
            429 -> throw Refused(R.string.too_many)
            else -> throw Refused(R.string.login_failed, login.responseCode)
        }
    } catch (_: SSLException) {
        throw Refused(R.string.bad_certificate, url)
    } catch (_: IOException) {
        throw Refused(R.string.no_connection_check, url)
    }
}

fun isMate(health: HttpURLConnection): Boolean {
    val answer = if (health.responseCode == 200) health.inputStream.use { it.readBytes().decodeToString() } else ""
    return runCatching { JSONObject(answer).getBoolean("ok") }.getOrDefault(false)
}

/** 填的外网地址。以后会把访问凭据发给它，所以先确认它就是这台服务器。 */
fun outsideOf(input: String, server: Server): String {
    val text = typed(input)
    val url = originOf(if ("://" in text) text else "https://$text")?.takeIf { it.startsWith("https:") }
        ?: throw Refused(R.string.outside_https)
    try {
        val health = open("$url/health", Proxy.NO_PROXY)
        if ("cloudflareaccess.com" in health.getHeaderField("Location").orEmpty()) {
            throw Refused(R.string.outside_access)
        }
        when (health.responseCode) {
            502 -> throw Refused(R.string.outside_no_server)
            530 -> throw Refused(R.string.outside_no_tunnel)
        }
        if (!isMate(health)) throw Refused(R.string.not_mate, url)
        val session = open("$url/api/session", Proxy.NO_PROXY)
        session.setRequestProperty("Cookie", "dash_auth=${server.token}")
        if (session.responseCode == 401) throw Refused(R.string.outside_other)
        if (session.responseCode != 200) throw IOException()
        return url
    } catch (_: SSLException) {
        throw Refused(R.string.bad_certificate, url)
    } catch (_: IOException) {
        throw Refused(R.string.outside_no_connection, url)
    }
}

fun open(url: String, proxy: Proxy) = (URL(url).openConnection(proxy) as HttpURLConnection).apply {
    instanceFollowRedirects = false
    connectTimeout = 8_000
    // 经 Tailscale 时要先启动它
    readTimeout = 25_000
}
