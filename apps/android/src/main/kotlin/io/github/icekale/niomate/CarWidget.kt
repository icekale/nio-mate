package io.github.icekale.niomate

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.view.View
import android.view.ViewGroup
import android.widget.RemoteViews
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

private const val PICTURE_WIDTH = 600

/** 桌面小组件：一辆车的电量、续航、锁车和充电。读数由 Refresh 定时更新。 */
class CarWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        draw(context, null)
        Refresh.schedule(context)
        Refresh.now(context)
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        val edit = context.settings().edit()
        for (id in ids) edit.remove("widget-$id")
        edit.apply()
    }

    companion object {
        /** 上次的读数，连不上服务器时继续显示。里面没有位置。 */
        private fun file(context: Context) = File(context.filesDir, "tray.json")

        /** 换了服务器，不再显示原来那台的车。 */
        fun forget(context: Context) = file(context).delete()

        fun saved(context: Context): JSONObject? = try {
            JSONObject(file(context).readText())
        } catch (_: IOException) {
            null
        } catch (_: JSONException) {
            null
        }

        fun load(context: Context, server: Server) {
            val answer = server.get(context, "/api/tray")
            for (car in carsIn(JSONObject(answer.decodeToString()))) savePicture(context, server, car.picture ?: continue)
            file(context).writeBytes(answer)
        }

        /** 没有小组件也读：应用连不上服务器时要显示上次的车况。 */
        fun refresh(context: Context, server: Server) {
            val problem = try {
                load(context, server)
                null
            } catch (refused: Refused) {
                refused.words.text(context)
            } catch (_: IOException) {
                null
            } catch (_: JSONException) {
                null
            }
            draw(context, problem)
        }

        fun draw(context: Context, problem: String?) {
            val manager = AppWidgetManager.getInstance(context)
            val tray = saved(context)
            for (id in ids(context)) {
                val chosen = context.settings().getString("widget-$id", null)
                val car = tray?.let { pickCar(it, chosen) }
                val text = problem ?: when {
                    Server.load(context) == null -> context.getString(R.string.widget_connect)
                    tray == null -> context.getString(R.string.widget_reading)
                    car == null -> context.getString(R.string.widget_empty)
                    else -> null
                }
                val views = RemoteViews(context.packageName, R.layout.car_widget)
                views.setViewVisibility(R.id.message, if (text != null) View.VISIBLE else View.GONE)
                views.setViewVisibility(R.id.car, if (text == null) View.VISIBLE else View.GONE)
                if (text != null) views.setTextViewText(R.id.message, text) else views.show(context, car!!)
                val open = openApp(context)
                if (chosen != null && car?.id == chosen) open.putExtra(CAR, chosen)
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
                views.setOnClickPendingIntent(android.R.id.background, PendingIntent.getActivity(context, id, open, flags))
                manager.updateAppWidget(id, views)
            }
        }

        /** 每辆车一张和小组件相同的卡片，正在看的车排在最前。应用连不上服务器时用。 */
        fun cards(context: Context, parent: ViewGroup): List<View> {
            val tray = saved(context) ?: return emptyList()
            val shown = pickCar(tray, null)?.id
            return carsIn(tray).sortedByDescending { it.id == shown }.map { car ->
                RemoteViews(context.packageName, R.layout.car_widget).apply { show(context, car) }.apply(context, parent)
            }
        }

        private fun ids(context: Context) =
            AppWidgetManager.getInstance(context).getAppWidgetIds(ComponentName(context, CarWidget::class.java))

        private fun RemoteViews.show(context: Context, car: Car) {
            val soc = car.soc?.toString() ?: "—"
            val range = "${car.range ?: "—"} km"
            val line = car.line.text(context)
            val at = car.at?.let { readAt(it, System.currentTimeMillis()) }.orEmpty()
            setTextViewText(R.id.label, car.label)
            setTextViewText(R.id.soc, soc)
            setTextViewText(R.id.range, range)
            setTextViewText(R.id.at, at)
            setImageViewResource(R.id.lock, if (car.locked == false) R.drawable.unlocked else R.drawable.locked)
            setViewVisibility(R.id.lock, if (car.locked == null) View.GONE else View.VISIBLE)
            // 颜色写在布局里，切换深色模式时系统会自己换，所以每种颜色各放一个控件
            for ((id, shown) in listOf(R.id.bar to !car.low, R.id.bar_low to car.low)) {
                setProgressBar(id, 100, car.soc ?: 0, false)
                setViewVisibility(id, if (shown) View.VISIBLE else View.GONE)
            }
            for ((id, tone) in listOf(R.id.line to Tone.PLAIN, R.id.line_charge to Tone.CHARGE, R.id.line_warn to Tone.WARN)) {
                setTextViewText(id, line)
                setViewVisibility(id, if (car.tone == tone) View.VISIBLE else View.GONE)
            }
            setImageViewBitmap(R.id.picture, car.picture?.let { picture(context, it) })
            val lock = car.locked?.let { context.getString(if (it) R.string.say_locked else R.string.say_unlocked) }
            val all = listOfNotNull(
                car.label, context.getString(R.string.say_soc, soc), context.getString(R.string.say_range, range),
                lock, line, context.getString(R.string.say_read, at),
            )
            setContentDescription(android.R.id.background, all.joinToString(context.getString(R.string.say_comma)))
        }

        private fun pictureFile(context: Context, path: String) = File(context.cacheDir, "car-${path.hashCode()}")

        private fun savePicture(context: Context, server: Server, path: String) {
            val file = pictureFile(context, path)
            if (file.exists()) return
            try {
                file.writeBytes(server.get(context, path))
            } catch (_: IOException) {
                // 没有这个车型的图片时只显示文字
            }
        }

        private fun picture(context: Context, path: String): Bitmap? {
            val file = pictureFile(context, path).path
            val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file, options)
            options.inSampleSize = maxOf(1, options.outWidth / PICTURE_WIDTH)
            options.inJustDecodeBounds = false
            return BitmapFactory.decodeFile(file, options)
        }
    }
}
