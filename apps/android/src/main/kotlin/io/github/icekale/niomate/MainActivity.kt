package io.github.icekale.niomate

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.view.View
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.TextView
import android.window.OnBackInvokedDispatcher
import org.json.JSONObject

/** 关掉页面上最后打开的对话框；没有对话框时返回 false。页面分在外壳和内嵌的一层里。 */
private const val CLOSE_DIALOG = """(() => {
  const inner = [...document.querySelectorAll('#workspace iframe')].map(frame => frame.contentDocument);
  for (const page of [...inner, document]) {
    const dialog = [...page?.querySelectorAll('dialog[open], [aria-modal=true]') ?? []].filter(item => item.checkVisibility()).pop();
    if (!dialog) continue;
    if (dialog.close) dialog.close();
    else dialog.querySelector('[aria-label^="关闭"]')?.click();
    return true;
  }
  return false;
})()"""
private const val SELECT_CAR = """async id => {
  for (let turn = 0; turn < 50; turn++) {
    const { session } = await (await fetch('/api/session')).json();
    const key = session?.vehicles.find(car => car.id === id)?.key;
    const button = [...document.querySelectorAll('#vehicles button')].find(item => item.dataset.key === key);
    if (button) return button.click();
    await new Promise(done => setTimeout(done, 200));
  }
}"""
private const val CHOOSE_FILE = 1
private const val ASK_NOTIFY = 2
const val CAR = "car"

