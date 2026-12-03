package com.misterdownloadmanager.android

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.os.Bundle
import android.os.Message
import android.os.SystemClock
import android.util.Log
import android.view.View
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.SslErrorHandler
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.webkit.ProfileStore
import androidx.webkit.WebSettingsCompat
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

/** What a tab tells the screen showing it ([BrowserActivity]). */
interface TabScreen {
    fun tabChanged(tab: BrowserTab)
    fun openTab(url: String, private: Boolean, from: BrowserTab?): BrowserTab
    fun download(tab: BrowserTab, url: String, userAgent: String?, disposition: String?, mime: String?, length: Long)
    fun linkMenu(tab: BrowserTab, link: String?, image: String?)
    fun fullScreen(view: View?, done: WebChromeClient.CustomViewCallback?)
    fun pickFiles(callback: ValueCallback<Array<Uri>>, params: WebChromeClient.FileChooserParams): Boolean
    fun openOutside(url: String): Boolean
    fun closeTab(tab: BrowserTab)
}

/**
 * The open tabs, outliving the screen (its WebViews are given to the next screen when Android
 * makes the activity again, or MDM's own screen comes in front). At most [LIVE] tabs keep their
 * page loaded: the others keep their history and scroll (WebView's saved state) and load again
 * when chosen, so a phone with many tabs doesn't run out of memory.
 */
object BrowserTabs {
    const val LIVE = 4
    private val tabs = ArrayList<BrowserTab>()
    var current: BrowserTab? = null
        private set

    fun all(): List<BrowserTab> = tabs.toList()
    fun of(private: Boolean): List<BrowserTab> = tabs.filter { it.private == private }

    fun add(tab: BrowserTab, after: BrowserTab?) {
        val at = after?.let { tabs.indexOf(it) }?.takeIf { it >= 0 }
        if (at != null) tabs.add(at + 1, tab) else tabs.add(tab)
    }

    fun select(tab: BrowserTab?) {
        current = tab
        tab?.used = SystemClock.elapsedRealtime()
        // The tabs least recently seen beyond LIVE let their page go.
        val live = tabs.filter { it.web != null && it !== tab }.sortedByDescending { it.used }
        live.drop(LIVE - 1).forEach { it.sleep() }
    }

    fun remove(tab: BrowserTab) {
        val i = tabs.indexOf(tab)
        tabs.remove(tab)
        tab.destroy()
        if (tab.private && tabs.none { it.private }) Browser.clearPrivate()
        if (current === tab) {
            current = tabs.filter { it.private == tab.private }.getOrNull((i - 1).coerceAtLeast(0))
                ?: tabs.lastOrNull()
        }
    }

    fun removeAll(private: Boolean) {
        of(private).forEach { remove(it) }
    }

    /** The usual tabs' addresses and titles, for the next start (private ones never). */
    fun saved(): String {
        val a = org.json.JSONArray()
        for (t in tabs.filter { !it.private && it.url.isNotEmpty() }) {
            a.put(JSONObject().put("u", t.url).put("t", t.title).put("c", t === current))
        }
        return a.toString()
    }
}

/** One tab: its page (a WebView, while it is kept loaded), its counts and what it found. */
class BrowserTab(val private: Boolean, var url: String, var title: String = "") {
    var web: WebView? = null
        private set
    private var state: Bundle? = null
    var screen: TabScreen? = null
    var used = SystemClock.elapsedRealtime()
    var thumb: Bitmap? = null
    var progress = 100
    var loading = false
    var desktop = Browser.desktopDefault
    var error: String? = null
    var certError = false

    /** The page's address as the request threads read it. */
    @Volatile
    var page: String = url

    // The shield's figures for the page now shown.
    val requests = AtomicInteger()
    val blocked = AtomicInteger()
    val blockNanos = AtomicLong()
    val blockMax = AtomicLong()
    val checks = AtomicInteger()

    /** The page's videos (their addresses), and whether it has a player. */
    val media = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    @Volatile
    var player = false

    /**
     * A player was found in a frame of a site this edition offers no downloads from (YouTube
     * embedded in a page, in the Play edition): the page offers no video either.
     */
    @Volatile
    var refusedPlayer = false

