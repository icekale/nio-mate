package io.github.icekale.niomate

import org.json.JSONObject
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

enum class Tone { PLAIN, CHARGE, WARN }

/** 小组件上的一辆车。文字和先后次序与 Mac 小组件相同，见 src/lib/tray-panel.ts 的 trayCarView。 */
class Car(
    val id: String, val label: String, val picture: String?,
    val soc: Int?, val range: Int?, val locked: Boolean?, val low: Boolean,
    val line: Words, val tone: Tone, val at: Long?,
)

private val DOORS = listOf("front_left", "front_right", "rear_left", "rear_right").map { "door_ajar_${it}_status" } +
    listOf("tailgate_ajar_status", "engine_hood_ajar_status")
private val WINDOWS = listOf("win_front_left_posn", "win_front_right_posn", "win_rear_left_posn", "win_rear_right_posn", "sun_roof_posn")

/** /api/tray 里的每辆车 */
fun carsIn(tray: JSONObject): List<Car> {
    val cars = tray.getJSONObject("account").getJSONArray("cars").objects()
    val readings = tray.optJSONArray("cars")?.objects().orEmpty().associateBy { it.getString("id") }
    return cars.map { car ->
        val model = car.text("model")
        val label = if (model != null && cars.count { it.text("model") == model } == 1) model else car.getString("name")
        val picture = car.text("image") ?: model?.let { "/cars/$it.webp" }
        carFrom(car.getString("id"), label, picture, readings[car.getString("id")], car.optBoolean("paused"), car.optBoolean("expired"))
    }
}

/** 固定的那辆；没有固定或已经不在账号里时，用服务器上选中的车。 */
fun pickCar(tray: JSONObject, chosen: String?): Car? {
    val cars = carsIn(tray)
    val current = tray.getJSONObject("account").text("vehicleId")
    return cars.find { it.id == chosen } ?: cars.find { it.id == current } ?: cars.firstOrNull()
}

private fun carFrom(id: String, label: String, picture: String?, reading: JSONObject?, paused: Boolean, expired: Boolean): Car {
    val status = reading?.optJSONObject("status")
    fun number(block: String, key: String): Double? = status?.optJSONObject(block)?.optDouble(key)?.takeUnless(Double::isNaN)
    val soc = number("soc_status", "soc")
    val charging = number("soc_status", "charge_state") == 1.0 && !paused
    val state = number("exterior_status", "vehicle_state")
    val locked = number("door_status", "vehicle_lock_status")?.let { it == 1.0 }
    val parked = state == 2.0 || state == 3.0
    val open = DOORS.any { key -> number("door_status", key)?.let { it != 1.0 } ?: false } ||
        WINDOWS.any { key -> number("window_status", key)?.let { it > 0 && it <= 100 } ?: false }
    val actual = number("soc_status", "remaining_actual_range")
    val (line, tone) = when {
        // 不再读取以后，读数是旧的，不据此提醒
        expired -> Words(R.string.car_expired) to Tone.PLAIN
        paused -> Words(R.string.car_paused) to Tone.PLAIN
        reading?.opt("ok") == false -> Words(R.string.car_failed) to Tone.WARN
        parked && locked == false -> Words(R.string.car_unlocked) to Tone.WARN
        parked && open -> Words(R.string.car_open) to Tone.WARN
        state == 1.0 -> Words(R.string.car_driving) to Tone.PLAIN
        state == 4.0 -> Words(if (number("fota_status", "fota_status") in setOf(3.0, 4.0)) R.string.car_updating else R.string.car_swapping) to Tone.PLAIN
        charging -> chargeLine(number("soc_status", "estimate_charge_time"), number("soc_status", "sample_time")) to Tone.CHARGE
        actual != null -> Words(R.string.car_actual, Math.round(actual)) to Tone.PLAIN
        else -> Words(if (status == null) R.string.car_waiting else R.string.car_parked) to Tone.PLAIN
    }
    return Car(
        id, label, picture, soc?.let { Math.round(it).toInt() }, number("soc_status", "remaining_range")?.let { Math.round(it).toInt() },
        locked.takeUnless { paused }, soc != null && soc <= 20 && !charging && !paused, line, tone,
        reading?.optLong("at")?.takeIf { it > 0 },
    )
}

private fun chargeLine(minutes: Double?, sampled: Double?): Words {
    if (minutes == null || sampled == null || minutes <= 0 || sampled <= 0) return Words(R.string.car_charging)
    // 有的车给秒，有的给毫秒
    val since = if (sampled < 1e11) sampled * 1000 else sampled
    return Words(R.string.car_full, format("HH:mm", (since + minutes * 60_000).toLong()))
}

/** 读数的时间：当天的写几点几分，更早的写日期，一眼能看出是不是旧的。 */
fun readAt(at: Long, now: Long): String =
    format(if (format("yyyyMMdd", at) == format("yyyyMMdd", now)) "HH:mm" else "M/d", at)

private fun format(pattern: String, at: Long) = SimpleDateFormat(pattern, Locale.CHINA).format(Date(at))

private fun org.json.JSONArray.objects() = List(length()) { getJSONObject(it) }

/** optString 会把 null 变成 "null" */
private fun JSONObject.text(key: String): String? = (opt(key) as? String)?.takeIf(String::isNotEmpty)
