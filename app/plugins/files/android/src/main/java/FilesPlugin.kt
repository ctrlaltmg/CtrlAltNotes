// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 CtrlAltNotes contributors
// The sync file on Android: pick it with the system picker (Google Drive, Files, any provider),
// keep the permission across restarts, and copy it to or from a private local file. Only the
// app's Rust side calls this (the web page has no permission for it), and every local path must
// be inside the app's own data folder.
// Updates (docs/technical/25-updates.md): fetch the update feed, download an update, and hand it
// to Android's installer. Only the two update addresses are reachable, over HTTPS; the Rust side
// checks the download's signature before it asks for the install, and Android itself refuses an
// APK that is not signed with the app's own key or is older than the installed version.
package app.ctrlaltnotes.files

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.core.content.ContextCompat
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.URL
import javax.net.ssl.HttpsURLConnection

@InvokeArg
class PickArgs {
  var create: Boolean = false
  var fileName: String? = null
  var mime: String? = null
  var persist: Boolean = false
}

@InvokeArg
class CopyArgs {
  lateinit var uri: String
  lateinit var path: String
}

@InvokeArg
class UriArgs {
  lateinit var uri: String
}

@InvokeArg
class FetchArgs {
  lateinit var url: String
  var maxBytes: Long = 0
}

@InvokeArg
class DownloadArgs {
  lateinit var url: String
  lateinit var path: String
  var maxBytes: Long = 0
}

@InvokeArg
class PathArgs {
  lateinit var path: String
}

@InvokeArg
class LinkArgs {
  lateinit var url: String
}

