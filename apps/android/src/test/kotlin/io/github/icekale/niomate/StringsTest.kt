package io.github.icekale.niomate

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

private fun strings(folder: String): Map<String, String> {
    val list = DocumentBuilderFactory.newInstance().newDocumentBuilder()
        .parse(File("src/main/res/$folder/strings.xml")).getElementsByTagName("string")
    return List(list.length) { list.item(it) }.associate { it.attributes.getNamedItem("name").nodeValue to it.textContent }
}

/** 不经过安卓，按某个目录里的文字写出来。 */
fun Words.text(folder: String): String {
    val name = R.string::class.java.fields.first { it.getInt(null) == id }.name
    return strings(folder).getValue(name).format(*values)
}

class StringsTest {
    @Test
    fun `中文和英文的名字、先后和里面的值一一对应`() {
        val english = strings("values")
        fun holes(text: String) = Regex("%(\\d\\$[a-z]|%)|\\\\n").findAll(text).map { it.value }.sorted().toList()
        // 繁体手机不会用 values-zh，要单独有一份
        for (folder in listOf("values-zh", "values-b+zh+Hant")) {
            val chinese = strings(folder)
            assertEquals(english.keys.toList(), chinese.keys.toList())
            for ((name, text) in english) assertEquals(name, holes(text), holes(chinese.getValue(name)))
        }
        for ((name, text) in english) assertFalse(name, Regex("[\\u3000-\\u9fff\\uff00-\\uffef]") in text)
    }
}
