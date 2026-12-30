package com.clazepl.musehub

import android.app.Activity
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.Uri
import android.net.http.SslError
import android.os.Build
import android.os.Message
import android.os.PersistableBundle
import android.os.SystemClock
import android.provider.Settings
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.webkit.ClientCertRequest
import android.webkit.HttpAuthHandler
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.Locale
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

internal object AccountSessionLanguage {
    private const val PREFS_NAME = "musehub_ui_prefs"
    private const val PREF_ENGLISH_KEY = "ui_english"

    @Volatile
    var english = !Locale.getDefault().language.equals("zh", ignoreCase = true)

    fun init(context: Context) {
        val prefs = context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        english = if (prefs.contains(PREF_ENGLISH_KEY)) {
            prefs.getBoolean(PREF_ENGLISH_KEY, english)
        } else {
            !Locale.getDefault().language.equals("zh", ignoreCase = true)
        }
    }

    fun setEnglish(context: Context, value: Boolean) {
        english = value
        context.applicationContext
            .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putBoolean(PREF_ENGLISH_KEY, value)
            .apply()
    }

    fun text(chinese: String, english: String): String = if (this.english) english else chinese

    fun localizeTitle(raw: String): String {
        if (!this.english) return raw
        return raw
            .replace("已登录账号", "Akun terhubung")
    }
}

@InvokeArg
class UiLanguageArgs {
    var english: Boolean = false
}

@InvokeArg
class UiThemeArgs {
    var dark: Boolean = false
}

@InvokeArg
class AppLockedArgs {
    var locked: Boolean = false
}

@InvokeArg
class SubscribeEventsArgs {
    lateinit var channel: Channel
}

@InvokeArg
class OpenSessionArgs {
    var providerId: String = ""
    var providerName: String = ""
    var uuid: String = ""
    var alias: String = ""
    var autoAlias: Boolean = false
    var entryUrl: String = ""
    var allowedHosts: Array<String> = emptyArray()
    var timezone: String? = null
    var timezoneInitScript: String? = null
    var switchSeq: Long = 0L
    var viewInstanceId: Long = 0L
    var isColdStart: Boolean = false
}

@InvokeArg
class EvalJsArgs {
    var switchSeq: Long = 0L
    var script: String = ""
}

@InvokeArg
class UpdateTitleArgs {
    var switchSeq: Long = 0L
    var title: String = ""
}

@InvokeArg
class CloseSessionArgs {
    var switchSeq: Long = 0L
}

@InvokeArg
class SaveDownloadArgs {
    var source: String = ""
    var filename: String = ""
    var mimeType: String = ""
}

@InvokeArg
class DeleteProfileArgs {
    var uuid: String = ""
}

@InvokeArg
class CopyProfileCookieArgs {
    var uuid: String = ""
    var url: String = ""
    var text: String? = null
}

@InvokeArg
class MobileCookieSpecArg {
    var name: String = ""
    var value: String = ""
    var domain: String = ""
    var path: String = "/"
    var secure: Boolean = true
    var httpOnly: Boolean = false
    var sameSite: String? = null
    var maxAgeSecs: Long? = null
}

@InvokeArg
class ImportProfileCookiesArgs {
    var uuid: String = ""
    var url: String = ""
    var cookies: Array<String> = emptyArray()
    var cookieSpecs: Array<MobileCookieSpecArg> = emptyArray()
    var clearHosts: Array<String> = emptyArray()
}

@InvokeArg
class ExportProfileCookiesArgs {
    var uuid: String = ""
    var allowedHosts: Array<String> = emptyArray()
    var urls: Array<String> = emptyArray()
}

@InvokeArg
class OpenExternalUrlArgs {
    var url: String = ""
}

@InvokeArg
class FetchTextArgs {
    var url: String = ""
    var userAgent: String = ""
    var accept: String? = null
}

@InvokeArg
class HttpRequestArgs {
    var method: String = "GET"
    var url: String = ""
    var headers: Map<String, String>? = null
    var body: String? = null
}


internal object ExternalBrowserLauncher {
    private val INTERNAL_HOSTS = setOf(
        "tauri.localhost",
        "hotdist.localhost",
        "musespace.localhost",
        "ipc.localhost",
        "localhost",
        "127.0.0.1",
        "[::1]",
    )

    fun isExternalHttpUrl(rawUrl: String): Boolean {
        val uri = runCatching { Uri.parse(rawUrl.trim()) }.getOrNull() ?: return false
        val scheme = uri.scheme?.lowercase() ?: return false
        if (scheme != "http" && scheme != "https") return false
        if (!uri.userInfo.isNullOrEmpty()) return false
        val host = uri.host?.lowercase()?.trimEnd('.') ?: return false
        return host !in INTERNAL_HOSTS
    }

