package io.github.icekale.niomate

import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.view.View
import android.widget.ProgressBar
import android.widget.TextView
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlin.concurrent.thread

/** 只从这两处下载，服务器的回答里有别的地址也不用。 */
private val PLACES = listOf("https://niomate.net/download/", "https://github.com/icekale/nio-mate/releases/download/")
/** 现在约 6 MB。大得离谱的不是安装包 */
private const val LARGEST = 64L * 1024 * 1024

/** 服务器查到的最新安装包，urls 按先后次序试。 */
class NewVersion(val version: String, val urls: List<String>, val sha256: String)

/** 服务器还没有查过，或那一版没有安卓安装包时是 null。 */
fun newVersionIn(answer: String): NewVersion? {
    val found = JSONObject(answer).getJSONObject("update").optJSONObject("android") ?: return null
    val urls = found.getJSONArray("urls")
    return NewVersion(
        found.getString("version"),
        List(urls.length()) { urls.getString(it) }.filter { url -> PLACES.any(url::startsWith) },
        found.getString("sha256"),
    )
}

/** 与 build.gradle.kts 里的 versionCode 算法相同。 */
fun codeOf(version: String): Long = version.split('.').fold(0L) { code, part -> code * 100 + (part.toLongOrNull() ?: 0) }

/** 依次试每个地址，内容和校验值一致才算数。progress 收到百分比，返回 false 就停下。 */
fun download(urls: List<String>, sha256: String, file: File, progress: (Int) -> Boolean): Boolean {
    for (url in urls) {
        val digest = MessageDigest.getInstance("SHA-256")
        try {
            val connection = URL(url).openConnection() as HttpURLConnection
            connection.connectTimeout = 8_000
            connection.readTimeout = 15_000
            if (connection.responseCode != 200) continue
            val size = connection.contentLengthLong
            var done = 0L
            connection.inputStream.use { from ->
                file.outputStream().use { to ->
                    val part = ByteArray(64 * 1024)
                    while (true) {
                        val count = from.read(part)
                        if (count < 0) break
                        done += count
                        if (done > LARGEST) throw IOException("too large")
                        if (!progress(if (size > 0) (done * 100 / size).toInt() else 0)) return false
                        digest.update(part, 0, count)
                        to.write(part, 0, count)
                    }
                }
            }
        } catch (_: IOException) {
            continue
        }
        if (digest.digest().joinToString("") { "%02x".format(it) } == sha256) return true
    }
    return false
}

/** 下载新版本，再交给系统安装器，由用户确认。网页只能叫它开始，不能指定装什么。 */
class Update(private val activity: Activity, private val server: Server) {
    private val dialog = AlertDialog.Builder(activity).setTitle(R.string.update_title).setView(R.layout.update)
        .setPositiveButton(R.string.retry, null).setNegativeButton(android.R.string.cancel, null)
        .setCancelable(false).setOnDismissListener { turn++ }.show()
    /** 取消或重试后，以前的下载不再算数 */
    @Volatile private var turn = 0
    val open get() = dialog.isShowing

    init {
        start()
    }

    fun close() = dialog.dismiss()

    private fun start() {
        val mine = ++turn
        show(activity.getString(R.string.update_looking), -1)
        thread {
            val part = File.createTempFile("update", null, activity.cacheDir)
            try {
                val found = newVersionIn(server.get(activity, "/api/app-update").decodeToString()) ?: throw Refused(R.string.update_none)
                if (codeOf(found.version) <= installed(activity).longVersionCode) throw Refused(R.string.update_latest)
                val words = activity.getString(R.string.update_downloading, found.version)
                var shown = -1
                val done = download(found.urls, found.sha256, part) { percent ->
                    if (percent != shown) later(mine) { show(words, percent) }
                    shown = percent
                    turn == mine
                }
                if (turn != mine) return@thread
                if (!done) throw Refused(R.string.update_failed)
                check(activity, part)
                if (!part.renameTo(SharedFiles.newVersion(activity))) throw IOException()
                later(mine) {
                    show(activity.getString(R.string.update_ready, found.version), null, R.string.update_install, ::install)
                    // 离开了应用就不打扰，回来再点「安装」
                    if (dialog.window?.decorView?.hasWindowFocus() == true) install()
                }
            } catch (refused: Refused) {
                later(mine) { show(refused.words.text(activity), null, R.string.retry, ::start) }
            } catch (_: IOException) {
                later(mine) { show(activity.getString(R.string.update_failed), null, R.string.retry, ::start) }
            } catch (_: JSONException) {
                later(mine) { show(activity.getString(R.string.update_none), null, R.string.retry, ::start) }
            } finally {
                part.delete()
            }
        }
    }

    private fun later(mine: Int, run: () -> Unit) = activity.runOnUiThread { if (turn == mine && dialog.isShowing) run() }

    /** percent 是 null 时不显示进度，负数是还不知道进度。 */
    private fun show(words: String, percent: Int?, action: Int = 0, run: () -> Unit = {}) {
        dialog.findViewById<TextView>(R.id.message).text = words
        val bar = dialog.findViewById<ProgressBar>(R.id.progress)
        bar.visibility = if (percent == null) View.GONE else View.VISIBLE
        bar.isIndeterminate = percent != null && percent < 0
        bar.progress = percent ?: 0
        val button = dialog.getButton(AlertDialog.BUTTON_POSITIVE)
        button.visibility = if (action == 0) View.GONE else View.VISIBLE
        if (action != 0) button.setText(action)
        // 点了不关掉对话框：第一次要先允许安装应用，回来还能再点
        button.setOnClickListener { run() }
    }

    private fun install() = try {
        activity.startActivity(
            Intent(Intent.ACTION_VIEW).setDataAndType(SharedFiles.PACKAGE, SharedFiles.PACKAGE_TYPE)
                // 不单独开一个任务的话，装好后点「打开」会回到桌面
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    } catch (_: ActivityNotFoundException) {
        activity.toast(activity.getString(R.string.update_no_installer))
    }
}

private const val SIGNERS = PackageManager.GET_SIGNING_CERTIFICATES

private fun installed(context: Context): PackageInfo = context.packageManager.getPackageInfo(context.packageName, SIGNERS)

/** 系统也会核对签名，但只说“未安装”。自己构建的应用装不上发布的版本，在这里说清楚。 */
private fun check(context: Context, file: File) {
    // 安卓 11 及以下只给 GET_SIGNING_CERTIFICATES 时，不读安装包里的签名
    @Suppress("DEPRECATION")
    val theirs = context.packageManager.getPackageArchiveInfo(file.path, SIGNERS or PackageManager.GET_SIGNATURES)
    if (theirs?.packageName != context.packageName) throw Refused(R.string.update_failed)
    fun signers(info: PackageInfo) = info.signingInfo?.apkContentsSigners?.toSet()
    if (signers(theirs) != signers(installed(context))) throw Refused(R.string.update_signature)
}
