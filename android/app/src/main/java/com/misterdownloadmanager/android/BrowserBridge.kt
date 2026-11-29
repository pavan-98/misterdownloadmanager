package com.misterdownloadmanager.android

import android.net.Uri
import android.os.Environment
import android.util.Base64
import android.util.Log
import android.webkit.CookieManager
import android.webkit.WebView
import androidx.webkit.JavaScriptReplyProxy
import androidx.webkit.ScriptHandler
import androidx.webkit.WebMessageCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.lang.ref.WeakReference
import java.security.SecureRandom
import java.util.WeakHashMap
import java.util.concurrent.Executors

/**
 * The bridge between the pages of the phone's browser and the app (assets/browser/page.js, which
 * runs before each page's own scripts): the browser add-on's video button (extension/video.js,
 * the add-on's own), a form's posted fields, and a file a page made itself (`blob:`).
 *
 * It answers only MDM's own script, as the maintainer asked (#2133):
 * - each page (each document, each frame) says hello first, with the key only page.js holds (this
 *   process's, written into the script, never into the page's reach), and its own secret, made
 *   by that page: every later message from that page must carry that secret, and every answer
 *   carries it back;
 * - every message names the origin it comes from, which must be the one the WebView says
 *   (`sourceOrigin`), and an http(s) one;
 * - the bridge's global name is random and page.js takes it away before the page runs.
 * Its cookies go only with the address they belong to, and never into a log.
 */
object BrowserBridge {
    private val random = SecureRandom()
    private fun token(bytes: Int) = ByteArray(bytes).also(random::nextBytes).joinToString("") { "%02x".format(it) }

    /** This process's: the global name page.js finds the bridge under, and the key of its hello. */
    private val name = "mdm" + token(12)
    private val key = token(32)

    /** Each page's own secret and origin, by the WebView's proxy for that page. */
    private val pages = WeakHashMap<JavaScriptReplyProxy, Pair<String, String>>()

    /** The app's answers may wait (a look-up's question): a thread of their own. */
    private val worker = Executors.newSingleThreadExecutor()

    private var script: ScriptHandler? = null
    private var scriptLanguage: String? = null
    private var listening = false

    /** The WebView the script and the listener are on (a new one after its page's process ended). */
    private var attached = WeakReference<WebView>(null)

    /** The largest file a page made itself that is saved (bytes). */
    private const val BLOB_MAX = 200L * 1024 * 1024

    /** A form's posted fields, by the address it posted to, kept a minute for its download. */
    private val forms = HashMap<String, Pair<String, Long>>()

