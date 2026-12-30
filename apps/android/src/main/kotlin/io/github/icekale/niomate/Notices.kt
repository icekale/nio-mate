package io.github.icekale.niomate

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import org.json.JSONObject

private const val CHANNEL = "notices"
/** 手机关机或连不上服务器时错过的，超过这么久就不再补发，与 Mac 版相同。 */
private const val MAX_AGE = 12 * 60 * 60_000L

class Notice(val id: Long, val title: String, val body: String, val at: Long)

fun noticesIn(answer: String): List<Notice> {
    val items = JSONObject(answer).getJSONArray("items")
    return List(items.length()) { items.getJSONObject(it) }
        .map { Notice(it.getLong("id"), it.getString("title"), it.optString("body"), it.optLong("at")) }
}

/** seen 是上次看到的最后一条；第一次只记下看到哪里，不把以前的都发一遍。 */
fun newNotices(notices: List<Notice>, seen: Long?, now: Long): List<Notice> =
    if (seen == null) emptyList() else notices.filter { it.id > seen && now - it.at < MAX_AGE }

fun showNotices(context: Context, server: Server) {
    val manager = context.getSystemService(NotificationManager::class.java)
    if (!manager.areNotificationsEnabled()) return
    val notices = noticesIn(server.get(context, "/api/notifications").decodeToString())
    val settings = context.settings()
    val seen = if ("seen" in settings) settings.getLong("seen", 0) else null
    manager.createNotificationChannel(
        NotificationChannel(CHANNEL, context.getString(R.string.notices), NotificationManager.IMPORTANCE_DEFAULT)
    )
    val open = PendingIntent.getActivity(context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    for (notice in newNotices(notices, seen, System.currentTimeMillis())) {
        val shown = Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.notice)
            .setColor(context.getColor(R.color.action))
            .setContentTitle(notice.title)
            .setContentText(notice.body)
            .setStyle(Notification.BigTextStyle().bigText(notice.body))
            .setWhen(notice.at)
            .setShowWhen(true)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        manager.notify(notice.id.toInt(), shown)
    }
    settings.edit().putLong("seen", notices.maxOfOrNull(Notice::id) ?: 0).apply()
}
