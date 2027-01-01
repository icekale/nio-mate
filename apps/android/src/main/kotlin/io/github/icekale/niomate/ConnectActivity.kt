package io.github.icekale.niomate

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.os.Bundle
import android.view.View
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import kotlin.concurrent.thread

private const val GUIDE = "https://github.com/icekale/nio-mate#docker-多车看板"

class ConnectActivity : Activity() {
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setContentView(R.layout.connect)
        fitBars(findViewById(R.id.bar), findViewById(R.id.content))
        val address = findViewById<EditText>(R.id.address)
        val password = findViewById<EditText>(R.id.password)
        val submit = findViewById<Button>(R.id.submit)
        val problem = findViewById<TextView>(R.id.problem)
        if (state == null) address.setText(Server.load(this)?.url)
        findViewById<View>(R.id.guide).setOnClickListener { openOutside(GUIDE) }
        findViewById<View>(R.id.away).setOnClickListener { startActivity(Intent(this, TailnetActivity::class.java)) }
        val find = findViewById<Button>(R.id.find)
        find.setOnClickListener { find(find, address) }
        if (state == null && address.text.isEmpty()) find(find, address)
        password.setOnEditorActionListener { _, _, _ ->
            // 实体键盘的回车会来两次，按钮停用时也照样触发
            if (submit.isEnabled) submit.performClick()
            true
        }
        submit.setOnClickListener {
            val (url, secret) = address.text.toString() to password.text.toString()
            submit.isEnabled = false
            submit.setText(R.string.connecting)
            problem.text = ""
            thread {
                val result = runCatching { connect(this, url, secret) }
                runOnUiThread {
                    submit.isEnabled = true
                    submit.setText(R.string.connect)
                    result.onSuccess(::enter).onFailure { problem.text = (it as? Refused ?: throw it).message }
                }
            }
        }
    }

    private fun find(button: Button, address: EditText) {
        val note = findViewById<TextView>(R.id.found)
        val before = address.text.toString()
        button.isEnabled = false
        button.setText(R.string.finding)
        thread {
            val servers = findServers(this)
            runOnUiThread {
                if (isDestroyed) return@runOnUiThread
                button.isEnabled = true
                button.setText(R.string.find)
                note.setText(if (servers.isEmpty()) R.string.found_none else R.string.found)
                // 查找时已经自己填了，就不改
                if (servers.isEmpty() || address.text.toString() != before) return@runOnUiThread
                if (servers.size == 1) return@runOnUiThread address.setText(servers[0])
                AlertDialog.Builder(this).setTitle(R.string.found_many)
                    .setItems(servers.map { it.substringAfter("://") }.toTypedArray()) { _, which -> address.setText(servers[which]) }
                    .show()
            }
        }
    }

    private fun enter(server: Server) {
        if (isDestroyed) return
        server.save(this)
        startActivity(openApp(this).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TASK))
    }
}
