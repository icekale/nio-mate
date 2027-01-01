package io.github.icekale.niomate

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import java.io.File
import java.io.FileNotFoundException

/** 缓存里交给其他应用的两个文件：相机写进来的车位照片（不进相册），和交给系统安装器的新版本。各只有一份，下次覆盖。 */
class SharedFiles : ContentProvider() {
    override fun onCreate() = true

    private fun fileOf(uri: Uri) = when (uri) {
        PHOTO -> photo(context!!)
        PACKAGE -> newVersion(context!!)
        else -> throw FileNotFoundException(uri.toString())
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
        ParcelFileDescriptor.open(fileOf(uri), ParcelFileDescriptor.parseMode(mode))

    override fun getType(uri: Uri) = if (uri == PACKAGE) PACKAGE_TYPE else "image/jpeg"

    override fun query(uri: Uri, columns: Array<String>?, where: String?, args: Array<String>?, order: String?) =
        MatrixCursor(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)).apply {
            val file = fileOf(uri)
            addRow(arrayOf<Any>(file.name, file.length()))
        }

    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun update(uri: Uri, values: ContentValues?, where: String?, args: Array<String>?) = 0
    override fun delete(uri: Uri, where: String?, args: Array<String>?) = 0

    companion object {
        const val PACKAGE_TYPE = "application/vnd.android.package-archive"
        val PHOTO: Uri = Uri.parse("content://io.github.icekale.niomate.files/photo.jpg")
        val PACKAGE: Uri = Uri.parse("content://io.github.icekale.niomate.files/update.apk")
        fun photo(context: Context) = File(context.cacheDir, "photo.jpg")
        fun newVersion(context: Context) = File(context.cacheDir, "update.apk")
    }
}
