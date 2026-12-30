package io.github.icekale.niomate

import android.content.Context
import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import javax.net.ssl.SSLException

/** 连接的服务器。token 是服务器登录后发的凭据，不保存密码。 */
class Server(val url: String, val token: String) {
    fun save(context: Context) =
        context.settings().edit().putString("url", url).putString("token", token).apply()

    companion object {
        fun load(context: Context): Server? = with(context.settings()) {
            Server(getString("url", null) ?: return null, getString("token", null) ?: return null)
        }
    }
}

private fun Context.settings() = getSharedPreferences("server", Context.MODE_PRIVATE)

class Refused(message: String) : Exception(message)

/** 只留协议、主机和端口；没写协议时按 http。 */
fun originOf(input: String): String? {
    val text = input.trim()
    val uri = runCatching { URI(if ("://" in text) text else "http://$text") }.getOrNull() ?: return null
    val scheme = uri.scheme.lowercase()
    if (scheme != "http" && scheme != "https" || uri.host == null || uri.userInfo != null) return null
    val port = if (uri.port == -1 || uri.port == (if (scheme == "http") 80 else 443)) "" else ":${uri.port}"
    return "$scheme://${uri.host.lowercase()}$port"
}

fun tokenIn(cookies: String?): String? =
    cookies?.split(';')?.map(String::trim)?.find { it.startsWith("dash_auth=") }?.substringAfter('=')

/** 与 Mac 版连接服务器的做法相同。先确认对方是 NIO Mate，再发送密码。 */
fun connect(address: String, password: String): Server {
    var url = originOf(address) ?: throw Refused("服务器地址不正确，例如 192.168.1.10:17861")
    try {
        var health = open("$url/health")
        // 反向代理常把 http 转到 https
        val moved = health.getHeaderField("Location")?.let(::originOf)
        if (health.responseCode in 301..308 && moved != null && URI(moved).host == URI(url).host) {
            url = moved
            health = open("$url/health")
        }
        if (health.responseCode == 403) {
            throw Refused("服务器没有设置访问密码，不能从手机连接。请先在服务器上设置 NIO_WEB_PASSWORD")
        }
        val answer = if (health.responseCode == 200) health.inputStream.use { it.readBytes().decodeToString() } else ""
        if (runCatching { JSONObject(answer).getBoolean("ok") }.getOrDefault(false).not()) {
            throw Refused("$url 不是 NIO Mate")
        }

        val login = open("$url/auth/login")
        login.requestMethod = "POST"
        login.doOutput = true
        login.setRequestProperty("Content-Type", "application/json")
        login.outputStream.use { it.write(JSONObject().put("password", password).toString().toByteArray()) }
        val token = login.headerFields.filterKeys { it.equals("Set-Cookie", ignoreCase = true) }
            .values.flatten().firstNotNullOfOrNull(::tokenIn)
        return when (login.responseCode) {
            303 -> Server(url, token ?: throw Refused("服务器没有返回登录凭据，请更新服务器"))
            401 -> throw Refused("访问密码不正确")
            429 -> throw Refused("尝试次数过多，请 10 分钟后再试")
            else -> throw Refused("登录失败（${login.responseCode}），请更新服务器")
        }
    } catch (_: SSLException) {
        throw Refused("$url 的证书不受信任")
    } catch (_: IOException) {
        throw Refused("无法连接 $url，请检查地址，并确认手机能访问它")
    }
}

private fun open(url: String) = (URL(url).openConnection() as HttpURLConnection).apply {
    instanceFollowRedirects = false
    connectTimeout = 8_000
    readTimeout = 15_000
}