    /** The tab's WebView, made (or made again, with its saved state) for `context`. */
    fun view(context: Context): WebView {
        web?.let {
            (it.context as? MutableContextWrapper)?.baseContext = context
            return it
        }
        val w = WebView(MutableContextWrapper(context))
        if (private && WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            try {
                ProfileStore.getInstance().getOrCreateProfile(Browser.PRIVATE_PROFILE)
                WebViewCompat.setProfile(w, Browser.PRIVATE_PROFILE)
            } catch (e: Throwable) {
                Log.w(Browser.TAG, "the private profile", e)
            }
        }
        setUp(w)
        web = w
        val saved = state
        state = null
        if (saved != null && w.restoreState(saved) != null) {
            // Its history and place came back; the page loads again.
        } else if (url.isNotEmpty()) {
            w.loadUrl(url)
        }
        return w
    }

    /** The page let go, its history and place kept (a tab not seen for a while). */
    fun sleep() {
        val w = web ?: return
        val b = Bundle()
        w.saveState(b)
        state = b
        (w.parent as? android.view.ViewGroup)?.removeView(w)
        w.destroy()
        web = null
    }

    fun destroy() {
        val w = web ?: return
        (w.parent as? android.view.ViewGroup)?.removeView(w)
        w.stopLoading()
        w.destroy()
        web = null
        thumb = null
    }

    /** The screen is going: the WebView stays, held by nothing of the old screen. */
    fun detach(app: Context) {
        val w = web ?: return
        (w.parent as? android.view.ViewGroup)?.removeView(w)
        (w.context as? MutableContextWrapper)?.baseContext = app
    }

    fun cookies(of: String): String? = try {
        if (private && WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            ProfileStore.getInstance().getProfile(Browser.PRIVATE_PROFILE)?.cookieManager?.getCookie(of)
        } else {
            CookieManager.getInstance().getCookie(of)
        }
    } catch (e: Throwable) {
        null
    }

    fun userAgent(): String = web?.settings?.userAgentString ?: ""

    private fun newPage(address: String) {
        page = address
        requests.set(0)
        blocked.set(0)
        blockNanos.set(0)
        blockMax.set(0)
        checks.set(0)
        media.clear()
        player = false
        refusedPlayer = false
        error = null
        certError = false
    }

    /** The blocker's figures for the page, in the log (the measure of its cost). */
    private fun logFigures() {
        val n = checks.get()
        if (n == 0) {
            if (requests.get() > 0) Log.i(Browser.TAG, "shield ${Browser.host(page)}: down, ${requests.get()} requests")
            return
        }
        Log.i(
            Browser.TAG,
            "shield ${Browser.host(page)}: ${blocked.get()} of ${requests.get()} requests blocked; " +
                "check ${blockNanos.get() / n / 1000} µs on average, ${blockMax.get() / 1000} µs at most ($n checks)",
        )
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun setUp(w: WebView) {
        val s = w.settings
        s.javaScriptEnabled = true
        s.domStorageEnabled = true
        s.mediaPlaybackRequiresUserGesture = true
        s.setSupportMultipleWindows(true)
        s.javaScriptCanOpenWindowsAutomatically = false
        s.builtInZoomControls = true
        s.displayZoomControls = false
        s.loadWithOverviewMode = true
        s.useWideViewPort = true
        s.allowFileAccess = false
        s.allowContentAccess = false
        s.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
        if (private) s.cacheMode = WebSettings.LOAD_NO_CACHE
        s.userAgentString = agent(WebSettings.getDefaultUserAgent(w.context), desktop)
        if (WebViewFeature.isFeatureSupported(WebViewFeature.ALGORITHMIC_DARKENING)) {
            WebSettingsCompat.setAlgorithmicDarkeningAllowed(s, true)
        }
        CookieManager.getInstance().setAcceptThirdPartyCookies(w, false)
        w.addJavascriptInterface(Shield(this), "MdmShield")
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            WebViewCompat.addDocumentStartJavaScript(w, COSMETIC_JS, setOf("*"))
            // In every frame: a site's player is often another site's frame (an embed).
            WebViewCompat.addDocumentStartJavaScript(w, PLAYER_JS, setOf("*"))
        }
        w.webViewClient = Client(this)
        w.webChromeClient = Chrome(this)
        w.setDownloadListener { address, ua, disposition, mime, length ->
            // A download never becomes the tab's page: its address may have taken the address
            // bar (onPageStarted), so the tab goes back to the page still shown (the WebView's
            // last committed one), which a later "More qualities" and the bar must use.
            val shown = w.url
            if (!shown.isNullOrEmpty() && shown != address && (url == address || page == address)) {
                url = shown
                page = shown
                loading = false
                screen?.tabChanged(this)
            }
            screen?.download(this, address, ua, disposition, mime, length)
        }
        w.setOnLongClickListener {
            val hit = w.hitTestResult
            when (hit.type) {
                WebView.HitTestResult.SRC_ANCHOR_TYPE -> { screen?.linkMenu(this, hit.extra, null); true }
                WebView.HitTestResult.IMAGE_TYPE -> { screen?.linkMenu(this, null, hit.extra); true }
                WebView.HitTestResult.SRC_IMAGE_ANCHOR_TYPE -> {
                    // The link's address is the anchor's, asked of the page.
                    val image = hit.extra
                    val answer = android.os.Handler(android.os.Looper.getMainLooper()) { m ->
                        screen?.linkMenu(this, m.data.getString("url"), image)
                        true
                    }
                    w.requestFocusNodeHref(answer.obtainMessage())
                    true
                }
                else -> false
            }
        }
    }

