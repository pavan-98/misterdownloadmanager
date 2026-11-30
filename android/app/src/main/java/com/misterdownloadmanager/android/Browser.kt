package com.misterdownloadmanager.android

import android.annotation.SuppressLint
import android.app.Activity
import android.app.AlertDialog
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.CookieManager
import android.webkit.GeolocationPermissions
import android.webkit.PermissionRequest
import android.webkit.URLUtil
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebSettings
import android.webkit.WebStorage
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.lang.ref.WeakReference

/**
 * The phone's own browser, on the app's Browser tab (crates/app/src/browser.rs): a WebView laid
 * over the tab's page, under the bar the app draws itself (the address, reload, the menu) and
 * above its bottom bar. The app says where it goes and whether it shows ([place], each time that
 * changes); the WebView says how the page goes ([nativeState]).
 *
 * What a page downloads comes to MDM with the WebView's cookies for it, the page as its referrer
 * and the WebView's User-Agent ([nativeDownload]), as the browser add-on hands a download over
 * on the desktop; a file Options' rules leave alone goes to Android's DownloadManager with the
 * same. Android gives no app a way into another browser's downloads: in its own, MDM is the
 * browser.
 *
 * Kept safe as the maintainer asked (#2133): no file or content access for pages, Safe Browsing
 * on, no geolocation, camera or microphone, no other app's address opened without Android's
 * BROWSABLE check, the cookies sent only with their own download and never logged.
 */
@SuppressLint("StaticFieldLeak")
object Browser {
    private var activity = WeakReference<Activity>(null)
    private var web: WebView? = null

    /** A video in full screen (the page's player asked for it), over everything. */
    private var fullScreen: View? = null
    private var fullScreenDone: WebChromeClient.CustomViewCallback? = null

    /** What the app said last ([place]). */
    private var placed = JSONObject()

    /** The WebView's User-Agent, once it exists (for the app's own requests for its pages). */
    @Volatile private var agent: String? = null
    private var private = false

    fun init(activity: Activity) {
        this.activity = WeakReference(activity)
    }

    /** From the app's thread ([Platform.call]): done on the main thread, answered at once. */
    fun op(op: String, arg: String): String {
        // Questions answered at once, from any thread: a page's cookies (CookieManager is
        // thread-safe), and the WebView's User-Agent.
        when (op) {
            "cookies" -> return CookieManager.getInstance().getCookie(arg)?.let { "ok:$it" } ?: "none"
            "agent" -> return agent?.let { "ok:$it" } ?: "none"
        }
        val a = activity.get() ?: return "err:no activity"
        a.runOnUiThread {
            try {
                when (op) {
                    "place" -> place(a, JSONObject(arg))
                    "go" -> web?.loadUrl(arg)
                    "back" -> if (fullScreen != null) leaveFullScreen() else web?.takeIf { it.canGoBack() }?.goBack()
                    "forward" -> web?.takeIf { it.canGoForward() }?.goForward()
                    "reload" -> web?.reload()
                    "stop" -> web?.stopLoading()
                    "clear" -> clear()
                }
            } catch (e: Exception) {
                Log.w("mdm", "browser $op", e)
            }
        }
        return "ok:"
    }

