package io.github.icekale.niomate

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UiTest {
    @Test
    fun `网页组件的版本看 Chromium 的，不看系统自己的`() {
        val agent = "Mozilla/5.0 (Linux; Android 10; %s; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/%s Mobile Safari/537.36"
        assertEquals(74, chromeIn(agent.format("Android SDK built for arm64", "74.0.3729.185")))
        assertEquals(114, chromeIn(agent.format("HUAWEI", "114.0.5735.196 HuaweiBrowser/14.0.5.302")))
        assertNull(chromeIn("别的浏览器"))
    }
}
