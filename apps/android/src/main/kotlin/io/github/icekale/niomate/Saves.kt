package io.github.icekale.niomate

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.util.Base64
import java.io.IOException
import java.io.OutputStream

/** 网页生成的文件：图片存进相册，其余存进「下载」。文件可能有几十 MB，所以分段写入。 */
class Saves(private val context: Context) {
    private class Save(val uri: Uri, val image: Boolean, val out: OutputStream)

    private val open = HashMap<Int, Save>()
    private var last = 0

    fun begin(name: String, type: String): Int {
        val mime = type.substringBefore(';').ifEmpty { "application/octet-stream" }
        val image = mime.startsWith("image/")
        val volume = MediaStore.VOLUME_EXTERNAL_PRIMARY
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, mime)
            put(MediaStore.MediaColumns.RELATIVE_PATH, if (image) Environment.DIRECTORY_PICTURES + "/NIO Mate" else Environment.DIRECTORY_DOWNLOADS)
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val id = ++last
        try {
            val into = if (image) MediaStore.Images.Media.getContentUri(volume) else MediaStore.Downloads.getContentUri(volume)
            val uri = context.contentResolver.insert(into, values) ?: return id
            open[id] = Save(uri, image, context.contentResolver.openOutputStream(uri) ?: return id)
        } catch (_: IOException) {
            // end 会报告失败
        } catch (_: IllegalStateException) {
            // 同名的文件太多，系统不再自动加编号
        }
        return id
    }

    fun write(id: Int, base64: String) {
        val save = open[id] ?: return
        try {
            save.out.write(Base64.decode(base64, Base64.DEFAULT))
        } catch (_: IOException) {
            open.remove(id)
            context.contentResolver.delete(save.uri, null, null)
        }
    }

    /** 返回给用户看的结果。 */
    fun end(id: Int): String {
        val save = open.remove(id) ?: return context.getString(R.string.save_failed)
        try {
            save.out.close()
        } catch (_: IOException) {
            context.contentResolver.delete(save.uri, null, null)
            return context.getString(R.string.save_failed)
        }
        context.contentResolver.update(save.uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        return context.getString(if (save.image) R.string.saved_picture else R.string.saved_file)
    }
}