    fun useDesktop(on: Boolean) {
        desktop = on
        val w = web ?: return
        w.settings.userAgentString = agent(WebSettings.getDefaultUserAgent(w.context), on)
        w.reload()
    }

    /** The cosmetic filter's calls from the page (its document-start script). */
    private class Shield(private val tab: BrowserTab) {
        @JavascriptInterface
        fun cosmetic(url: String): String =
            if (Browser.blocking(Browser.host(tab.page))) BrowserNative.nativeCosmetic(url) else NONE

        @JavascriptInterface
        fun hidden(classes: String, ids: String, exceptions: String): String =
            if (Browser.blocking(Browser.host(tab.page))) BrowserNative.nativeHidden(classes, ids, exceptions) else ""

        /**
         * The page has a player, in its frame at `frame` (the page's own, or another site's
         * embedded in it); `sources` its videos' own addresses (space-parted: a `<video>`'s
         * src, its `<source>`s), which Video found offers as files. A video file the page
         * didn't fetch yet (no preload), or took from the cache, is never caught as a request.
         */
        @JavascriptInterface
        fun player(frame: String, sources: String) {
            if ((frame.startsWith("http://") || frame.startsWith("https://")) && BrowserNative.nativeRefused(frame) != null) {
                if (!tab.refusedPlayer) {
                    tab.refusedPlayer = true
                    tab.web?.post { tab.screen?.tabChanged(tab) }
                }
                return
            }
            var added = false
            for (a in sources.split(' ')) {
                val u = a.trim()
                if ((u.startsWith("http://") || u.startsWith("https://")) && tab.media.add(u)) added = true
            }
            if (!tab.player || added) {
                tab.player = true
                tab.web?.post { tab.screen?.tabChanged(tab) }
            }
        }
    }

