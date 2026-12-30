package io.github.icekale.niomate

import android.app.Activity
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
        password.setOnEditorActionListener { _, _, _ -> submit.performClick() }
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

    private fun enter(server: Server) {
        if (isDestroyed) return
        server.save(this)
        startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
    }
}