    /** Whether this WebView can have the bridge (WebView 88 and later). */
    fun supported() = WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT) &&
        WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)

    /** page.js (with video.js in it, the add-on's words in [language]) on every page from now on. */
    fun attach(view: WebView, language: String) {
        if (!supported()) return
        if (attached.get() !== view) {
            attached = WeakReference(view)
            script = null
            scriptLanguage = null
            listening = false
            pages.clear()
        }
        if (language == scriptLanguage) return
        val assets = view.context.assets
        val read = { path: String -> assets.open(path).bufferedReader().use { it.readText() } }
        val source = try {
            read("browser/page.js")
                .replace("__MDM_BRIDGE__", name)
                .replace("__MDM_SECRET__", key)
                .replace("__MDM_MESSAGES__", messages(read, language))
                .replace("/*__MDM_VIDEO_JS__*/", read("browser/video.js"))
        } catch (e: Exception) {
            Log.w("mdm", "browser: page.js", e)
            return
        }
        script?.remove()
        script = WebViewCompat.addDocumentStartJavaScript(view, source, setOf("*"))
        scriptLanguage = language
        if (!listening) {
            WebViewCompat.addWebMessageListener(view, name, setOf("*")) { _, message, origin, _, reply ->
                heard(view, message, origin, reply)
            }
            listening = true
        }
    }

    /** The add-on's messages.json in [language] (else its base language's, else English's). */
    private fun messages(read: (String) -> String, language: String): String {
        val tries = listOf(language.replace('-', '_'), language.substringBefore('-').substringBefore('_'), "en")
        for (l in tries) {
            try {
                return JSONObject(read("browser/locales/$l/messages.json")).toString()
            } catch (e: Exception) {
                // Not this one.
            }
        }
        return "{}"
    }

    /** A message from a page: its hello, or (with its secret) a question, a form, a file's part. */
    private fun heard(view: WebView, message: WebMessageCompat, sourceOrigin: Uri, reply: JavaScriptReplyProxy) {
        val m = try {
            JSONObject(message.data ?: return)
        } catch (e: Exception) {
            return
        }
        val origin = sourceOrigin.toString()
        if (!(origin.startsWith("https://") || origin.startsWith("http://")) || m.optString("origin") != origin) return
        if (m.optString("kind") == "hello") {
            val secret = m.optString("page")
            if (m.optString("secret") == key && secret.length >= 32 && pages[reply] == null) pages[reply] = secret to origin
            return
        }
        val (secret, pageOrigin) = pages[reply] ?: return
        if (m.optString("secret") != secret || pageOrigin != origin) return
        when (m.optString("kind")) {
            "native" -> native(view, m, secret, reply)
            "form" -> form(m)
            "blob" -> blobPart(view, m, origin)
        }
    }

    /** A question for the app (the video button's), with the WebView's cookies; its answer back. */
    private fun native(view: WebView, m: JSONObject, secret: String, reply: JavaScriptReplyProxy) {
        val id = m.optInt("id")
        val msg = m.optJSONObject("msg") ?: return
        val cookies = CookieManager.getInstance()
        val jar = JSONArray()
        val addresses = m.optJSONArray("cookiesFor") ?: JSONArray()
        for (i in 0 until addresses.length()) {
            val address = addresses.optString(i)
            val uri = Uri.parse(address)
            if (uri.scheme != "https" && uri.scheme != "http") continue
            val line = cookies.getCookie(address) ?: continue
            if (i == 0) msg.put("cookies", line)
            for (pair in line.split(";")) {
                val at = pair.indexOf('=')
                if (at <= 0) continue
                jar.put(
                    JSONObject()
                        .put("name", pair.substring(0, at).trim())
                        .put("value", pair.substring(at + 1).trim())
                        .put("domain", uri.host ?: continue)
                        .put("hostOnly", true)
                        .put("path", "/")
                        .put("secure", uri.scheme == "https"),
                )
            }
        }
        if (jar.length() > 0) msg.put("cookieJar", jar)
        msg.put("userAgent", view.settings.userAgentString)
        msg.put("private", Browser.isPrivate())
        worker.execute {
            val answer = try {
                JSONObject(nativeButton(msg.toString()))
            } catch (e: Exception) {
                JSONObject().put("ok", false)
            }
            view.post {
                try {
                    reply.postMessage(JSONObject().put("secret", secret).put("id", id).put("reply", answer).toString())
                } catch (e: Exception) {
                    // The page has gone.
                }
            }
        }
    }

    private fun form(m: JSONObject) {
        val url = m.optString("url")
        val body = m.optString("post")
        if (!(url.startsWith("https://") || url.startsWith("http://")) || body.length > 1024 * 1024) return
        val now = System.currentTimeMillis()
        forms.entries.removeAll { now - it.value.second > 60_000 }
        forms[url] = body to now
    }

    /** The fields last posted to [url] in the past minute, if any: its download posts them again. */
    fun posted(url: String): String? {
        val (body, at) = forms[url] ?: return null
        return body.takeIf { System.currentTimeMillis() - at <= 60_000 }
    }

    // ---- a file the page made itself ----

    private class Saving(val file: File, val out: FileOutputStream, var written: Long)

    private val saving = HashMap<String, Saving>()
    private val names = HashMap<String, String>()

    /** The pages of [url]'s origin asked for the file at that `blob:` address, to save as [name]. */
    fun saveBlob(view: WebView, url: String, name: String) {
        if (!supported()) {
            Browser.say("pageFile")
            return
        }
        val origin = Uri.parse(url.removePrefix("blob:")).let { "${it.scheme}://${it.authority}" }
        names[url] = name
        val asked = pages.filter { it.value.second == origin }
        if (asked.isEmpty()) Browser.say("pageFile")
        for ((reply, page) in asked) {
            try {
                reply.postMessage(JSONObject().put("secret", page.first).put("blob", url).put("max", BLOB_MAX).toString())
            } catch (e: Exception) {
                // That page has gone.
            }
        }
    }

    private fun blobPart(view: WebView, m: JSONObject, origin: String) {
        val url = m.optString("url")
        if (!url.startsWith("blob:$origin/")) return
        val name = names[url] ?: return
        if (m.optBoolean("tooLarge")) {
            names.remove(url)
            Browser.say("pageFile")
            return
        }
        try {
            val at = m.optLong("at")
            val s = saving[url] ?: run {
                if (at != 0L) return
                val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "MisterDownloadManager")
                dir.mkdirs()
                val file = free(dir, name)
                Saving(file, FileOutputStream(file), 0).also { saving[url] = it }
            }
            if (at != s.written) return
            val bytes = Base64.decode(m.optString("data"), Base64.DEFAULT)
            if (s.written + bytes.size > BLOB_MAX) throw IllegalStateException("too large")
            s.out.write(bytes)
            s.written += bytes.size
            if (m.optBoolean("last")) {
                s.out.close()
                saving.remove(url)
                names.remove(url)
                Browser.say("saved", s.file.name)
            }
        } catch (e: Exception) {
            Log.w("mdm", "browser: a page's file")
            saving.remove(url)?.let {
                it.out.close()
                it.file.delete()
            }
            names.remove(url)
        }
    }

    /** [name] in [dir], numbered when a file has it already ("a (2).csv"). */
    private fun free(dir: File, name: String): File {
        val clean = name.replace(Regex("[/\\\\:*?\"<>|\\u0000-\\u001f]"), "_").ifBlank { "download" }
        var file = File(dir, clean)
        var n = 2
        val stem = clean.substringBeforeLast('.')
        val ext = clean.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
        while (file.exists()) file = File(dir, "$stem ($n)$ext").also { n++ }
        return file
    }

    @JvmStatic private external fun nativeButton(json: String): String
}
