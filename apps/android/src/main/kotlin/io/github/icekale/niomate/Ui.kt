package io.github.icekale.niomate

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
import android.widget.Toast

/** 界面上的一句话：字符串资源和里面的值。到有 Context 的地方才变成文字，所以判断可以直接测试。 */
class Words(val id: Int, vararg val values: Any) {
    fun text(context: Context): String = context.getString(id, *values)
}

/** 从小组件和提醒打开：已经开着就回到它，上面的设置页关掉。和桌面图标用同一种 Intent，否则系统会再开一个。 */
fun openApp(context: Context): Intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setClass(context, MainActivity::class.java)
    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)

/** 网页组件的 Chromium 版本。华为等系统的组件另有自己的版本号，所以不看安装包的。 */
fun chromeIn(userAgent: String): Int? = Regex("Chrome/(\\d+)").find(userAgent)?.groupValues?.get(1)?.toInt()

fun Activity.toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_LONG).show()

/** 其他网站交给浏览器或对应的应用。 */
fun Activity.openOutside(url: String) {
    val uri = Uri.parse(url)
    if (uri.scheme != "http" && uri.scheme != "https") return
    try {
        startActivity(Intent(Intent.ACTION_VIEW, uri))
    } catch (_: ActivityNotFoundException) {
        toast(getString(R.string.no_browser))
    }
}

/** 安卓 15 起内容会延伸到状态栏、导航条和键盘下面，这里让开它们。bar 是状态栏的底色。 */
fun Activity.fitBars(bar: View, content: View) {
    if (Build.VERSION.SDK_INT < 30) return
    window.setDecorFitsSystemWindows(false)
    (bar.parent as View).setOnApplyWindowInsetsListener { _, insets ->
        val space = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
        bar.layoutParams = bar.layoutParams.apply { height = space.top }
        content.setPadding(space.left, 0, space.right, space.bottom)
        WindowInsets.CONSUMED
    }
}

fun Activity.paintBar(bar: View, color: Int) {
    if (Build.VERSION.SDK_INT < 30) return
    bar.setBackgroundColor(color)
    val light = if (Color.luminance(color) > 0.5f) APPEARANCE_LIGHT_STATUS_BARS else 0
    window.insetsController?.setSystemBarsAppearance(light, APPEARANCE_LIGHT_STATUS_BARS)
}
