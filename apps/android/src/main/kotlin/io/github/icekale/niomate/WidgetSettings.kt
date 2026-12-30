package io.github.icekale.niomate

import android.app.Activity
import android.app.AlertDialog
import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import kotlin.concurrent.thread

/** 长按小组件选「设置」：跟随当前车辆，或固定显示某一辆。 */
class WidgetSettings : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val id = intent.getIntExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID)
        setResult(RESULT_OK, Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, id))
        thread {
            // 安卓 11 及以下在添加时就会打开这里，还没有读过车辆
            if (CarWidget.saved(this) == null) runCatching { Server.load(this)?.let { CarWidget.load(this, it) } }
            runOnUiThread { if (!isDestroyed) choose(id) }
        }
    }

    private fun choose(id: Int) {
        val cars = CarWidget.saved(this)?.let(::carsIn).orEmpty()
        val key = "widget-$id"
        val chosen = cars.indexOfFirst { it.id == settings().getString(key, null) } + 1
        val names = listOf(getString(R.string.widget_current)) + cars.map(Car::label)
        AlertDialog.Builder(this)
            .setTitle(R.string.widget_choose)
            .setSingleChoiceItems(names.toTypedArray(), chosen) { dialog, which ->
                settings().edit().putString(key, cars.getOrNull(which - 1)?.id).apply()
                CarWidget.draw(this, null)
                dialog.dismiss()
            }
            .setOnDismissListener { finish() }
            .show()
    }
}
