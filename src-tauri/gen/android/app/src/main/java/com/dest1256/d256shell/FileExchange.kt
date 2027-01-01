package com.dest1256.d256shell

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.util.UUID

/**
 * Files that go through the app: the system chooser gives addresses (`content://`), the file transfers work with files.
 * They are streamed through a folder in the cache of the app, never held in memory.
 */
class FileExchange(private val context: Context) {
  private val root = File(context.cacheDir, "xfer")

  fun newDir(kind: String): File = File(File(root, kind), UUID.randomUUID().toString()).apply { mkdirs() }

  /** Only what lies in the exchange folder may be handed out, exported or removed. */
  fun inside(path: String): File? {
    val file = File(path).canonicalFile
    return if (file.path.startsWith(root.canonicalPath + File.separator)) file else null
  }

  fun discardAll() {
    root.deleteRecursively()
  }

  private fun safeName(name: String): String {
    val clean = name.replace('/', '_').replace('\u0000', '_')
    return if (clean.isEmpty() || clean == "." || clean == "..") "file" else clean
  }

  private fun displayName(uri: Uri): String {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
      if (it.moveToFirst()) it.getString(0)?.let { name -> return safeName(name) }
    }
    return safeName(uri.lastPathSegment ?: "file")
  }

  /**
   * A file another app or the chooser named. Only `content://` of somebody else: another app must not be able to name a
   * file of this app (the vault) and have it uploaded.
   */
  fun copyIn(uri: Uri): File {
    require(uri.scheme == "content" && uri.authority?.startsWith(context.packageName) != true) { "Not a shared file" }
    val target = File(newDir("up"), displayName(uri))
    context.contentResolver.openInputStream(uri).use { input ->
      requireNotNull(input) { "The file cannot be read" }
      target.outputStream().use { input.copyTo(it, 64 * 1024) }
    }
    return target
  }

  /** A folder chosen in the system chooser, copied here with everything inside. */
  fun copyTreeIn(tree: Uri): File {
    val rootId = DocumentsContract.getTreeDocumentId(tree)
    val rootUri = DocumentsContract.buildDocumentUriUsingTree(tree, rootId)
    val target = File(newDir("up"), displayName(rootUri))
    fun walk(id: String, into: File, depth: Int) {
      require(depth < 32) { "The folders are nested too deeply" }
      into.mkdirs()
      val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
      val columns = arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE
      )
      context.contentResolver.query(children, columns, null, null, null)?.use { c ->
        while (c.moveToNext()) {
          val child = File(into, safeName(c.getString(1)))
          if (c.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) {
            walk(c.getString(0), child, depth + 1)
          } else {
            val uri = DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0))
            context.contentResolver.openInputStream(uri)?.use { input -> child.outputStream().use { input.copyTo(it, 64 * 1024) } }
          }
        }
      }
    }
    walk(rootId, target, 0)
    return target
  }

  private fun mime(file: File): String =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"

  /** What `dir` holds into the chosen folder. The system gives a new name where one is taken: nothing is overwritten. */
  fun export(dir: File, tree: Uri): Int {
    var count = 0
    fun put(file: File, parent: Uri) {
      val type = if (file.isDirectory) DocumentsContract.Document.MIME_TYPE_DIR else mime(file)
      val made = requireNotNull(DocumentsContract.createDocument(context.contentResolver, parent, type, file.name)) {
        "Could not create ${file.name}"
      }
      if (file.isDirectory) {
        file.listFiles()?.forEach { put(it, made) }
      } else {
        context.contentResolver.openOutputStream(made).use { out ->
          requireNotNull(out) { "Could not write ${file.name}" }
          file.inputStream().use { it.copyTo(out, 64 * 1024) }
        }
        count++
      }
    }
    val top = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
    dir.listFiles()?.forEach { put(it, top) }
    dir.deleteRecursively()
    return count
  }
}