    fun open(context: Context, rawUrl: String): Result<Unit> {
        val cleaned = rawUrl.trim()
        val uri = runCatching { Uri.parse(cleaned) }.getOrNull()
            ?: return Result.failure(IllegalArgumentException(AccountSessionLanguage.text("URL eksternal tidak valid", "URL eksternal tidak valid")))
        val scheme = uri.scheme?.lowercase() ?: ""
        if (scheme != "http" && scheme != "https") {
            return Result.failure(IllegalArgumentException(AccountSessionLanguage.text("Hanya URL eksternal http/https yang diizinkan", "Hanya URL eksternal http/https yang diizinkan")))
        }
        if (!uri.userInfo.isNullOrEmpty()) {
            return Result.failure(IllegalArgumentException(AccountSessionLanguage.text("URL tidak boleh berisi info pengguna", "URL tidak boleh berisi info pengguna")))
        }
        val needNewTask = context !is Activity
        val attempts = listOf(
            Intent(Intent.ACTION_VIEW, uri).apply {
                addCategory(Intent.CATEGORY_BROWSABLE)
                if (needNewTask) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
            Intent(Intent.ACTION_VIEW, uri).apply {
                if (needNewTask) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
            Intent.createChooser(Intent(Intent.ACTION_VIEW, uri), null).apply {
                if (needNewTask) addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            },
        )
        var lastError: Throwable? = null
        for (intent in attempts) {
            try {
                context.startActivity(intent)
                return Result.success(Unit)
            } catch (t: Throwable) {
                lastError = t
            }
        }
        return Result.failure(
            lastError ?: IllegalStateException(
                AccountSessionLanguage.text("Gagal membuka URL di browser sistem", "Gagal membuka URL di browser sistem")
            )
        )
    }
}

@TauriPlugin
class AccountSessionPlugin(private val activity: Activity) : Plugin(activity) {
    init {
        AccountSessionLanguage.init(activity)
    }

    @Volatile
    private var lastDownloadedUrl: String? = null

    @Volatile
    private var lastDownloadedPath: String? = null

    @Volatile
    private var lastBackPressMs: Long = 0L

    @Volatile
    private var backCallbackInstalled: Boolean = false

    @Volatile
    private var lastImeVisible: Boolean? = null


    private class CrashSafeWebViewClient(
        private val delegate: WebViewClient,
        private val hostActivity: Activity,
    ) : WebViewClient() {
        override fun shouldInterceptRequest(
            view: WebView,
            request: WebResourceRequest,
        ): WebResourceResponse? = delegate.shouldInterceptRequest(view, request)

        @Suppress("DEPRECATION")
        override fun shouldInterceptRequest(
            view: WebView,
            url: String,
        ): WebResourceResponse? = delegate.shouldInterceptRequest(view, url)

        override fun shouldOverrideUrlLoading(
            view: WebView,
            request: WebResourceRequest,
        ): Boolean {
            val url = request.url?.toString().orEmpty()
            if (request.isForMainFrame && ExternalBrowserLauncher.isExternalHttpUrl(url)) {
                ExternalBrowserLauncher.open(hostActivity, url).onFailure { t ->
                    Toast.makeText(
                        hostActivity,
                        t.message ?: AccountSessionLanguage.text("Gagal membuka URL di browser sistem", "Gagal membuka URL di browser sistem"),
                        Toast.LENGTH_SHORT,
                    ).show()
                }
                return true
            }
            return delegate.shouldOverrideUrlLoading(view, request)
        }

        @Suppress("DEPRECATION")
        override fun shouldOverrideUrlLoading(
            view: WebView,
            url: String,
        ): Boolean {
            if (ExternalBrowserLauncher.isExternalHttpUrl(url)) {
                ExternalBrowserLauncher.open(hostActivity, url).onFailure { t ->
                    Toast.makeText(
                        hostActivity,
                        t.message ?: AccountSessionLanguage.text("Gagal membuka URL di browser sistem", "Gagal membuka URL di browser sistem"),
                        Toast.LENGTH_SHORT,
                    ).show()
                }
                return true
            }
            return delegate.shouldOverrideUrlLoading(view, url)
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
            delegate.onPageStarted(view, url, favicon)
        }

        override fun onPageFinished(view: WebView, url: String?) {
            delegate.onPageFinished(view, url)
        }

        override fun onPageCommitVisible(view: WebView, url: String?) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                delegate.onPageCommitVisible(view, url)
            }
        }

        override fun onLoadResource(view: WebView, url: String?) {
            delegate.onLoadResource(view, url)
        }

        override fun onReceivedError(
            view: WebView,
            request: WebResourceRequest,
            error: WebResourceError,
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                delegate.onReceivedError(view, request, error)
            }
        }

        @Suppress("DEPRECATION")
        override fun onReceivedError(
            view: WebView,
            errorCode: Int,
            description: String?,
            failingUrl: String?,
        ) {
            delegate.onReceivedError(view, errorCode, description, failingUrl)
        }

