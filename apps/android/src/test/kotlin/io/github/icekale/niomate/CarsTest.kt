package io.github.icekale.niomate

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test

class CarsTest {
    private fun tray(status: String, more: String = "", ok: Boolean = true) = JSONObject(
        """{"account":{"vehicleId":"b","cars":[{"id":"a","name":"大车","model":"ES9"},{"id":"b","name":"小车","model":"ET5"$more}]},
            "cars":[{"id":"b","ok":$ok,"at":1798603282408,"status":$status}]}"""
    )

    private fun status(state: Int, lock: Int = 1, window: Int = 0, charge: Int = 0) =
        """{"soc_status":{"soc":74.7,"remaining_range":450,"remaining_actual_range":364,"charge_state":$charge},
            "exterior_status":{"vehicle_state":$state},"door_status":{"vehicle_lock_status":$lock,"tailgate_ajar_status":1},
            "window_status":{"sun_roof_posn":$window}}"""

    @Test
    fun `先说没锁没关，再说行驶和充电，平时显示实际续航`() {
        fun line(tray: JSONObject) = pickCar(tray, null)!!.line
        assertEquals("实际 364 km", line(tray(status(2))))
        assertEquals("未锁车", line(tray(status(3, lock = 0, window = 30, charge = 1))))
        assertEquals("有门窗没关", line(tray(status(2, window = 30))))
        // 127 表示没有读到；开车时不提醒没锁
        assertEquals("充电中", line(tray(status(3, window = 127, charge = 1))))
        assertEquals("行驶中", line(tray(status(1, lock = 0))))
        assertEquals("上次读取失败", line(tray(status(2), ok = false)))
        assertEquals("已暂停记录", line(tray(status(2, lock = 0), more = ""","paused":true""")))
        assertEquals("已停止更新", line(tray(status(2, lock = 0), more = ""","paused":true,"expired":true""")))
    }

    @Test
    fun `固定的车不在账号里时，改为跟随当前车辆`() {
        val tray = tray(status(2))
        assertEquals("ES9", pickCar(tray, "a")!!.label)
        assertEquals("ET5", pickCar(tray, "卖掉的车")!!.label)
        assertEquals(75, pickCar(tray, null)!!.soc)
    }
}
