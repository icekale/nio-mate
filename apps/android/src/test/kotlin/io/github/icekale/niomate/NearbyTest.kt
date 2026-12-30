package io.github.icekale.niomate

import org.junit.Assert.assertEquals
import org.junit.Test
import java.net.InetAddress

class NearbyTest {
    private fun around(address: String, prefix: Int) = neighbours(InetAddress.getByName(address), prefix)

    @Test
    fun `在家里的网络里找，不在 VPN 和运营商的网络里找`() {
        assertEquals("192.168.1.28", around("192.168.1.199", 24)[27])
        assertEquals(254, around("192.168.1.199", 24).size)
        assertEquals("192.168.1.193", around("192.168.1.199", 26).first())
        assertEquals("公司的大网络只找一段", 254, around("10.8.3.4", 8).size)
        for (other in listOf("100.64.0.7", "198.18.0.1", "fe80::1")) assertEquals(0, around(other, 24).size)
        assertEquals(0, around("172.19.0.1", 32).size)
    }
}