        override fun onReceivedHttpError(
            view: WebView,
            request: WebResourceRequest,
            errorResponse: WebResourceResponse,
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                delegate.onReceivedHttpError(view, request, errorResponse)
            }
        }

        override fun onReceivedSslError(
            view: WebView,
            handler: SslErrorHandler,
            error: SslError,
        ) {
            delegate.onReceivedSslError(view, handler, error)
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) {
            delegate.doUpdateVisitedHistory(view, url, isReload)
        }

        override fun onFormResubmission(view: WebView, dontResend: Message, resend: Message) {
            delegate.onFormResubmission(view, dontResend, resend)
        }

        override fun onReceivedHttpAuthRequest(
            view: WebView,
            handler: HttpAuthHandler,
            host: String,
            realm: String,
        ) {
            delegate.onReceivedHttpAuthRequest(view, handler, host, realm)
        }

        override fun onReceivedClientCertRequest(view: WebView, request: ClientCertRequest) {
            delegate.onReceivedClientCertRequest(view, request)
        }

        override fun onScaleChanged(view: WebView, oldScale: Float, newScale: Float) {
            delegate.onScaleChanged(view, oldScale, newScale)
        }

        override fun onUnhandledKeyEvent(view: WebView, event: KeyEvent) {
            delegate.onUnhandledKeyEvent(view, event)
        }

        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            runCatching { RecentAccountPages.discardAll() }
            if (!hostActivity.isFinishing && !hostActivity.isDestroyed) {
                hostActivity.runOnUiThread {
                    if (!hostActivity.isFinishing && !hostActivity.isDestroyed) {
                        runCatching { hostActivity.recreate() }
                    }
                }
            }
            return true
        }
    }

    override fun load(webView: WebView) {
        if (backCallbackInstalled) return
        val compActivity = activity as? ComponentActivity ?: return
        backCallbackInstalled = true
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed) return@runOnUiThread
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                runCatching {
                    webView.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
                }
            }
            runCatching {
                val existing = WebViewCompat.getWebViewClient(webView)
                if (existing !is CrashSafeWebViewClient) {
                    webView.webViewClient = CrashSafeWebViewClient(existing, activity)
                }
            }
            runCatching {
                activity.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
                val contentView = activity.window?.decorView?.findViewById<View>(android.R.id.content)
                if (contentView != null) {
                    ViewCompat.setOnApplyWindowInsetsListener(contentView) { v, insets ->
                        val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
                        val imeVisible = insets.isVisible(WindowInsetsCompat.Type.ime()) && ime.bottom > 0
                        // Tahap 5: edge-to-edge, jadi inset sistem dipadatkan
                        // native di sini (status bar atas, navigasi bawah);
                        // CSS env(safe-area-*) di WebView Android tidak andal.
                        val sys = insets.getInsets(
                            WindowInsetsCompat.Type.systemBars() or
                                WindowInsetsCompat.Type.displayCutout()
                        )
                        val padBottom = maxOf(if (imeVisible) ime.bottom else 0, sys.bottom)
                        if (v.paddingLeft != sys.left || v.paddingTop != sys.top ||
                            v.paddingRight != sys.right || v.paddingBottom != padBottom
                        ) {
                            v.setPadding(sys.left, sys.top, sys.right, padBottom)
                        }
                        if (lastImeVisible != imeVisible) {
                            lastImeVisible = imeVisible
                            val jsFlag = if (imeVisible) "true" else "false"
                            webView.post {
                                webView.evaluateJavascript(
                                    "window.__musehubSetNativeKbOpen&&window.__musehubSetNativeKbOpen($jsFlag);",
                                    null,
                                )
                            }
                        }
                        // Inset sistem sudah jadi padding native di atas;
                        // kosongkan ke WebView agar tidak dobel.
                        WindowInsetsCompat.Builder(insets)
                            .setInsets(
                                WindowInsetsCompat.Type.ime(),
                                if (imeVisible) Insets.NONE else ime,
                            )
                            .setInsets(WindowInsetsCompat.Type.systemBars(), Insets.NONE)
                            .setInsets(WindowInsetsCompat.Type.navigationBars(), Insets.NONE)
                            .setInsets(WindowInsetsCompat.Type.statusBars(), Insets.NONE)
                            .setInsets(WindowInsetsCompat.Type.displayCutout(), Insets.NONE)
                            .build()
                    }
                    ViewCompat.requestApplyInsets(contentView)
                }
            }
            runCatching {
                compActivity.onBackPressedDispatcher.addCallback(
                    compActivity,
                    object : OnBackPressedCallback(true) {
                        override fun handleOnBackPressed() {
                            runCatching {
                                webView.evaluateJavascript(
                                    "(function(){ try { return typeof window.__musehubHandleAndroidBack === 'function' ? Boolean(window.__musehubHandleAndroidBack()) : false; } catch (_) { return false; } })()"
                                ) { result ->
                                    if (result != "true") {
                                        val now = SystemClock.elapsedRealtime()
                                        if (lastBackPressMs > 0L && now - lastBackPressMs <= 2000L) {
                                            lastBackPressMs = 0L
                                            activity.moveTaskToBack(true)
                                        } else {
                                            lastBackPressMs = now
                                            Toast.makeText(
                                                activity,
                                                AccountSessionLanguage.text("Tekan kembali sekali lagi untuk keluar", "Tekan kembali sekali lagi untuk keluar"),
                                                Toast.LENGTH_SHORT
                                            ).show()
                                        }
                                    }
                                }
                            }
                        }
                    }
                )
            }
        }
    }

    @Command
    fun setUiLanguage(invoke: Invoke) {
        AccountSessionLanguage.setEnglish(activity, invoke.parseArgs(UiLanguageArgs::class.java).english)
        invoke.resolve(JSObject())
    }

    @Command
    fun setUiTheme(invoke: Invoke) {
        val dark = invoke.parseArgs(UiThemeArgs::class.java).dark
        activity.applicationContext
            .getSharedPreferences("musehub_ui_prefs", Context.MODE_PRIVATE)
            .edit()
            .putBoolean("effective_dark", dark)
            .apply()
        activity.runOnUiThread {
            runCatching {
                val window = activity.window ?: return@runCatching
                val bgColor = if (dark) Color.parseColor("#0F141F") else Color.parseColor("#F5F7FB")
                window.decorView.setBackgroundColor(bgColor)
                window.statusBarColor = Color.TRANSPARENT
                window.navigationBarColor = Color.TRANSPARENT
                WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !dark
                    isAppearanceLightNavigationBars = !dark
                }
            }
        }
        invoke.resolve(JSObject())
    }

    // Cermin status kunci aplikasi dari Rust (sumber kebenaran tetap
    // AppLock di Rust; Kotlin tidak bisa membaca AtomicBool-nya).
    // Kontrak: Rust wajib memanggil setAppLocked pada setiap perubahan
    // (lock/unlock/disable/set-pin) dan sekali saat boot dengan nilai
    // get_lock_state. AccountWebActivity membaca prefs ini di
    // onCreate/onResume dan menutup diri bila terkunci.
    @Command
    fun setAppLocked(invoke: Invoke) {
        val locked = invoke.parseArgs(AppLockedArgs::class.java).locked
        // commit(), bukan apply(): nilai harus tahan proses mati agar
        // activity akun dari recents tidak tampil sebelum sinkron ulang.
        activity.applicationContext
            .getSharedPreferences("musehub_ui_prefs", Context.MODE_PRIVATE)
            .edit()
            .putBoolean("app_locked", locked)
            .commit()
        if (locked) {
            activity.runOnUiThread {
                val spec = AccountSessionCoordinator.currentActiveSpec()
                if (spec != null) {
                    AccountSessionCoordinator.currentActivityIfMatching(spec.switchSeq)
                        ?.finishIfAppLocked()
                }
            }
        }
        invoke.resolve(JSObject())
    }

    // Tahap 3: kunci data database (dibungkus Android Keystore) hanya
    // untuk proses Rust aplikasi sendiri, tidak diekspos ke webview.
    @Command
    fun getDataKey(invoke: Invoke) {
        try {
            val ret = JSObject().apply {
                put("dataKey", SecureKeyStore.dataKeyBase64(activity))
            }
            invoke.resolve(ret)
        } catch (t: Throwable) {
            invoke.reject("MH-KEY-01")
        }
    }

    @Command
    fun biometricStatus(invoke: Invoke) {
        val ret = JSObject().apply {
            put("status", SecureKeyStore.biometricStatus(activity))
        }
        invoke.resolve(ret)
    }

    @Command
    fun authenticateBiometric(invoke: Invoke) {
        activity.runOnUiThread {
            SecureKeyStore.authenticateBiometric(activity) { result ->
                val ret = JSObject().apply { put("result", result) }
                invoke.resolve(ret)
            }
        }
    }

    @Command
    fun subscribeEvents(invoke: Invoke) {
        val args = invoke.parseArgs(SubscribeEventsArgs::class.java)
        AccountSessionCoordinator.setEventChannel(activity.applicationContext, args.channel)
        invoke.resolve(JSObject())
    }

    @Command
    fun checkCapabilities(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val hasMultiProfile = runCatching {
                    WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)
                }.getOrDefault(false)
                val profiles = JSArray()
                var loadedFromProfileStore = false
                if (hasMultiProfile) {
                    loadedFromProfileStore = runCatching {
                        for (name in ProfileStore.getInstance().allProfileNames) {
                            profiles.put(name)
                        }
                        true
                    }.getOrDefault(false)
                }
                if (!loadedFromProfileStore) {
                    for (name in SecureCookieVault.allProfileNames(activity)) {
                        profiles.put(name)
                    }
                }
                val ret = JSObject().apply {
                    put("multiProfileSupported", true)
                    put("profileNames", profiles)
                }
                invoke.resolve(ret)
            } catch (t: Throwable) {
                invoke.reject(t.message ?: AccountSessionLanguage.text("Gagal memeriksa kemampuan WebView Android", "Gagal memeriksa kemampuan WebView Android"))
            }
        }
    }

    @Command
    fun openAccountSession(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(OpenSessionArgs::class.java)
            activity.runOnUiThread {
                try {
                    // Pertahanan kedua di sisi Kotlin; gerbang utama tetap
                    // ensure_unlocked di Rust sebelum perintah ini dikirim.
                    val appLocked = activity.applicationContext
                        .getSharedPreferences("musehub_ui_prefs", Context.MODE_PRIVATE)
                        .getBoolean("app_locked", false)
                    if (appLocked) {
                        invoke.reject(AccountSessionLanguage.text("Aplikasi terkunci", "Aplikasi terkunci"))
                        return@runOnUiThread
                    }
                    val hasMultiProfile = WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)
                    if (hasMultiProfile) {
                        if (args.isColdStart) {
                            val allNames = ProfileStore.getInstance().allProfileNames
                            if (!allNames.contains(args.uuid)) {
                                invoke.reject(AccountSessionLanguage.text("Profil akun tidak ada", "Profil akun tidak ada"))
                                return@runOnUiThread
                            }
                        }
                    } else {
                        if (args.isColdStart && !SecureCookieVault.allProfileNames(activity).contains(args.uuid)) {
                            invoke.reject(AccountSessionLanguage.text("Profil akun tidak ada", "Profil akun tidak ada"))
                            return@runOnUiThread
                        }
                        SecureCookieVault.ensureProfile(activity, args.uuid)
                    }

                    val spec = AndroidAccountSessionSpec(
                        providerId = args.providerId,
                        providerName = args.providerName,
                        uuid = args.uuid,
                        alias = args.alias,
                        autoAlias = args.autoAlias,
                        entryUrl = args.entryUrl,
                        allowedHosts = args.allowedHosts.toList(),
                        timezone = args.timezone,
                        timezoneInitScript = args.timezoneInitScript,
                        switchSeq = args.switchSeq,
                        viewInstanceId = args.viewInstanceId,
                        isColdStart = args.isColdStart,
                    )

                    val existing = AccountSessionCoordinator.beginSession(spec)
                    if (!AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                        invoke.reject(AccountSessionLanguage.text("Permintaan ganti sesi kedaluwarsa", "Permintaan ganti sesi kedaluwarsa"))
                        return@runOnUiThread
                    }
                    if (existing != null && !existing.isFinishing && !existing.isDestroyed) {
                        existing.bindSessionSpec(spec)
                    } else {
                        val intent = Intent(activity, AccountWebActivity::class.java).apply {
                            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                        }
                        activity.startActivity(intent)
                    }
                    invoke.resolve(JSObject())
                } catch (t: Throwable) {
                    val detail = t.message ?: t.javaClass.simpleName
                    invoke.reject(AccountSessionLanguage.text("Gagal membuka sesi akun: $detail", "Gagal membuka sesi akun: $detail"))
                }
            }
        } catch (t: Throwable) {
            val detail = t.message ?: t.javaClass.simpleName
            invoke.reject(AccountSessionLanguage.text("Gagal membuka sesi akun: $detail", "Gagal membuka sesi akun: $detail"))
        }
    }

    @Command
    fun updateAccountTitle(invoke: Invoke) {
        val args = invoke.parseArgs(UpdateTitleArgs::class.java)
        activity.runOnUiThread {
            AccountSessionCoordinator.markCommittedAndReveal(args.switchSeq, args.title)
            invoke.resolve(JSObject())
        }
    }

    @Command
    fun evalActiveWebviewJs(invoke: Invoke) {
        val args = invoke.parseArgs(EvalJsArgs::class.java)
        activity.runOnUiThread {
            AccountSessionCoordinator.currentActivityIfMatching(args.switchSeq)
                ?.evaluateMainWebViewJs(args.script)
            invoke.resolve(JSObject())
        }
    }

    @Command
    fun closeActiveSession(invoke: Invoke) {
        val args = invoke.parseArgs(CloseSessionArgs::class.java)
        activity.runOnUiThread {
            val previous = AccountSessionCoordinator.currentActiveSpec()
            val act = AccountSessionCoordinator.invalidateAndClose(args.switchSeq)
            act?.closeAndFinishFromManager(keepPage = previous != null && args.switchSeq > previous.switchSeq)
            invoke.resolve(JSObject())
        }
    }

    @Command
    fun deleteProfile(invoke: Invoke) {
        val args = invoke.parseArgs(DeleteProfileArgs::class.java)
        activity.runOnUiThread {
            try {
                if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
                    RecentAccountPages.discardProfile(args.uuid)
                    SecureCookieVault.deleteProfile(activity, args.uuid)
                    invoke.resolve(JSObject())
                    return@runOnUiThread
                }
                if (AccountSessionCoordinator.isUuidActive(args.uuid)) {
                    invoke.reject(AccountSessionLanguage.text("Tampilan profil tujuan masih aktif", "Tampilan profil tujuan masih aktif"))
                    return@runOnUiThread
                }
                RecentAccountPages.discardProfile(args.uuid)
                // Hapus juga data vault terenkripsi akun ini (bila pernah
                // memakai jalur fallback) tanpa menyentuh akun lain.
                SecureCookieVault.deleteProfile(activity, args.uuid)
                val store = ProfileStore.getInstance()
                if (store.allProfileNames.contains(args.uuid)) {
                    val deleted = store.deleteProfile(args.uuid)
                    if (!deleted) {
                        invoke.reject(AccountSessionLanguage.text("Profil sistem sedang dipakai; coba lagi setelah aplikasi dimulai ulang", "Profil sistem sedang dipakai; coba lagi setelah aplikasi dimulai ulang"))
                        return@runOnUiThread
                    }
                }
                invoke.resolve(JSObject())
            } catch (t: Throwable) {
                invoke.reject(t.message ?: AccountSessionLanguage.text("Gagal menghapus profil Android", "Gagal menghapus profil Android"))
            }
        }
    }


    @Command
    fun importProfileCookies(invoke: Invoke) {
        val args = invoke.parseArgs(ImportProfileCookiesArgs::class.java)
        activity.runOnUiThread {
            try {
                val pairs = ArrayList<Pair<String, String>>()
                if (args.cookieSpecs.isNotEmpty()) {
                    for (spec in args.cookieSpecs) {
                        val name = spec.name.trim()
                        if (name.isEmpty()) continue
                        val rawDom = spec.domain.trim().lowercase()
                        val bareHost = rawDom.trimStart('.')
                        val targetUrl = if (bareHost.isNotEmpty() && !bareHost.contains('/') && !bareHost.contains(' ')) {
                            "https://$bareHost/"
                        } else {
                            args.url
                        }
                        val path = spec.path.ifBlank { "/" }
                        val maxAge = (spec.maxAgeSecs ?: 604800L).coerceIn(60L, 365L * 86400L)
                        val sb = StringBuilder()
                        sb.append(name).append('=').append(spec.value)
                        if (!name.startsWith("__Host-") && rawDom.startsWith(".")) {
                            sb.append("; Domain=").append(rawDom)
                        }
                        sb.append("; Path=").append(path)
                        sb.append("; Max-Age=").append(maxAge)
                        if (spec.secure) sb.append("; Secure")
                        if (spec.httpOnly) sb.append("; HttpOnly")
                        when (spec.sameSite?.trim()?.lowercase()) {
                            "lax" -> sb.append("; SameSite=Lax")
                            "strict" -> sb.append("; SameSite=Strict")
                            "none", "no_restriction" -> sb.append("; SameSite=None")
                        }
                        pairs.add(Pair(targetUrl, sb.toString()))
                    }
                } else {
                    for (header in args.cookies) {
                        if (header.isNotBlank()) {
                            val targetUrl = resolveCookieTargetUrl(header, args.url)
                            pairs.add(Pair(targetUrl, header))
                        }
                    }
                }
                if (pairs.isEmpty()) {
                    invoke.reject(AccountSessionLanguage.text("Tidak ada cookie valid untuk profil Android. Periksa formatnya.", "Tidak ada cookie valid untuk profil Android. Periksa formatnya."))
                    return@runOnUiThread
                }
                RecentAccountPages.discardProfile(args.uuid)
                if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
                    SecureCookieVault.setCookies(activity, args.uuid, pairs, args.clearHosts.toList()) {
                        invoke.resolve(JSObject())
                    }
                    return@runOnUiThread
                }
                val cookieManager = ProfileStore.getInstance().getOrCreateProfile(args.uuid).cookieManager
                cookieManager.setAcceptCookie(true)
                val clearOps = ArrayList<Pair<String, String>>()
                for (rawHost in args.clearHosts) {
                    val host = rawHost.trim().trimStart('.').lowercase()
                    if (host.isEmpty() || host.contains('/') || host.contains(' ')) continue
                    val hostUrl = "https://$host/"
                    val existing = cookieManager.getCookie(hostUrl)
                    if (!existing.isNullOrBlank()) {
                        for (part in existing.split(';')) {
                            val eq = part.indexOf('=')
                            if (eq <= 0) continue
                            val cname = part.substring(0, eq).trim()
                            if (cname.isEmpty()) continue
                            clearOps.add(Pair(hostUrl, "$cname=; Path=/; Max-Age=0"))
                            if (!cname.startsWith("__Host-")) {
                                clearOps.add(Pair(hostUrl, "$cname=; Domain=.$host; Path=/; Max-Age=0"))
                            }
                        }
                    }
                }
                val writeNewPairs = {
                    val remaining = AtomicInteger(pairs.size)
                    for ((targetUrl, header) in pairs) {
                        cookieManager.setCookie(targetUrl, header) {
                            if (remaining.decrementAndGet() == 0) {
                                cookieManager.flush()
                                invoke.resolve(JSObject())
                            }
                        }
                    }
                }
                if (clearOps.isEmpty()) {
                    writeNewPairs()
                } else {
                    val clearRemaining = AtomicInteger(clearOps.size)
                    for ((clearUrl, clearHeader) in clearOps) {
                        cookieManager.setCookie(clearUrl, clearHeader) {
                            if (clearRemaining.decrementAndGet() == 0) {
                                writeNewPairs()
                            }
                        }
                    }
                }
            } catch (error: Throwable) {
                invoke.reject(AccountSessionLanguage.text("Gagal mengimpor cookie. Periksa formatnya lalu coba lagi.", "Gagal mengimpor cookie. Periksa formatnya lalu coba lagi."))
            }
        }
    }

    private fun resolveCookieTargetUrl(header: String, fallbackUrl: String): String {
        val parts = header.split(';')
        for (i in 1 until parts.size) {
            val kv = parts[i].trim()
            if (kv.startsWith("domain=", ignoreCase = true)) {
                val rawDomain = kv.substring(7).trim().trim('.', ' ', '"')
                if (rawDomain.isNotEmpty() && !rawDomain.contains('/') && !rawDomain.contains(' ')) {
                    return "https://$rawDomain/"
                }
            }
        }
        return fallbackUrl
    }

    @Command
    fun exportProfileCookies(invoke: Invoke) {
        val args = invoke.parseArgs(ExportProfileCookiesArgs::class.java)
        activity.runOnUiThread {
            try {
                if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
                    val ret = JSObject().apply {
                        put("cookies", SecureCookieVault.exportCookies(activity, args.uuid, args.urls.toList(), args.allowedHosts.toList()))
                    }
                    invoke.resolve(ret)
                    return@runOnUiThread
                }
                val profileStore = ProfileStore.getInstance()
                val cookieManager = profileStore.getProfile(args.uuid)?.cookieManager
                    ?: if (profileStore.allProfileNames.contains(args.uuid)) {
                        profileStore.getOrCreateProfile(args.uuid).cookieManager
                    } else {
                        null
                    }
                var arr = JSArray()
                val allowedSet = args.allowedHosts
                    .map { it.trim().trimStart('.').lowercase() }
                    .filter { it.isNotEmpty() }
                    .toSet()
                if (cookieManager != null) {
                    val seen = HashSet<String>()
                    val parentExported = HashMap<String, String>()
                    val orderedUrls = args.urls
                        .map { it.trim() }
                        .filter { it.isNotEmpty() }
                        .sortedBy { rawUrl ->
                            val h = try {
                                Uri.parse(rawUrl).host?.lowercase()?.trimStart('.') ?: ""
                            } catch (_: Throwable) {
                                ""
                            }
                            if (allowedSet.contains(h)) 0 else 1
                        }
                    for (u in orderedUrls) {
                        val host = try {
                            Uri.parse(u).host?.lowercase()?.trimStart('.') ?: ""
                        } catch (_: Throwable) {
                            ""
                        }
                        if (host.isEmpty()) continue
                        // Tegakkan allowedHosts di plugin sendiri (fail-closed).
                        if (allowedSet.none { host == it || host.endsWith(".$it") }) continue
                        val isRootAllowed = allowedSet.contains(host)
                        val parentRoot = if (!isRootAllowed) {
                            allowedSet.firstOrNull { root -> host.endsWith(".$root") }
                        } else {
                            null
                        }
                        val rawCookie = cookieManager.getCookie(u) ?: continue
                        for (pair in rawCookie.split(';')) {
                            val trimmed = pair.trim()
                            val eqIdx = trimmed.indexOf('=')
                            if (eqIdx <= 0) continue
                            val name = trimmed.substring(0, eqIdx).trim()
                            val value = trimmed.substring(eqIdx + 1).trim()
                            if (name.isEmpty()) continue
                            if (parentRoot != null && parentExported["$parentRoot|$name"] == value) {
                                continue
                            }
                            val dedupKey = "$host|$name"
                            if (!seen.add(dedupKey)) continue
                            if (isRootAllowed) {
                                parentExported["$host|$name"] = value
                            }
                            val exportedDomain = if (!name.startsWith("__Host-") && isRootAllowed) {
                                ".$host"
                            } else {
                                host
                            }
                            val item = JSObject().apply {
                                put("name", name)
                                put("value", value)
                                put("domain", exportedDomain)
                                put("path", "/")
                                put("secure", u.startsWith("https://", ignoreCase = true))
                                // CookieManager tidak mengekspos HttpOnly/expiry;
                                // jangan karang maxAge. httpOnly=false di sini
                                // berarti "tidak diketahui", bukan kepastian.
                                put("httpOnly", false)
                            }
                            arr.put(item)
                        }
                    }
                }
                if (arr.length() == 0) {
                    // Profil multi-profile kosong/tidak ada (mis. cookie
                    // hanya pernah diimpor ke vault, atau perangkat lama):
                    // kuota tetap harus bisa dibuka dari vault terenkripsi
                    // untuk uuid yang sama. Vault menegakkan allowedHosts
                    // sendiri; nilai cookie tidak dicatat ke log.
                    arr = SecureCookieVault.exportCookies(
                        activity,
                        args.uuid,
                        args.urls.toList(),
                        args.allowedHosts.toList(),
                    )
                }
                val ret = JSObject().apply {
                    put("cookies", arr)
                }
                invoke.resolve(ret)
            } catch (error: Throwable) {
                invoke.reject(AccountSessionLanguage.text("Gagal mengekspor cookie. Coba lagi nanti.", "Gagal mengekspor cookie. Coba lagi nanti."))
            }
        }
    }

    @Command
    fun openExternalUrl(invoke: Invoke) {
        val args = invoke.parseArgs(OpenExternalUrlArgs::class.java)
        activity.runOnUiThread {
            ExternalBrowserLauncher.open(activity, args.url)
                .onSuccess { invoke.resolve(JSObject()) }
                .onFailure { t ->
                    invoke.reject(t.message ?: AccountSessionLanguage.text("Gagal membuka URL di browser sistem", "Gagal membuka URL di browser sistem"))
                }
        }
    }

    @Command
    fun openAuthTab(invoke: Invoke) {
        val args = invoke.parseArgs(OpenExternalUrlArgs::class.java)
        activity.runOnUiThread {
            try {
                val uri = Uri.parse(args.url)
                val scheme = uri.scheme?.lowercase() ?: ""
                if (scheme != "http" && scheme != "https") {
                    invoke.reject(AccountSessionLanguage.text("Hanya URL otorisasi http/https yang diizinkan", "Hanya URL otorisasi http/https yang diizinkan"))
                    return@runOnUiThread
                }
                val customTabPkg = runCatching {
                    CustomTabsClient.getPackageName(activity, null)
                }.getOrNull()
                if (!customTabPkg.isNullOrBlank()) {
                    val customTabsIntent = CustomTabsIntent.Builder()
                        .setShowTitle(true)
                        .setShareState(CustomTabsIntent.SHARE_STATE_OFF)
                        .setInstantAppsEnabled(false)
                        .build()
                    customTabsIntent.intent.`package` = customTabPkg
                    try {
                        customTabsIntent.launchUrl(activity, uri)
                    } catch (_: Throwable) {
                        val fallback = Intent(Intent.ACTION_VIEW, uri).apply {
                            addCategory(Intent.CATEGORY_BROWSABLE)
                        }
                        activity.startActivity(fallback)
                    }
                } else {
                    val fallback = Intent(Intent.ACTION_VIEW, uri).apply {
                        addCategory(Intent.CATEGORY_BROWSABLE)
                    }
                    activity.startActivity(fallback)
                }
                invoke.resolve(JSObject())
            } catch (t: Throwable) {
                invoke.reject(t.message ?: AccountSessionLanguage.text("Tidak bisa membuka tab otorisasi", "Tidak bisa membuka tab otorisasi"))
            }
        }
    }



    private fun isPrivateOrLocalHost(host: String): Boolean {
        val lower = host.trim().lowercase()
        if (lower == "localhost" || lower.endsWith(".local") || lower == "127.0.0.1" || lower == "::1" || lower == "[::1]") {
            return true
        }
        val parts = lower.split(".").mapNotNull { it.toIntOrNull() }
        if (parts.size != 4 || parts.any { it !in 0..255 }) {
            return false
        }
        if (parts[0] == 10 || parts[0] == 127) return true
        if (parts[0] == 192 && parts[1] == 168) return true
        if (parts[0] == 172 && parts[1] in 16..31) return true
        if (parts[0] == 169 && parts[1] == 254) return true
        return false
    }


    private fun openHttpConnection(
        rawUrl: String,
        userAgent: String,
        accept: String?,
        readTimeoutMs: Int,
    ): HttpURLConnection {
        var currentUrl = URL(rawUrl)
        if (!currentUrl.protocol.equals("https", ignoreCase = true)) {
            throw IllegalArgumentException(AccountSessionLanguage.text("Hanya URL pembaruan HTTPS yang diizinkan", "Hanya URL pembaruan HTTPS yang diizinkan"))
        }
        for (hop in 0 until 10) {
            val conn = (currentUrl.openConnection() as HttpURLConnection).apply {
                connectTimeout = 15_000
                readTimeout = readTimeoutMs
                instanceFollowRedirects = false
                if (userAgent.isNotEmpty()) {
                    setRequestProperty("User-Agent", userAgent)
                }
                if (!accept.isNullOrEmpty()) {
                    setRequestProperty("Accept", accept)
                }
            }
            val code = conn.responseCode
            if (code == HttpURLConnection.HTTP_MOVED_PERM ||
                code == HttpURLConnection.HTTP_MOVED_TEMP ||
                code == HttpURLConnection.HTTP_SEE_OTHER ||
                code == 307 ||
                code == 308
            ) {
                val location = conn.getHeaderField("Location")
                conn.disconnect()
                if (location.isNullOrEmpty()) {
                    throw IllegalStateException(AccountSessionLanguage.text("Pengalihan tidak punya header Location", "Pengalihan tidak punya header Location"))
                }
                val nextUrl = URL(currentUrl, location)
                if (!nextUrl.protocol.equals("https", ignoreCase = true)) {
                    throw IllegalStateException(AccountSessionLanguage.text("Pengalihan ke URL non-HTTPS ditolak", "Pengalihan ke URL non-HTTPS ditolak"))
                }
                currentUrl = nextUrl
                continue
            }
            return conn
        }
        throw IllegalStateException(AccountSessionLanguage.text("Terlalu banyak pengalihan jaringan", "Terlalu banyak pengalihan jaringan"))
    }

    @Command
    fun saveDownload(invoke: Invoke) {
        val args = invoke.parseArgs(SaveDownloadArgs::class.java)
        val context = activity.applicationContext
        thread {
            try {
                val mediaCache = File(context.applicationInfo.dataDir, "media_cache").canonicalFile
                val filesMediaCache = File(context.filesDir, "media_cache").canonicalFile
                val staging = File(context.cacheDir, "download_staging").canonicalFile
                val source = File(args.source).canonicalFile
                require(
                    (source.parentFile == mediaCache ||
                        source.parentFile == filesMediaCache ||
                        source.parentFile == staging) && source.isFile
                ) {
                    AccountSessionLanguage.text("Berkas cache tidak ditemukan", "Berkas cache tidak ditemukan")
                }
                val saved = AndroidDownloads.save(context, args.filename, args.mimeType) { out ->
                    source.inputStream().use { input -> input.copyTo(out) }
                }
                val location = when {
                    saved.inGallery -> "${saved.gallerySubdir ?: "Pictures/MuseHub"}/${saved.filename}"
                    saved.publicDownloads -> "Download/${saved.filename}"
                    else -> saved.directory?.resolve(saved.filename)?.absolutePath ?: saved.filename
                }
                invoke.resolve(JSObject().apply { put("location", location) })
            } catch (error: Throwable) {
                invoke.reject(error.message ?: AccountSessionLanguage.text("Tidak bisa menyimpan berkas", "Tidak bisa menyimpan berkas"))
            }
        }
    }

    @Command
    fun getDeviceIdentity(invoke: Invoke) {
        val context = activity.applicationContext
        val rawId = try {
            Settings.Secure.getString(context.contentResolver, Settings.Secure.ANDROID_ID)?.trim().orEmpty()
        } catch (_: Throwable) {
            ""
        }
        val deviceId = if (rawId.isNotEmpty() && !rawId.equals("9774d56d682e549c", ignoreCase = true)) {
            val digest = MessageDigest.getInstance("SHA-256")
                .digest("musehub-dev-v1:android:$rawId".toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it) }
            "dev_and_${digest.take(24)}"
        } else {
            ""
        }
        val manufacturer = (Build.MANUFACTURER ?: "").trim()
        val model = (Build.MODEL ?: "").trim()
        val rawName = when {
            manufacturer.isEmpty() -> model
            model.isEmpty() -> manufacturer
            model.startsWith(manufacturer, ignoreCase = true) -> model
            else -> "$manufacturer $model"
        }.trim()
        val deviceName = if (rawName.isNotEmpty()) {
            rawName.replaceFirstChar { if (it.isLowerCase()) it.titlecase(Locale.getDefault()) else it.toString() }
        } else {
            "Android"
        }
        val ret = JSObject().apply {
            put("deviceId", deviceId)
            put("deviceName", deviceName)
        }
        invoke.resolve(ret)
    }





    @Command
    fun scanQrCode(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                QrScannerBridge.setCallback { content, cancelled, error ->
                    if (error != null) {
                        invoke.reject(error)
                    } else {
                        val ret = JSObject().apply {
                            put("content", content ?: "")
                            put("cancelled", cancelled)
                        }
                        invoke.resolve(ret)
                    }
                }
                val intent = Intent(activity, QrScannerActivity::class.java)
                activity.startActivity(intent)
            } catch (t: Throwable) {
                invoke.reject(t.message ?: AccountSessionLanguage.text("Tidak bisa membuka pemindai QR", "Tidak bisa membuka pemindai QR"))
            }
        }
    }

    private fun computeSha256Hex(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        FileInputStream(file).use { input ->
            val buf = ByteArray(16 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n <= 0) break
                digest.update(buf, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }
}
