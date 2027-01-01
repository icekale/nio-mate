package io.github.icekale.niomate

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.security.MessageDigest
import kotlin.concurrent.thread

class UpdateTest {
    private val content = ByteArray(300_000) { (it * 7).toByte() }
    private val sha256 = MessageDigest.getInstance("SHA-256").digest(content).joinToString("") { "%02x".format(it) }

    /** 对每个请求都回答同样的内容，返回地址。 */
    private fun serve(status: String, body: ByteArray, size: Int = body.size): String {
        val socket = ServerSocket(0, 5, InetAddress.getLoopbackAddress())
        thread(isDaemon = true) {
            while (true) socket.accept().use {
                val request = it.getInputStream().bufferedReader()
                while (request.readLine().isNotEmpty()) Unit
                it.getOutputStream().write("HTTP/1.1 $status\r\nContent-Length: $size\r\nConnection: close\r\n\r\n".toByteArray() + body)
            }
        }
        return "http://${socket.inetAddress.hostAddress}:${socket.localPort}/update.apk"
    }

    private fun fetch(vararg urls: String, progress: (Int) -> Boolean = { true }): ByteArray? {
        val file = File.createTempFile("update", null)
        try {
            return if (download(urls.toList(), sha256, file, progress)) file.readBytes() else null
        } finally {
            file.delete()
        }
    }

    @Test
    fun `前一个地址没有、内容不对或中途断开时，改用下一个`() {
        val good = serve("200 OK", content)
        for (bad in listOf(serve("404 Not Found", content), serve("200 OK", content.copyOf(200_000)), serve("200 OK", content.copyOf(200_000), content.size), "http://127.0.0.1:1/"))
            assertArrayEquals(content, fetch(bad, good))
    }

    @Test
    fun `内容和校验值不同就不算下载成功`() {
        assertNull(fetch(serve("200 OK", content.reversedArray())))
        assertNull(fetch())
    }

    @Test
    fun `进度从小到大，到一百；取消后停下，也不再试别的地址`() {
        val seen = mutableListOf<Int>()
        val good = serve("200 OK", content)
        fetch(good) { seen.add(it) }
        assertEquals(seen.sorted(), seen)
        assertEquals(100, seen.last())
        var asked = 0
        assertNull(fetch(good, good) { asked++; false })
        assertEquals(1, asked)
    }

    @Test
    fun `只用主页和 GitHub 的地址`() {
        fun answer(android: String) = """{"ok":true,"update":{"current":"2.16.0","latest":null,"android":$android}}"""
        val ours = listOf("https://niomate.net/download/NIO-Mate-2.16.0-android.apk", "https://github.com/icekale/nio-mate/releases/download/v2.16.0/NIO-Mate-2.16.0-android.apk")
        val others = listOf("http://niomate.net/download/a.apk", "https://niomate.net.example.com/download/a.apk", "https://github.com/other/nio-mate/releases/download/a.apk")
        val found = newVersionIn(answer("""{"version":"2.16.0","sha256":"ab","urls":["${(others + ours).joinToString("\",\"")}"]}"""))!!
        assertEquals(ours, found.urls)
        assertEquals("2.16.0", found.version)
        assertNull(newVersionIn(answer("null")))
        assertNull("旧版服务器没有这一项", newVersionIn("""{"ok":true,"update":{"current":"2.15.0","latest":null}}"""))
    }

    @Test
    fun `版本号换成数字后能比较先后`() {
        assertEquals(21500, codeOf("2.15.0"))
        assertTrue(codeOf("2.10.0") > codeOf("2.9.1"))
        assertFalse(codeOf("2.15.0") > codeOf("2.15.0"))
    }
}
