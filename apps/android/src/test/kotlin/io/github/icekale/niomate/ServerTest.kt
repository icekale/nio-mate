package io.github.icekale.niomate

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ServerTest {
    @Test
    fun `地址可以不写协议，也可以从浏览器整条复制`() {
        assertEquals("http://192.168.1.10:17861", originOf(" 192.168.1.10:17861 "))
        assertEquals("http://nas:17861", originOf("http://nas:17861/#statistics"))
        assertEquals("https://nio.example.com", originOf("https://NIO.example.com:443/"))
        assertEquals("http://192.168.1.10:17861", originOf("192。168。1。10：17861"))
        for (wrong in listOf("", "file:///sdcard", "http://user@nas", "不是地址 1")) assertNull(wrong, originOf(wrong))
    }
}
