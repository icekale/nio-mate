package io.github.icekale.niomate

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipboardManager
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import kotlin.concurrent.thread

/** 外网访问：登录 Tailscale，选出服务器是哪台设备，试连一次。 */
class TailnetActivity : Activity() {
    private lateinit var note: TextView
    private lateinit var result: TextView
    private lateinit var address: EditText
    private var status = TailnetStatus("", "", "", emptyList())
    private var asked = false
    /** 每次进入页面加一，上一次的循环就停下，它最后读到的状态也不再显示 */
    @Volatile private var turn = 0

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.tailnet)
        fitBars(findViewById(R.id.bar), findViewById(R.id.content))
        note = findViewById(R.id.state)
        result = findViewById(R.id.result)
        address = findViewById(R.id.outside)
        if (state == null) address.setText(Tailnet.outside(this))
        click(R.id.save) { saveOutside() }
        click(R.id.enable) {
            Tailnet.enable(this)
            begin()
        }
        click(R.id.login) { openOutside(status.login) }
        click(R.id.copy) {
            getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", status.login))
            toast(getString(R.string.tailnet_copied))
        }
        click(R.id.device) { choose() }
        click(R.id.check) { check() }
        click(R.id.licenses) {
            val text = resources.openRawResource(R.raw.licenses).use { it.readBytes().decodeToString() }
            AlertDialog.Builder(this).setTitle(R.string.licenses).setMessage(text).setPositiveButton(android.R.string.ok, null).show()
        }
        click(R.id.disable) {
            AlertDialog.Builder(this).setMessage(R.string.tailnet_disable_note)
                .setNegativeButton(android.R.string.cancel, null)
                .setPositiveButton(R.string.tailnet_disable) { _, _ -> disable() }
                .show()
        }
    }

    private fun click(id: Int, action: () -> Unit) = findViewById<View>(id).setOnClickListener { action() }

    override fun onStart() {
        super.onStart()
        resume()
    }

    private fun resume() = if (Tailnet.loggedIn(this) && Tailnet.outside(this) == null) begin() else show()

    /** 留空就是不用外网地址。 */
    private fun saveOutside() {
        val server = Server.load(this) ?: return
        val (input, save) = address.text.toString() to findViewById<Button>(R.id.save)
        val note = findViewById<TextView>(R.id.saved)
        save.isEnabled = false
        note.setText(R.string.connecting)
        thread {
            val found = runCatching { if (input.isBlank()) null else outsideOf(input, server) }
            runOnUiThread {
                save.isEnabled = true
                found.onSuccess {
                    turn++
                    Tailnet.setOutside(this, it)
                    address.setText(it)
                    note.setText(if (it == null) R.string.outside_cleared else R.string.tailnet_ok)
                    Tailnet.proxyWebView(this, server.url) {}
                    if (!isDestroyed) resume()
                }.onFailure { note.text = (it as? Refused ?: throw it).words.text(this) }
            }
        }
    }

    override fun onStop() {
        turn++
        super.onStop()
    }

    /** 页面开着时每秒看一次状态：登录和批准都在别的地方完成。 */
    private fun begin() {
        val mine = ++turn
        show()
        // 已经打开的网页也马上用上
        Server.load(this)?.let { Tailnet.proxyWebView(this, it.url) {} }
        thread {
            Tailnet.proxy(this, Server.load(this)?.url)
            while (mine == turn) {
                val problem = Tailnet.start()
                val now = statusIn(Tailnet.status())
                runOnUiThread {
                    if (mine != turn) return@runOnUiThread
                    status = now
                    show(problem)
                }
                Thread.sleep(1000)
            }
        }
    }

    private fun show(problem: String = "") {
        val on = Tailnet.loggedIn(this)
        val outside = Tailnet.outside(this) != null
        val server = Server.load(this)
        val connected = server != null
        val device = Tailnet.device(this)
        val name = status.devices.find { it.address == device }?.name ?: device.orEmpty()
        note.text = when {
            !Tailnet.supported -> getString(R.string.tailnet_unsupported)
            outside -> getString(R.string.tailnet_unused)
            !on -> ""
            problem.isNotEmpty() -> problem
            status.running -> getString(if (connected) R.string.tailnet_running else R.string.tailnet_connect)
            status.state == "NeedsMachineAuth" -> getString(R.string.tailnet_approval)
            status.login.isNotEmpty() -> getString(R.string.tailnet_login_note)
            else -> getString(R.string.tailnet_starting)
        }
        // 网页自己核对 https 的证书，换不了地址；https 地址在外面通常也能直接用
        shown(R.id.outsides, Tailnet.supported && server != null && server.url.startsWith("http:"))
        val using = on && !outside
        shown(R.id.enable, Tailnet.supported && !on && !outside)
        shown(R.id.login, using && status.login.isNotEmpty())
        shown(R.id.copy, using && status.login.isNotEmpty())
        shown(R.id.device, using && status.running && connected)
        shown(R.id.check, using && status.running && connected)
        shown(R.id.disable, on)
        findViewById<Button>(R.id.device).text =
            if (name.isEmpty()) getString(R.string.tailnet_device) else getString(R.string.tailnet_device_is, name)
        // 第一次登录好以后，直接问是哪台设备
        if (using && status.running && connected && device == null && !asked && status.devices.isNotEmpty()) choose()
    }

    private fun shown(id: Int, on: Boolean) {
        findViewById<View>(id).visibility = if (on) View.VISIBLE else View.GONE
    }

    private fun choose() {
        asked = true
        val devices = status.devices
        val names = listOf(getString(R.string.tailnet_same_address)) +
            devices.map { if (it.online) it.name else getString(R.string.tailnet_offline, it.name) }
        val chosen = devices.indexOfFirst { it.address == Tailnet.device(this) } + 1
        AlertDialog.Builder(this).setTitle(R.string.tailnet_device)
            .setSingleChoiceItems(names.toTypedArray(), chosen) { dialog, which ->
                Tailnet.choose(this, devices.getOrNull(which - 1)?.address.orEmpty())
                dialog.dismiss()
                show()
                check()
            }
            .show()
    }

    private fun check() {
        val server = Server.load(this) ?: return
        result.setText(R.string.tailnet_checking)
        thread {
            val problem = Tailnet.check(server.url)
            runOnUiThread { result.text = problem.ifEmpty { getString(R.string.tailnet_ok) } }
        }
    }

    private fun disable() {
        turn++
        result.text = ""
        thread {
            Tailnet.disable(this)
            runOnUiThread {
                asked = false
                status = TailnetStatus("", "", "", emptyList())
                // 可能还填着外网地址，不能直接去掉代理
                Server.load(this)?.let { Tailnet.proxyWebView(this, it.url) {} }
                show()
            }
        }
    }
}