/** 显示服务器上的网页。车辆数据和设置都在服务器，这里只有地址和访问凭据。 */
class MainActivity : Activity() {
    private lateinit var server: Server
    private lateinit var web: WebView
    private lateinit var problem: View
    private var failed = false
    /** 服务器回答了 5xx。系统先报告这个，再报告页面开始载入。 */
    private var refused = false
    private var chosen: ValueCallback<Array<Uri>>? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val saved = Server.load(this)
        if (saved == null) {
            changeServer()
            return finish()
        }
        server = saved
        setContentView(R.layout.main)
        fitBars(findViewById(R.id.bar), findViewById(R.id.content))
        problem = findViewById(R.id.problem)
        findViewById<View>(R.id.retry).setOnClickListener { load() }
        findViewById<View>(R.id.away).setOnClickListener { startActivity(Intent(this, TailnetActivity::class.java)) }
        findViewById<View>(R.id.change).setOnClickListener { changeServer() }
        web = findViewById(R.id.web)
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        web.settings.allowFileAccess = false
        web.webViewClient = Pages()
        web.webChromeClient = Files()
        web.addJavascriptInterface(Bridge(), "nioApp")
        // 新版网页把文件交给 Bridge，走到这里的是旧版服务器
        web.setDownloadListener { _, _, _, _, _ -> toast("保存文件需要先更新服务器上的 NIO Mate") }
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, ::back)
        }
        // 网页登录只保持 30 天。凭据在改密码前一直有效，每次打开都重新写入
        val secure = if (server.url.startsWith("https:")) "; Secure" else ""
        CookieManager.getInstance()
            .setCookie(server.url, "dash_auth=${server.token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax$secure")
        load()
        Refresh.schedule(this)
        if (Build.VERSION.SDK_INT >= 33 && !settings().getBoolean("asked", false)) {
            settings().edit().putBoolean("asked", true).apply()
            requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), ASK_NOTIFY)
        }
    }

    /** 刚打开或关掉外网访问时，网页的代理也要换。 */
    private fun load() = Tailnet.proxyWebView(this, server.url) {
        if (web.url == null) web.loadUrl(server.url + "/") else web.reload()
    }

    /** 应用已经打开时，又点了小组件或提醒。 */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (::web.isInitialized) selectCar()
    }

    /** 小组件固定显示某辆车时，点开后切换到它。 */
    private fun selectCar() {
        val car = intent.getStringExtra(CAR) ?: return
        intent.removeExtra(CAR)
        web.evaluateJavascript("($SELECT_CAR)(${JSONObject.quote(car)})", null)
    }

    override fun onStart() {
        super.onStart()
        web.onResume()
        if (failed) load()
    }

    override fun onStop() {
        if (::web.isInitialized) {
            web.onPause()
            Refresh.now(this)
        }
        super.onStop()
    }

    override fun onDestroy() {
        if (::web.isInitialized) web.destroy()
        super.onDestroy()
    }

    @SuppressLint("GestureBackNavigation")
    @Deprecated("安卓 12 及以下用这个")
    override fun onBackPressed() = back()

    private fun back() = web.evaluateJavascript(CLOSE_DIALOG) { closed ->
        when {
            closed == "true" -> Unit
            !failed && web.canGoBack() -> web.goBack()
            else -> moveTaskToBack(true)
        }
    }

    private fun changeServer() = startActivity(Intent(this, ConnectActivity::class.java))

    private fun fail(reason: String) {
        failed = true
        findViewById<TextView>(R.id.reason).text = getString(if (Tailnet.enabled(this)) R.string.unreachable_away else R.string.unreachable, server.url, reason)
        problem.visibility = View.VISIBLE
    }

    private inner class Pages : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (!request.isForMainFrame || originOf(request.url.toString()) == server.url) return false
            openOutside(request.url.toString())
            return true
        }

        override fun onPageStarted(view: WebView, url: String, icon: android.graphics.Bitmap?) {
            failed = refused
            refused = false
        }

        override fun onPageFinished(view: WebView, url: String) {
            refused = false
            if (failed) return
            problem.visibility = View.GONE
            selectCar()
            // 服务器改过密码时，会在网页里重新登录
            val token = tokenIn(CookieManager.getInstance().getCookie(server.url)) ?: return
            if (token != server.token) server = Server(server.url, token).also { it.save(this@MainActivity) }
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) fail(error.description.toString())
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (request.isForMainFrame && response.statusCode >= 500) {
                // 502 可能是应用里的代理连不上服务器，它知道原因
                val reason = if (response.statusCode == 502) Tailnet.problem(this@MainActivity) else ""
                refused = true
                fail(reason.ifEmpty { "HTTP ${response.statusCode}" })
            }
            // 使用中改了密码：重新载入后显示登录页
            if (response.statusCode == 401 && request.url.path == "/api/session") view.reload()
        }

        /** 系统内存不足时会先结束网页进程，不处理的话整个应用会退出。 */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            recreate()
            return true
        }
    }

    private inner class Files : WebChromeClient() {
        override fun onShowFileChooser(view: WebView, callback: ValueCallback<Array<Uri>>, params: FileChooserParams): Boolean {
            chosen?.onReceiveValue(null)
            chosen = callback
            val types = params.acceptTypes.flatMap { it.split(',') }.map(String::trim).filter(String::isNotEmpty)
            val pick = Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
            // 写了扩展名（如 .har）的不限制类型，否则系统会把这些文件显示为不可选
            if (types.isNotEmpty() && types.all { '/' in it }) pick.putExtra(Intent.EXTRA_MIME_TYPES, types.toTypedArray())
            val chooser = Intent.createChooser(pick, null)
            if (params.isCaptureEnabled) {
                PhotoProvider.file(this@MainActivity).delete()
                val camera = Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, PhotoProvider.URI)
                camera.clipData = ClipData.newRawUri("", PhotoProvider.URI)
                camera.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
                chooser.putExtra(Intent.EXTRA_INITIAL_INTENTS, arrayOf(camera))
            }
            startActivityForResult(chooser, CHOOSE_FILE)
            return true
        }
    }

    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        if (request != CHOOSE_FILE) return
        val photo = PhotoProvider.URI.takeIf { PhotoProvider.file(this).length() > 0 }
        val file = if (result == RESULT_OK) data?.data ?: photo else null
        chosen?.onReceiveValue(file?.let { arrayOf(it) })
        chosen = null
    }

    /** 网页里的 window.nioApp。安全验证的第三方内嵌页也能调用，这里不能返回任何数据。 */
    private inner class Bridge {
        private val saves = Saves(this@MainActivity)

        @JavascriptInterface
        fun beginSave(name: String, type: String): Int = saves.begin(name, type)

        @JavascriptInterface
        fun writeSave(id: Int, base64: String) = saves.write(id, base64)

        @JavascriptInterface
        fun endSave(id: Int) {
            val message = saves.end(id)
            runOnUiThread { toast(message) }
        }

        @JavascriptInterface
        fun changeServer() = runOnUiThread { this@MainActivity.changeServer() }

        /** 状态栏跟随皮肤的颜色 */
        @JavascriptInterface
        fun setBar(color: String) {
            val parsed = runCatching { Color.parseColor(color) }.getOrNull() ?: return
            runOnUiThread { paintBar(findViewById(R.id.bar), parsed) }
        }
    }
}
