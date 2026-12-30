package io.github.icekale.niomate

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
import android.widget.Toast

fun Activity.toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_LONG).show()

/** 其他网站交给浏览器或对应的应用。 */
fun Activity.openOutside(url: String) {
    val uri = Uri.parse(url)
    if (uri.scheme != "http" && uri.scheme != "https") return
    try {
        startActivity(Intent(Intent.ACTION_VIEW, uri))
    } catch (_: ActivityNotFoundException) {
        toast("没有可以打开网页的应用")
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