@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {
  // same cap as the sync engine (MAX_BUNDLE_BYTES)
  private val maxBytes = 1024L * 1024L * 1024L
  private val rw = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION

  /** A web or mail link in the person's browser or mail app. The Rust side has checked it; other
   * kinds (files, other apps' links) are refused here too. */
  @Command
  fun openLink(invoke: Invoke) {
    try {
      val uri = Uri.parse(invoke.parseArgs(LinkArgs::class.java).url)
      if (uri.scheme !in setOf("http", "https", "mailto")) throw Exception("this link cannot be opened")
      activity.startActivity(
        Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      )
      invoke.resolve(JSObject())
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not open the link")
    }
  }

  // with its real type, Android keeps the extension when it renames a duplicate ("note (1).md")
  private fun documentType(mime: String?): String =
    mime?.takeIf { Regex("[a-z]+/[a-z0-9.+-]+").matches(it) } ?: "application/octet-stream"

  @Command
  fun pick(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(PickArgs::class.java)
      val intent = Intent(if (args.create) Intent.ACTION_CREATE_DOCUMENT else Intent.ACTION_OPEN_DOCUMENT)
      intent.addCategory(Intent.CATEGORY_OPENABLE)
      intent.type = if (args.create) documentType(args.mime) else "*/*"
      if (args.create) intent.putExtra(Intent.EXTRA_TITLE, args.fileName ?: "ctrlaltnotes.canb")
      intent.addFlags(if (args.persist) rw or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION else rw)
      startActivityForResult(invoke, intent, "pickResult")
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not open the file picker")
    }
  }

  @ActivityCallback
  fun pickResult(invoke: Invoke, result: ActivityResult) {
    try {
      val ret = JSObject()
      val uri = result.data?.data
      if (result.resultCode != Activity.RESULT_OK || uri == null) {
        invoke.resolve(ret) // cancelled: no uri
        return
      }
      // the sync file: keep read and write access after the app restarts
      if (invoke.parseArgs(PickArgs::class.java).persist) {
        activity.contentResolver.takePersistableUriPermission(uri, rw)
      }
      ret.put("uri", uri.toString())
      ret.put("name", displayName(uri))
      invoke.resolve(ret)
    } catch (ex: Exception) {
      invoke.reject(ex.message ?: "could not use the chosen file")
    }
  }

  // the file may live in a cloud app that downloads it first: never on the main thread, where
  // Android would stop the app for not answering
  @Command
  fun copyIn(invoke: Invoke) {
    val args = invoke.parseArgs(CopyArgs::class.java)
    background(invoke, "could not read the sync file") {
      val dest = privateFile(args.path)
      val tmp = File(dest.parentFile, dest.name + ".part")
      val input: InputStream = activity.contentResolver.openInputStream(Uri.parse(args.uri))
        ?: throw Exception("the sync file cannot be read")
      val total = try {
        input.use { inp -> FileOutputStream(tmp).use { out -> copyCapped(inp, out, maxBytes).also { out.fd.sync() } } }
      } catch (ex: Exception) {
        tmp.delete()
        throw ex
      }
      if (total == 0L) {
        // a new, empty document: there is nothing to merge yet
        tmp.delete()
        dest.delete()
      } else if (!tmp.renameTo(dest)) {
        throw Exception("could not store the local copy")
      }
      JSObject().put("exists", total > 0L)
    }
  }

  @Command
  fun copyOut(invoke: Invoke) {
    val args = invoke.parseArgs(CopyArgs::class.java)
    background(invoke, "could not write the sync file") {
      val src = privateFile(args.path)
      if (!src.isFile) throw Exception("nothing to write")
      if (src.length() > maxBytes) throw Exception("the sync file is too large")
      val uri = Uri.parse(args.uri)
      // "wt" replaces the contents; some providers only offer "w"
      val output: OutputStream = try {
        activity.contentResolver.openOutputStream(uri, "wt")
      } catch (_: Exception) {
        null
      } ?: activity.contentResolver.openOutputStream(uri, "w")
        ?: throw Exception("the sync file cannot be written")
      output.use { out -> src.inputStream().use { it.copyTo(out, 64 * 1024) } }
      JSObject()
    }
  }

  @Command
  fun release(invoke: Invoke) {
    try {
      val args = invoke.parseArgs(UriArgs::class.java)
      activity.contentResolver.releasePersistableUriPermission(Uri.parse(args.uri), rw)
    } catch (_: Exception) {
      // already gone: nothing to give back
    }
    invoke.resolve(JSObject())
  }

  // ---- updates

  /** The only addresses the app ever asks for: the update feed and the project's releases. */
  private val updateAddresses = listOf(
    "https://ctrlaltnotes.com/update.json",
    "https://github.com/ctrlaltmg/ctrlaltnotes/releases/download/",
  )

  /** Open an HTTPS GET, following at most five redirects, each to HTTPS (GitHub sends release
   * files from its download host). No cookies, no identifiers: a plain request. */
  private fun open(url: String): HttpsURLConnection {
    if (updateAddresses.none { url.startsWith(it) }) throw Exception("not an update address")
    var u = URL(url)
    for (hop in 0..5) {
      if (u.protocol != "https") throw Exception("updates are only fetched over HTTPS")
      val c = u.openConnection() as HttpsURLConnection
      c.instanceFollowRedirects = false
      c.useCaches = false
      c.connectTimeout = 20_000
      c.readTimeout = 30_000
      c.setRequestProperty("User-Agent", "CtrlAltNotes")
      val code = c.responseCode
      if (code in 300..399) {
        val to = c.getHeaderField("Location") ?: throw Exception("a redirect without a target")
        c.disconnect()
        u = URL(u, to)
        continue
      }
      if (code != 200) {
        c.disconnect()
        throw Exception("the server answered $code")
      }
      return c
    }
    throw Exception("too many redirects")
  }

  private fun copyCapped(input: InputStream, out: OutputStream, max: Long): Long {
    var total = 0L
    val buf = ByteArray(64 * 1024)
    while (true) {
      val n = input.read(buf)
      if (n < 0) break
      total += n
      if (total > max) throw Exception("the file is larger than expected")
      out.write(buf, 0, n)
    }
    return total
  }

  /** Network work never runs on the main thread. */
  private fun background(invoke: Invoke, fallback: String, work: () -> JSObject) {
    Thread {
      try {
        invoke.resolve(work())
      } catch (ex: Exception) {
        invoke.reject(ex.message ?: fallback)
      }
    }.start()
  }

  @Command
  fun fetchText(invoke: Invoke) {
    val args = invoke.parseArgs(FetchArgs::class.java)
    background(invoke, "could not check for updates") {
      val c = open(args.url)
      val bytes = java.io.ByteArrayOutputStream()
      try {
        c.inputStream.use { copyCapped(it, bytes, args.maxBytes) }
      } finally {
        c.disconnect()
      }
      JSObject().put("text", String(bytes.toByteArray(), Charsets.UTF_8))
    }
  }

  @Command
  fun download(invoke: Invoke) {
    val args = invoke.parseArgs(DownloadArgs::class.java)
    background(invoke, "could not download the update") {
      val dest = privateFile(args.path)
      dest.parentFile?.mkdirs()
      val tmp = File(dest.parentFile, dest.name + ".part")
      val c = open(args.url)
      try {
        c.inputStream.use { inp -> FileOutputStream(tmp).use { out -> copyCapped(inp, out, args.maxBytes); out.fd.sync() } }
      } catch (ex: Exception) {
        tmp.delete()
        throw ex
      } finally {
        c.disconnect()
      }
      if (!tmp.renameTo(dest)) throw Exception("could not store the update")
      JSObject()
    }
  }

  private val installStatus = activity.packageName + ".UPDATE_STATUS"
  private var receiver: BroadcastReceiver? = null

  /** Android asks the person to confirm the install; the request to do so arrives here. */
  private fun listen() {
    if (receiver != null) return
    val r = object : BroadcastReceiver() {
      override fun onReceive(context: Context, intent: Intent) {
        if (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, -999) != PackageInstaller.STATUS_PENDING_USER_ACTION) return
        val confirm = if (Build.VERSION.SDK_INT >= 33) {
          intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        } else {
          @Suppress("DEPRECATION")
          intent.getParcelableExtra(Intent.EXTRA_INTENT)
        } ?: return
        confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity.startActivity(confirm)
      }
    }
    ContextCompat.registerReceiver(activity, r, IntentFilter(installStatus), ContextCompat.RECEIVER_NOT_EXPORTED)
    receiver = r
  }

  /** May this app install updates? If not, opens the setting where the person allows it. */
  @Command
  fun mayInstall(invoke: Invoke) {
    val allowed = Build.VERSION.SDK_INT < 26 || activity.packageManager.canRequestPackageInstalls()
    if (!allowed) {
      activity.startActivity(
        Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + activity.packageName))
          .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      )
    }
    invoke.resolve(JSObject().put("allowed", allowed))
  }

  /** Hand a downloaded (and already checked) update to Android's installer. */
  @Command
  fun installApk(invoke: Invoke) {
    val args = invoke.parseArgs(PathArgs::class.java)
    background(invoke, "could not install the update") {
      val f = privateFile(args.path)
      if (!f.isFile) throw Exception("no update to install")
      listen()
      val installer = activity.packageManager.packageInstaller
      val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
      params.setAppPackageName(activity.packageName)
      val id = installer.createSession(params)
      installer.openSession(id).use { s ->
        s.openWrite("update.apk", 0, f.length()).use { out ->
          f.inputStream().use { it.copyTo(out, 64 * 1024) }
          s.fsync(out)
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val pending = PendingIntent.getBroadcast(activity, id, Intent(installStatus).setPackage(activity.packageName), flags)
        s.commit(pending.intentSender)
      }
      f.delete()
      JSObject()
    }
  }

  private fun privateFile(path: String): File {
    val f = File(path).canonicalFile
    val root = activity.dataDir.canonicalFile
    if (!f.path.startsWith(root.path + File.separator)) throw Exception("path outside the app's data")
    return f
  }

  private fun displayName(uri: Uri): String {
    try {
      activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) {
          val name = c.getString(0)
          if (!name.isNullOrBlank()) return name
        }
      }
    } catch (_: Exception) {
    }
    return "ctrlaltnotes.canb"
  }
}
