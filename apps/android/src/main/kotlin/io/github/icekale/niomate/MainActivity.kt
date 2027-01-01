package io.github.icekale.niomate

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.MediaStore
import android.view.Gravity
import android.view.View
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.GridLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.window.OnBackInvokedDispatcher
import org.json.JSONObject
import kotlin.concurrent.thread

/** 关掉页面上最后打开的对话框；没有对话框时返回 false。页面分在外壳和内嵌的一层里。 */
private const val CLOSE_DIALOG = """(() => {
  const inner = [...document.querySelectorAll('#workspace iframe, #all-status-frame iframe')].map(frame => frame.contentDocument);
  for (const page of [...inner, document]) {
    const dialog = [...page?.querySelectorAll('dialog[open], [aria-modal=true]') ?? []].filter(item => item.getClientRects().length).pop();
    if (!dialog) continue;
    if (dialog.close) dialog.close();
    else dialog.querySelector('[aria-label^="关闭"], [aria-label="Close"], [aria-label="Close dialog"]')?.click();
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
private const val PAGE = "page"
const val CAR = "car"
/** 更老的 WebView 运行不了网页，只会一直停在「正在读取」 */
private const val OLDEST_WEBVIEW = 93
/** 多久没有回应就不再等。经应用里的代理时要试几条路，它自己会先给出结果 */
private const val WAIT = 15_000L
private const val WAIT_AWAY = 35_000L
/** 上次的车况一张卡片至少要多宽（dp，标准字体时） */
private const val CARD_WIDTH = 170
/** 网页进程上次被结束的时间 */
private var goneAt = 0L

/** 显示服务器上的网页。车辆数据和设置都在服务器，这里只有地址和访问凭据。 */
class MainActivity : Activity() {
    private lateinit var server: Server
    private lateinit var web: WebView
    /** 盖在网页上面：正在连接，或连不上的原因 */
    private lateinit var cover: View
    /** 正在看的页面，应用被系统回收后还回到这里 */
    private lateinit var page: String
    /** 已经显示过网页，可以重新载入 */
    private var shown = false
    private var failed = false
    /** 服务器回答了 5xx。系统先报告这个，再报告页面开始载入。 */
    private var refused = false
    private var chosen: ValueCallback<Array<Uri>>? = null
    private var update: Update? = null
    private val slow = Runnable { showCover(getString(R.string.connecting)) }
    private val late = Runnable {
        fail(getString(R.string.no_answer))
        web.stopLoading()
    }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val saved = Server.load(this)
        if (saved == null) {
            changeServer()
            return finish()
        }
        server = saved
        // 装好以后留下的。被系统回收后回来的不删，安装器可能正要读它
        if (state == null) SharedFiles.newVersion(this).delete()
        page = state?.getString(PAGE)?.takeIf { originOf(it) == server.url } ?: (server.url + "/")
        setContentView(R.layout.main)
        fitBars(findViewById(R.id.bar), findViewById(R.id.content))
        cover = findViewById(R.id.cover)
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
        web.setDownloadListener { _, _, _, _, _ -> toast(getString(R.string.old_server)) }
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, ::back)
        }
        // 网页登录只保持 30 天。凭据在改密码前一直有效，每次打开都重新写入
        val secure = if (server.url.startsWith("https:")) "; Secure" else ""
        CookieManager.getInstance()
            .setCookie(server.url, "dash_auth=${server.token}; Path=/; Max-Age=31536000; HttpOnly; SameSite=Lax$secure")
        Refresh.schedule(this)
        val version = chromeIn(web.settings.userAgentString)
        if (version == null || version >= OLDEST_WEBVIEW) return load()
        showCover(getString(R.string.old_webview_title), getString(R.string.old_webview, version))
        findViewById<View>(R.id.retry).visibility = View.GONE
    }

    override fun onConfigurationChanged(now: Configuration) {
        super.onConfigurationChanged(now)
        if (::cover.isInitialized && cover.visibility == View.VISIBLE) showCars()
    }

    /** 没有 reason 是还在连接。两种时候都带上次的车况，位置不变。 */
    private fun showCover(title: String, reason: String? = null) {
        findViewById<TextView>(R.id.title).text = title
        findViewById<TextView>(R.id.reason).text = reason
        for (id in listOf(R.id.reason, R.id.actions)) findViewById<View>(id).visibility = if (reason == null) View.GONE else View.VISIBLE
        showCars()
        cover.visibility = View.VISIBLE
    }

    private fun showCars() {
        // 这一页只有浅色，卡片不跟随系统的深色模式
        val day = Configuration(resources.configuration)
        day.uiMode = day.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv() or Configuration.UI_MODE_NIGHT_NO
        val grid = findViewById<GridLayout>(R.id.cars)
        grid.removeAllViews()
        val cards = CarWidget.cards(createConfigurationContext(day), grid)
        grid.columnCount = (day.screenWidthDp / day.fontScale / CARD_WIDTH).toInt().coerceIn(1, maxOf(1, cards.size))
        // 有卡片时从上往下排，下面的文字变了，卡片也不动
        (grid.parent as LinearLayout).gravity = if (cards.isEmpty()) Gravity.CENTER else Gravity.CENTER_HORIZONTAL
        val gap = resources.getDimensionPixelSize(R.dimen.card_gap)
        for (card in cards) {
            val place = GridLayout.LayoutParams(GridLayout.spec(GridLayout.UNDEFINED), GridLayout.spec(GridLayout.UNDEFINED, 1f))
            place.width = 0
            place.height = resources.getDimensionPixelSize(R.dimen.card_height)
            place.setMargins(gap, gap, gap, gap)
            card.backgroundTintList = getColorStateList(R.color.card)
            grid.addView(card, place)
        }
        findViewById<View>(R.id.last).visibility = if (cards.isEmpty()) View.GONE else View.VISIBLE
    }

    /** 询问可能被别的窗口盖住（例如系统问要不要保存密码），没有回答的下次再问。 */
    private fun askNotify() {
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT < 33 || settings().getBoolean("answered", false)) return
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED || shouldShowRequestPermissionRationale(permission)) return
        requestPermissions(arrayOf(permission), ASK_NOTIFY)
    }

    override fun onRequestPermissionsResult(request: Int, permissions: Array<String>, results: IntArray) {
        if (request == ASK_NOTIFY && results.isNotEmpty()) settings().edit().putBoolean("answered", true).apply()
    }

    /** 刚打开或关掉外网访问时，网页的代理也要换。 */
    private fun load() = Tailnet.proxyWebView(this, server.url) {
        if (isDestroyed) return@proxyWebView
        arrived()
        refused = false
        if (failed) slow.run() else web.postDelayed(slow, 1_500)
        web.postDelayed(late, if (Tailnet.enabled(this)) WAIT_AWAY else WAIT)
        if (shown) web.reload() else web.loadUrl(page)
    }

    /** 有结果了，不再等。 */
    private fun arrived() {
        web.removeCallbacks(slow)
        web.removeCallbacks(late)
    }

    /** 在网页里改了密码、换了车，只记在 Cookie 里；后台任务和下次打开都要用。 */
    private fun keep() {
        // 已经换了服务器，这个旧页面才在后台载入完
        if (Server.load(this)?.url != server.url) return
        val cookies = CookieManager.getInstance().getCookie(server.url)
        settings().edit().putString("car", cookieIn(cookies, "nio_car").orEmpty()).apply()
        val token = tokenIn(cookies) ?: return
        if (token != server.token) server = Server(server.url, token).also { it.save(this) }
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
        askNotify()
        if (failed) load()
    }

    override fun onStop() {
        if (::web.isInitialized) {
            web.onPause()
            keep()
            Refresh.now(this)
        }
        super.onStop()
    }

    override fun onSaveInstanceState(state: Bundle) {
        super.onSaveInstanceState(state)
        if (::page.isInitialized) state.putString(PAGE, page)
    }

    override fun onDestroy() {
        if (::web.isInitialized) {
            arrived()
            update?.close()
            web.destroy()
        }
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
        arrived()
        showCover(
            getString(R.string.unreachable_title),
            getString(if (Tailnet.enabled(this)) R.string.unreachable_away else R.string.unreachable, server.url, reason),
        )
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

        override fun onPageCommitVisible(view: WebView, url: String) {
            shown = true
            arrived()
            if (!failed) cover.visibility = View.GONE
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String, reload: Boolean) {
            if (originOf(url) == server.url) page = url
        }

        override fun onPageFinished(view: WebView, url: String) {
            refused = false
            arrived()
            if (failed) return
            shown = true
            cover.visibility = View.GONE
            selectCar()
            keep()
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) fail(error.description.toString())
        }

        /** 系统只是停下来，不算载入失败，不处理的话一直是空白。 */
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            handler.cancel()
            if (originOf(error.url) != server.url) return
            refused = true
            fail(getString(if (error.primaryError == SslError.SSL_EXPIRED) R.string.certificate_expired else R.string.certificate_untrusted))
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (request.isForMainFrame && response.statusCode >= 500) {
                // 502 可能是应用里的代理连不上服务器，它知道原因
                refused = true
                fail("HTTP ${response.statusCode}")
                if (response.statusCode == 502) thread {
                    val reason = Tailnet.problem(this@MainActivity)
                    runOnUiThread { if (failed && reason.isNotEmpty()) fail(reason) }
                }
            }
            // 使用中改了密码：重新载入后显示登录页
            if (response.statusCode == 401 && request.url.path == "/api/session") view.reload()
        }

        /** 系统内存不足时会先结束网页进程，不处理的话整个应用会退出。 */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            // 刚回到这个页面又被结束，多半是它太大，改回首页
            val now = SystemClock.elapsedRealtime()
            if (now - goneAt < 30_000) page = server.url + "/"
            goneAt = now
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
                SharedFiles.photo(this@MainActivity).delete()
                val camera = Intent(MediaStore.ACTION_IMAGE_CAPTURE).putExtra(MediaStore.EXTRA_OUTPUT, SharedFiles.PHOTO)
                camera.clipData = ClipData.newRawUri("", SharedFiles.PHOTO)
                camera.addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
                chooser.putExtra(Intent.EXTRA_INITIAL_INTENTS, arrayOf(camera))
            }
            startActivityForResult(chooser, CHOOSE_FILE)
            return true
        }
    }

    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        if (request != CHOOSE_FILE) return
        val photo = SharedFiles.PHOTO.takeIf { SharedFiles.photo(this).length() > 0 }
        val file = if (result == RESULT_OK) data?.data ?: photo else null
        chosen?.onReceiveValue(file?.let { arrayOf(it) })
        chosen = null
    }

    /** 网页里的 window.nioApp。安全验证的第三方内嵌页也能调用，除了版本号不返回任何数据。 */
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

        /** 网页用它提示有没有新的安装包 */
        @JavascriptInterface
        fun version(): String = packageManager.getPackageInfo(packageName, 0).versionName.orEmpty()

        /** 下载并安装新版本。不收地址，装什么由应用问服务器 */
        @JavascriptInterface
        fun update() = runOnUiThread {
            if (this@MainActivity.update?.open != true && !isFinishing) this@MainActivity.update = Update(this@MainActivity, server)
        }

        /** 状态栏跟随皮肤的颜色 */
        @JavascriptInterface
        fun setBar(color: String) {
            val parsed = runCatching { Color.parseColor(color) }.getOrNull() ?: return
            runOnUiThread { paintBar(findViewById(R.id.bar), parsed) }
        }
    }
}
