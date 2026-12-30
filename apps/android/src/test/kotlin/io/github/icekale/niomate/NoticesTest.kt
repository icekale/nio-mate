package io.github.icekale.niomate

import org.junit.Assert.assertEquals
import org.junit.Test

class NoticesTest {
    @Test
    fun `每条提醒只发一次，第一次连接和过了半天的不补发`() {
        val hour = 3_600_000L
        val now = 100 * hour
        val notices = noticesIn(
            """{"ok":true,"items":[{"id":1,"title":"A","body":"","tag":"vehicle","at":${now - 13 * hour}},
               {"id":2,"title":"B","at":${now - hour}},{"id":3,"title":"C","body":"c","at":$now}]}"""
        )
        fun shown(seen: Long?) = newNotices(notices, seen, now).map(Notice::title)
        assertEquals(emptyList<String>(), shown(null))
        assertEquals(listOf("B", "C"), shown(0))
        assertEquals(listOf("C"), shown(2))
        assertEquals(emptyList<String>(), shown(3))
    }
}