    /** Where the WebView goes (the window's pixels), whether it shows, and how it browses. */
    private fun place(a: Activity, p: JSONObject) {
        placed = p
        val shown = p.optBoolean("shown")
        if (!shown) {
            web?.let {
                // The keyboard goes with it, and a video stops making sound behind the app's page.
                it.clearFocus()
                it.visibility = View.GONE
                it.onPause()
            }
            leaveFullScreen()
            return
        }
        val view = web ?: create(a)
        // The add-on's video button and the page bridge, in the interface's language.
        BrowserBridge.attach(view, p.optString("language", "en"))
        val params = FrameLayout.LayoutParams(p.optInt("w"), p.optInt("h"))
        params.gravity = Gravity.TOP or Gravity.LEFT
        params.leftMargin = p.optInt("x")
        params.topMargin = p.optInt("y")
        view.layoutParams = params
        view.settings.javaScriptEnabled = p.optBoolean("javascript", true)
        if (WebViewFeature.isFeatureSupported(WebViewFeature.ALGORITHMIC_DARKENING)) {
            // Only pages with a dark look of their own show it (no page is darkened by force).
            WebSettingsCompat.setAlgorithmicDarkeningAllowed(view.settings, false)
        }
        val wasPrivate = private
        private = p.optBoolean("private")
        if (private && !wasPrivate) clear()
        if (view.visibility != View.VISIBLE) {
            view.visibility = View.VISIBLE
            view.onResume()
        }
        // The app's bar is being typed in: the keyboard is the app's, not the page's.
        if (p.optBoolean("editing") && view.hasFocus()) view.clearFocus()
        if (view.url == null) view.loadUrl(p.optString("home", "https://www.google.com/"))
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun create(a: Activity): WebView {
        val view = WebView(a)
        view.setBackgroundColor(Color.WHITE)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            // No file of the phone's, and no other app's content, for a page.
            allowFileAccess = false
            allowContentAccess = false
            @Suppress("DEPRECATION")
            allowFileAccessFromFileURLs = false
            @Suppress("DEPRECATION")
            allowUniversalAccessFromFileURLs = false
            setGeolocationEnabled(false)
            mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
            mediaPlaybackRequiresUserGesture = true
            setSupportMultipleWindows(false)
            builtInZoomControls = true
            displayZoomControls = false
            loadWithOverviewMode = true
            useWideViewPort = true
            // A browser's User-Agent: WebView's own says "wv", which some sites refuse.
            userAgentString = userAgentString.replace("; wv)", ")")
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.SAFE_BROWSING_ENABLE)) {
            WebSettingsCompat.setSafeBrowsingEnabled(view.settings, true)
        }
        // No X-Requested-With header naming this app to every site.
        if (WebViewFeature.isFeatureSupported(WebViewFeature.REQUESTED_WITH_HEADER_ALLOW_LIST)) {
            WebSettingsCompat.setRequestedWithHeaderOriginAllowList(view.settings, emptySet())
        }
        agent = view.settings.userAgentString
        view.webViewClient = Client
        view.webChromeClient = Chrome
        view.setDownloadListener { url, userAgent, disposition, mime, length ->
            download(url, userAgent, disposition, mime, length, explicit = false)
        }
        view.setOnLongClickListener { longPress(it as WebView) }
        val content = a.findViewById<ViewGroup>(android.R.id.content)
        content.addView(view, FrameLayout.LayoutParams(0, 0))
        web = view
        return view
    }

    /** The page's address, title, progress, Back and Forward, to the app's bar. */
    private fun tell() {
        val view = web ?: return
        val state = JSONObject()
            .put("url", view.url ?: "")
            .put("title", view.title ?: "")
            .put("progress", view.progress)
            .put("loading", view.progress in 0..99)
            .put("back", view.canGoBack() || fullScreen != null)
            .put("forward", view.canGoForward())
            .put("fullScreen", fullScreen != null)
        try {
            nativeState(state.toString())
        } catch (e: UnsatisfiedLinkError) {
            Log.w("mdm", "browser state", e)
        }
    }

    private object Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val url = request.url
            return when (url.scheme?.lowercase()) {
                "http", "https" -> false
                "about", "data", "blob" -> false
                // A magnet: to Add torrent, as one opened with MDM.
                "magnet" -> {
                    nativeLink(url.toString())
                    true
                }
                // Another app's address (a store, mail, a call, an app's own link): Android picks
                // the app, only one that says it can be opened from a browser.
                else -> {
                    outside(view, url.toString())
                    true
                }
            }
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) = tell()

        override fun onPageFinished(view: WebView, url: String?) = tell()

        override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) = tell()

        /** The page's process ended (out of memory, a crash): a new WebView, not the app's end. */
        override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail): Boolean {
            Log.w("mdm", "the browser's page process ended")
            val url = view.url
            (view.parent as? ViewGroup)?.removeView(view)
            view.destroy()
            if (web === view) web = null
            activity.get()?.let { a ->
                if (placed.optBoolean("shown")) {
                    place(a, placed)
                    url?.let { web?.loadUrl(it) }
                }
            }
            return true
        }
    }

    private object Chrome : WebChromeClient() {
        override fun onProgressChanged(view: WebView, newProgress: Int) = tell()

        override fun onReceivedTitle(view: WebView, title: String?) = tell()

        /** The page's player in full screen: its view over the whole window, until it leaves. */
        override fun onShowCustomView(view: View, callback: CustomViewCallback) {
            val a = activity.get() ?: return callback.onCustomViewHidden()
            leaveFullScreen()
            fullScreen = view
            fullScreenDone = callback
            view.setBackgroundColor(Color.BLACK)
            a.findViewById<ViewGroup>(android.R.id.content).addView(
                view,
                FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
            )
            tell()
        }

        override fun onHideCustomView() = leaveFullScreen()

        // No camera, microphone or location for a page.
        override fun onPermissionRequest(request: PermissionRequest) = request.deny()

        override fun onGeolocationPermissionsShowPrompt(origin: String?, callback: GeolocationPermissions.Callback) =
            callback.invoke(origin, false, false)
    }

    private fun leaveFullScreen() {
        val view = fullScreen ?: return
        fullScreen = null
        (view.parent as? ViewGroup)?.removeView(view)
        fullScreenDone?.onCustomViewHidden()
        fullScreenDone = null
        tell()
    }

    /** `url` opened by the app Android picks for it (one that may be opened from a browser). */
    private fun outside(view: WebView, url: String) {
        try {
            val intent = if (url.startsWith("intent:")) {
                Intent.parseUri(url, Intent.URI_INTENT_SCHEME).apply {
                    // Never a component or selector a page names: Android picks.
                    component = null
                    selector = null
                }
            } else {
                Intent(Intent.ACTION_VIEW, Uri.parse(url))
            }
            intent.addCategory(Intent.CATEGORY_BROWSABLE)
            try {
                view.context.startActivity(intent)
            } catch (e: ActivityNotFoundException) {
                // An intent: address's own web page for when no app takes it.
                intent.getStringExtra("browser_fallback_url")
                    ?.takeIf { it.startsWith("https://") || it.startsWith("http://") }
                    ?.let { view.loadUrl(it) }
            }
        } catch (e: Exception) {
            Log.w("mdm", "browser: an address no app opens")
        }
    }

    /**
     * A download the page started (or a link's "Download with MDM", [explicit]): to MDM, or to
     * Android's DownloadManager when Options' rules leave it alone. Its cookies go with it only.
     */
    private fun download(url: String, userAgent: String?, disposition: String?, mime: String?, length: Long, explicit: Boolean) {
        val view = web
        val a = activity.get() ?: return
        val name = fileName(url, disposition, mime)
        if (url.startsWith("blob:")) {
            // A file the page made itself, which no other program can fetch: the page reads it
            // for MDM (BrowserBridge).
            view?.let { BrowserBridge.saveBlob(it, url, name) }
            return
        }
        if (url.startsWith("data:")) {
            say("pageFile")
            return
        }
        val cookies = CookieManager.getInstance().getCookie(url)
        val page = view?.url ?: ""
        val agent = userAgent?.takeIf { it.isNotBlank() } ?: view?.settings?.userAgentString
        val found = JSONObject()
            .put("url", url)
            .put("page", page)
            .put("size", length)
            .put("private", private)
            .put("explicit", explicit)
        cookies?.let { found.put("cookies", it) }
        // The server's own header: the app reads its name as it reads any download's.
        disposition?.takeIf { it.isNotBlank() }?.let { found.put("disposition", it) }
        // A form's download: the fields it posted, posted again.
        BrowserBridge.posted(url)?.let {
            found.put("post", it).put("postType", "application/x-www-form-urlencoded")
        }
        agent?.let { found.put("userAgent", it) }
        mime?.let { found.put("mime", it) }
        when (nativeDownload(found.toString())) {
            "system" -> system(a, url, name, mime, cookies, agent, page)
            else -> {}
        }
    }

    /**
     * A file's name for Android's own downloads and a page's own file (MDM names its own
     * downloads from the server's answer): Content-Disposition's, else the address's when it has
     * an extension, else WebView's guess. Not `URLUtil.guessFileName` first: it swaps a name's
     * extension for `.bin` when the server says `application/octet-stream` (`movie.mkv` →
     * `movie.bin`).
     */
    private fun fileName(url: String, disposition: String?, mime: String?): String {
        dispositionName(disposition)?.let { return it }
        Uri.parse(url).lastPathSegment
            ?.takeIf { url.startsWith("http") && Regex("^.+\\.[A-Za-z0-9]{1,8}$").matches(it) }
            ?.let { return it }
        return URLUtil.guessFileName(url, disposition, mime)
    }

    /** The name in a Content-Disposition value: `filename*` (RFC 8187) first, then `filename`. */
    private fun dispositionName(value: String?): String? {
        if (value.isNullOrBlank()) return null
        val star = Regex("filename\\*\\s*=\\s*([^']*)'[^']*'([^;]+)", RegexOption.IGNORE_CASE).find(value)
        val named = star?.let {
            try {
                java.net.URLDecoder.decode(it.groupValues[2].trim().replace("+", "%2B"), it.groupValues[1].ifBlank { "UTF-8" })
            } catch (e: Exception) {
                null
            }
        } ?: Regex("filename\\s*=\\s*(\"([^\"]*)\"|[^;]+)", RegexOption.IGNORE_CASE).find(value)?.let {
            it.groupValues[2].ifEmpty { it.groupValues[1] }.trim()
        }
        return named?.substringAfterLast('/')?.substringAfterLast('\\')?.trim()?.takeIf { it.isNotEmpty() && it != "." && it != ".." }
    }

    /** A file Options' rules leave alone, downloaded by Android into Download/, as the WebView would. */
    private fun system(a: Activity, url: String, name: String, mime: String?, cookies: String?, agent: String?, page: String) {
        try {
            val request = DownloadManager.Request(Uri.parse(url))
                .setNotificationVisibility(DownloadManager.Request.VISIBILITY_VISIBLE_NOTIFY_COMPLETED)
                .setDestinationInExternalPublicDir(Environment.DIRECTORY_DOWNLOADS, name)
            mime?.let { request.setMimeType(it) }
            cookies?.let { request.addRequestHeader("Cookie", it) }
            agent?.let { request.addRequestHeader("User-Agent", it) }
            if (page.startsWith("http")) request.addRequestHeader("Referer", page)
            a.getSystemService(DownloadManager::class.java).enqueue(request)
            say("system", name)
        } catch (e: Exception) {
            Log.w("mdm", "browser: the system's download", e)
        }
    }

    /** A long press on a link (or a linked picture): Download with MDM, Copy link, Open. */
    private fun longPress(view: WebView): Boolean {
        val hit = view.hitTestResult
        return when (hit.type) {
            WebView.HitTestResult.SRC_ANCHOR_TYPE -> {
                hit.extra?.let { linkMenu(view, it) }
                true
            }
            WebView.HitTestResult.SRC_IMAGE_ANCHOR_TYPE -> {
                // The link around the picture, which the WebView gives in a message.
                val answer = Handler(Looper.getMainLooper()) { m: Message ->
                    (m.data.getString("url") ?: hit.extra)?.let { linkMenu(view, it) }
                    true
                }.obtainMessage()
                view.requestFocusNodeHref(answer)
                true
            }
            WebView.HitTestResult.IMAGE_TYPE -> {
                hit.extra?.takeIf { it.startsWith("http") }?.let { linkMenu(view, it) }
                true
            }
            else -> false
        }
    }

    private fun linkMenu(view: WebView, link: String) {
        val a = activity.get() ?: return
        if (!(link.startsWith("http://") || link.startsWith("https://") || link.startsWith("magnet:"))) return
        val items = arrayOf(
            word("download"),
            word("copy"),
            word("open"),
        )
        AlertDialog.Builder(a)
            .setTitle(link)
            .setItems(items) { _, which ->
                when (which) {
                    0 -> if (link.startsWith("magnet:")) {
                        nativeLink(link)
                    } else {
                        download(link, view.settings.userAgentString, null, null, -1, explicit = true)
                    }
                    1 -> a.getSystemService(ClipboardManager::class.java)
                        ?.setPrimaryClip(ClipData.newPlainText(link, link))
                    2 -> if (link.startsWith("magnet:")) nativeLink(link) else view.loadUrl(link)
                }
            }
            .show()
    }

    /** One of the words the app gives in its language with [place] (`words`). */
    private fun word(key: String): String = placed.optJSONObject("words")?.optString(key).orEmpty()

    /** A short notice in the app's words (`{name}`: a file's name). */
    fun say(key: String, name: String = "") {
        val a = activity.get() ?: return
        val text = word(key).replace("{name}", name).ifBlank { return }
        Toast.makeText(a, text, Toast.LENGTH_LONG).show()
    }

    /** Private browsing is on (the bridge marks the video button's downloads so). */
    fun isPrivate() = private

    /** Every cookie and every site's data (Options → Browser's Clear, private browsing). */
    private fun clear() {
        CookieManager.getInstance().removeAllCookies(null)
        CookieManager.getInstance().flush()
        WebStorage.getInstance().deleteAllData()
        web?.apply {
            clearCache(true)
            clearHistory()
            clearFormData()
        }
    }

    /** The app went to the background: private browsing keeps nothing. */
    fun stopped() {
        if (private) clear()
    }

    @JvmStatic private external fun nativeDownload(json: String): String

    @JvmStatic private external fun nativeState(json: String)

    @JvmStatic private external fun nativeLink(url: String)
}