    private class Client(private val tab: BrowserTab) : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val u = request.url
            return when (u.scheme?.lowercase()) {
                "http", "https", "about", "data", "blob", "javascript" -> false
                // Another app (intent:, mailto:, market:…) only for a link the person tapped: a
                // page sending the phone elsewhere by itself (a site's "open in our app") is
                // stopped, as browsers do.
                else -> if (request.hasGesture()) tab.screen?.openOutside(u.toString()) ?: true else true
            }
        }

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
            tab.newPage(url)
            tab.url = url
            tab.loading = true
            tab.screen?.tabChanged(tab)
        }

        /**
         * The address changed without a page load: a site's own navigation (`history.pushState`,
         * YouTube's and most video sites' way from a list to a video), for which WebView calls
         * neither onPageStarted nor onPageFinished. The tab takes the new address (the bar,
         * Download video's page, a download's referrer), and what the last one found is let go
         * and looked for again. A change of the fragment alone (#t=30) is the same page.
         */
        override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
            if (url == tab.url) return
            val samePage = url.substringBefore('#') == tab.url.substringBefore('#')
            tab.url = url
            tab.page = url
            if (tab.loading || samePage) {
                tab.screen?.tabChanged(tab)
                return
            }
            tab.media.clear()
            tab.player = false
            tab.refusedPlayer = false
            if (!tab.private && tab.error == null) Browser.History.add(url, view.title ?: tab.title)
            view.evaluateJavascript(LOOK_JS, null)
            tab.screen?.tabChanged(tab)
        }

        override fun onPageFinished(view: WebView, url: String) {
            tab.loading = false
            tab.url = url
            view.title?.let { if (it.isNotBlank()) tab.title = it }
            if (!tab.private && tab.error == null) Browser.History.add(url, tab.title)
            // Where the document-start script didn't run (no such WebView feature, or a page
            // that came from the back-forward cache), the cosmetic filter runs now; it runs once
            // per document either way.
            view.evaluateJavascript(COSMETIC_JS, null)
            view.evaluateJavascript(PLAYER_JS, null)
            // Once more now the tab's finds were reset for this page (onPageStarted reached the
            // tab after the page's start script may already have told it of a video).
            view.evaluateJavascript(LOOK_JS, null)
            tab.logFigures()
            tab.screen?.tabChanged(tab)
        }

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            val address = request.url.toString()
            if (request.isForMainFrame) return null
            tab.requests.incrementAndGet()
            val accept = request.requestHeaders["Accept"] ?: request.requestHeaders["accept"] ?: ""
            if (isMedia(address, accept) && tab.media.add(address)) {
                view.post { tab.screen?.tabChanged(tab) }
            }
            val page = tab.page
            if (!Browser.blocking(Browser.host(page))) return null
            val t0 = System.nanoTime()
            val block = BrowserNative.nativeBlock(address, page, accept, 0) == 1
            val dt = System.nanoTime() - t0
            tab.blockNanos.addAndGet(dt)
            tab.checks.incrementAndGet()
            tab.blockMax.accumulateAndGet(dt) { a, b -> maxOf(a, b) }
            if (!block) return null
            if (tab.blocked.incrementAndGet() % 4 == 1) view.post { tab.screen?.tabChanged(tab) }
            return WebResourceResponse("text/plain", "utf-8", ByteArrayInputStream(ByteArray(0)))
        }

        @SuppressLint("WebViewClientOnReceivedSslError")
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) {
            // Never past a certificate error.
            handler.cancel()
            tab.certError = true
            tab.error = Browser.tr("This site's certificate isn't valid. The page wasn't loaded.")
            tab.screen?.tabChanged(tab)
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame) return
            tab.error = Browser.tr("This page couldn't be loaded: {error}", "error" to error.description)
            tab.screen?.tabChanged(tab)
        }

        override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail): Boolean {
            // The page's process ended (killed for memory, or crashed): the tab loads it again
            // when shown, and the app goes on.
            Log.w(Browser.TAG, "a tab's page process ended (crashed: ${detail.didCrash()})")
            tab.destroy()
            tab.screen?.tabChanged(tab)
            return true
        }
    }

    private class Chrome(private val tab: BrowserTab) : WebChromeClient() {
        override fun onProgressChanged(view: WebView, newProgress: Int) {
            tab.progress = newProgress
            tab.screen?.tabChanged(tab)
        }

        override fun onReceivedTitle(view: WebView, title: String?) {
            if (!title.isNullOrBlank()) tab.title = title
            // A site's own navigation's title comes after its address (doUpdateVisitedHistory):
            // its history entry takes it. A page's load adds its own once it finishes.
            if (!title.isNullOrBlank() && !tab.loading && !tab.private && tab.error == null) Browser.History.add(tab.url, title)
            tab.screen?.tabChanged(tab)
        }

        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean {
            // Only a link the person tapped opens a tab (never a page's own pop-up).
            if (!isUserGesture) return false
            val screen = tab.screen ?: return false
            val opened = screen.openTab("", tab.private, tab)
            val transport = resultMsg.obj as? WebView.WebViewTransport ?: return false
            transport.webView = opened.view(view.context.let { (it as? MutableContextWrapper)?.baseContext ?: it })
            resultMsg.sendToTarget()
            return true
        }

        override fun onCloseWindow(window: WebView) {
            tab.screen?.closeTab(tab)
        }

        override fun onShowCustomView(view: View, callback: CustomViewCallback) {
            tab.screen?.fullScreen(view, callback)
        }

        override fun onHideCustomView() {
            tab.screen?.fullScreen(null, null)
        }

        override fun onShowFileChooser(webView: WebView, filePathCallback: ValueCallback<Array<Uri>>, fileChooserParams: FileChooserParams): Boolean =
            tab.screen?.pickFiles(filePathCallback, fileChooserParams) ?: false

        override fun onGeolocationPermissionsShowPrompt(origin: String, callback: android.webkit.GeolocationPermissions.Callback) {
            // MDM asks for no location: a page gets none.
            callback.invoke(origin, false, false)
        }

        override fun onPermissionRequest(request: android.webkit.PermissionRequest) {
            // Nor the camera or the microphone.
            request.deny()
        }
    }

    companion object {
        const val NONE = """{"css":"","generic":false,"exceptions":[]}"""

        /** A video's or a stream's address (or a request asking for one). */
        fun isMedia(url: String, accept: String): Boolean {
            if (accept.startsWith("video/") || accept.startsWith("audio/")) return true
            val path = Uri.parse(url).path?.lowercase() ?: return false
            return path.endsWith(".mp4") || path.endsWith(".webm") || path.endsWith(".m3u8") ||
                path.endsWith(".mpd") || path.endsWith(".mov") || path.endsWith(".m4v") || path.endsWith(".mkv")
        }

        /**
         * WebView's user agent as a browser's: without the "wv" and "Version/4.0" that make
         * sites treat it as an app's view; or the computer's (Desktop site).
         */
        fun agent(default: String, desktop: Boolean): String {
            val mobile = default.replace("; wv)", ")").replace(Regex(" Version/\\d+(\\.\\d+)*"), "")
            if (!desktop) return mobile
            val chrome = Regex("Chrome/[\\d.]+").find(mobile)?.value ?: "Chrome/130.0.0.0"
            return "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) $chrome Safari/537.36"
        }

        /** A video file's name as its address gives it ("clip.mp4"), for Video found's rows. */
        fun fileName(url: String): String = URLUtil.guessFileName(url, null, null)

        /**
         * The cosmetic filter, at each document's start: the page's own hiding rules as a style
         * sheet, then the generic ones for the classes and ids it has, asked again as it grows.
         */
        val COSMETIC_JS = """
            (function(){
              if (window.__mdmShield || !window.MdmShield) return; window.__mdmShield = 1;
              var r; try { r = JSON.parse(MdmShield.cosmetic(location.href)); } catch (e) { return; }
              function add(css) { if (!css) return; var s = document.createElement('style'); s.textContent = css;
                (document.head || document.documentElement).appendChild(s); }
              add(r.css);
              if (!r.generic) return;
              var seenC = {}, seenI = {}, ex = (r.exceptions || []).join('\n'), t = null;
              function scan() { t = null; var c = [], i = [], all = document.querySelectorAll('[class],[id]');
                for (var k = 0; k < all.length; k++) { var e = all[k];
                  if (e.id && !seenI[e.id]) { seenI[e.id] = 1; i.push(e.id); }
                  var cl = e.classList; if (cl) for (var j = 0; j < cl.length; j++) { var n = cl[j]; if (!seenC[n]) { seenC[n] = 1; c.push(n); } } }
                if (c.length || i.length) add(MdmShield.hidden(c.join('\n'), i.join('\n'), ex)); }
              function later() { if (!t) t = setTimeout(scan, 300); }
              function go() { scan(); new MutationObserver(later).observe(document.documentElement,
                { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'] }); }
              if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', go); else go();
            })();
        """.trimIndent()

        /**
         * Whether the page plays a video (a player MDM's video window can look up), in each
         * frame from its start: its videos as they come (made after a tap, a site's own
         * navigation), and any that starts to play. A video too small to watch (an advert's
         * hidden one) counts only once it plays. The tab hears each change; [LOOK_JS] asks again.
         */
        val PLAYER_JS = """
            (function(){ if (window.__mdmPlayer || !window.MdmShield) return; window.__mdmPlayer = 1;
              var last = null, t = null;
              function watched(v) { if (!v.paused) return true; var r = v.getBoundingClientRect();
                return r.width >= 160 && r.height >= 90; }
              function look(again) { t = null;
                var vs = document.querySelectorAll('video'), a = [], any = false;
                for (var i = 0; i < vs.length; i++) { var v = vs[i]; if (!watched(v)) continue; any = true;
                  a.push(v.currentSrc || '', v.src || '');
                  var ss = v.querySelectorAll('source'); for (var j = 0; j < ss.length; j++) a.push(ss[j].src || ''); }
                if (!any) return;
                var s = a.join(' ');
                if (again || s !== last) { last = s; MdmShield.player(location.href, s); } }
              function later() { if (!t) t = setTimeout(look, 500); }
              window.__mdmPlayerLook = function(){ look(true); };
              ['play', 'loadedmetadata'].forEach(function(e){
                document.addEventListener(e, function(){ look(true); }, true); });
              function go() { look(false); setTimeout(look, 2000);
                new MutationObserver(later).observe(document.documentElement, { childList: true, subtree: true }); }
              if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', go); else go();
            })();
        """.trimIndent()

        /** The tab's page looked at again (its address changed without a load). */
        const val LOOK_JS = "window.__mdmPlayerLook && window.__mdmPlayerLook()"
    }
}
