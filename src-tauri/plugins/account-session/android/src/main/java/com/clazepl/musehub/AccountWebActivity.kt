package com.clazepl.musehub

import android.Manifest
import android.annotation.SuppressLint
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.MutableContextWrapper
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.text.TextUtils
import android.util.Base64
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.webkit.DownloadListener
import android.webkit.JavascriptInterface
import android.webkit.MimeTypeMap
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AlertDialog
import androidx.appcompat.app.AppCompatActivity
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.URL
import java.net.URLDecoder
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicLong

class AccountWebActivity : AppCompatActivity() {

    private lateinit var headerTitleView: TextView
    private lateinit var backBtn: Button
    private lateinit var refreshBtn: Button
    private lateinit var closePopupBtn: Button
    private lateinit var mainWebContainer: FrameLayout
    private lateinit var loadingView: ProgressBar
    private lateinit var popupOverlayRoot: LinearLayout
    private lateinit var popupDomainLabel: TextView
    private lateinit var popupWebContainer: FrameLayout
    private lateinit var popupLoadingView: ProgressBar
    private lateinit var downloadBannerRoot: LinearLayout
    private lateinit var downloadBannerText: TextView
    private lateinit var downloadOpenBtn: Button
    private lateinit var downloadDirBtn: Button
    private lateinit var fullscreenContainer: FrameLayout
    private var customView: View? = null
    private var customViewCallback: WebChromeClient.CustomViewCallback? = null

    private var currentSpec: AndroidAccountSessionSpec? = null
    private var mainWebView: WebView? = null
    private var committedAuthority: String? = null
    private var popupWebView: WebView? = null
    private var mainInputEnabled: Boolean = false
    private var popupInputEnabled: Boolean = false
    private var popupCommitted: Boolean = false
    private var isConnectorOAuthPopup: Boolean = false
    private var isConnectorOAuthMain: Boolean = false
    private var closingFromManager: Boolean = false
    private var capturedIdentityHint: String? = null
    private var pendingFilePathCallback: ValueCallback<Array<Uri>>? = null
    private var pendingWebPermissionRequest: PermissionRequest? = null
    private var pendingWebPermissionAllowedResources: Array<String>? = null
    private val uiHandler = Handler(Looper.getMainLooper())
    private var identityProbeRunnable: Runnable? = null
    private var probeAwaitingConfirm: Boolean = false
    private val downloadExecutor = Executors.newSingleThreadExecutor()
    private val probeExecutor = Executors.newCachedThreadPool()
    private val activeSessionGeneration = AtomicLong(1L)
    private val blobLock = Any()
    private val pendingBlobTokens = HashMap<String, BlobInitMeta>()
    private val activeBlobSessions = HashMap<String, BlobTransferSession>()
    private val blobBridge = AndroidBlobDownloadBridge()
    @Volatile private var lastUserTouchMs = 0L
    private var downloadBannerHideRunnable: Runnable? = null
    private var lastDownloadedUri: Uri? = null
    private var lastDownloadedMime: String = "*/*"
    private var lastDownloadedFallbackDir: File? = null

    private data class BlobInitMeta(
        val generation: Long,
        val defaultName: String,
        val fallbackMime: String,
    )

    private data class BlobTransferSession(
        val token: String,
        val generation: Long,
        val defaultName: String,
        val tempFile: File,
        val stream: FileOutputStream,
        var mimeType: String,
        var hintName: String,
        var totalBytes: Long = 0L,
    )

    private val fileChooserLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { result ->
        val callback = pendingFilePathCallback ?: return@registerForActivityResult
        pendingFilePathCallback = null
        if (result.resultCode != RESULT_OK) {
            callback.onReceiveValue(null)
            return@registerForActivityResult
        }
        val data = result.data
        val clip = data?.clipData
        val uris = if (clip != null && clip.itemCount > 0) {
            Array(clip.itemCount) { i -> clip.getItemAt(i).uri }
        } else {
            WebChromeClient.FileChooserParams.parseResult(result.resultCode, data)
        }
        callback.onReceiveValue(uris)
    }

    private val mediaPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) { _ ->
        val req = pendingWebPermissionRequest ?: return@registerForActivityResult
        val targetResources = pendingWebPermissionAllowedResources ?: emptyArray()
        pendingWebPermissionRequest = null
        pendingWebPermissionAllowedResources = null
        val granted = targetResources.filter { res ->
            when (res) {
                PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID -> true
                PermissionRequest.RESOURCE_AUDIO_CAPTURE ->
                    ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
                PermissionRequest.RESOURCE_VIDEO_CAPTURE ->
                    ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
                else -> false
            }
        }.toTypedArray()
        if (granted.isNotEmpty()) {
            runCatching { req.grant(granted) }.onFailure { runCatching { req.deny() } }
        } else {
            runCatching { req.deny() }
        }
    }

    companion object {

        private const val QUOTA_HOOK_INIT_SCRIPT = """
            (() => {
              try {
                if (location.protocol !== 'https:') return;
                if (window !== window.top) return;
                if (window.__musehubNetHooked) return;
                window.__musehubNetHooked = true;
                const initHost = (location.hostname || '').toLowerCase();
                const isPrimaryHost = initHost === 'muse.ai' || initHost.endsWith('.muse.ai');
                const setQuota = (text, pct) => {
                  if (!text) return;
                  const cleanPct = typeof pct === 'number' && Number.isFinite(pct)
                    ? Math.max(0, Math.min(100, Math.round(pct)))
                    : null;
                  const obj = { text: String(text).slice(0, 48), pct: cleanPct };
                  window.__musehubQuota = obj;
                  try { localStorage.setItem('__musehub_cached_quota__', JSON.stringify(obj)); } catch (_) {}
                };
                const saveDetail = (detail) => {
                  if (!detail || !detail.planLabel) return;
                  window.__musehubQuotaDetail = detail;
                  try { localStorage.setItem('__musehub_cached_quota_detail_v2__', JSON.stringify(detail)); } catch (_) {}
                  const rem = typeof detail.planUsedPercent === 'number'
                    ? Math.max(0, Math.min(100, 100 - detail.planUsedPercent))
                    : null;
                  setQuota(detail.planValue || detail.planLabel, rem);
                };
                const mapSub = (node) => {
                  if (!node || typeof node !== 'object') return null;
                  const s = (node.subscription && typeof node.subscription === 'object' && node.subscription.usage)
                    ? node.subscription
                    : node;
                  const u = s.usage;
                  if (!u || typeof u !== 'object') return null;
                  if (!('state' in u) && !('percentUsed' in u) && !('percent_used' in u) && !('quotaStatus' in u) && !('quota_status' in u)) {
                    return null;
                  }
                  const subType = s.subscriptionType || s.subscription_type || '';
                  const tierName = (s.tier && typeof s.tier.name === 'string' && s.tier.name.trim()) || '';
                  const planLabel = (typeof s.usageRowLabel === 'string' && s.usageRowLabel.trim())
                    || (typeof s.usage_row_label === 'string' && s.usage_row_label.trim())
                    || tierName
                    || (subType === 'PAID' ? 'Paket berbayar' : subType === 'COMPLIMENTARY' ? 'Paket hadiah' : subType === 'FREE' ? 'Paket gratis' : 'Kuota dasar');
                  const rawPct = typeof u.percentUsed === 'number' ? u.percentUsed : u.percent_used;
                  const qStatus = u.quotaStatus || u.quota_status || '';
                  let planUsedPercent = null;
                  if (u.state !== 'UNLIMITED' && typeof rawPct === 'number' && Number.isFinite(rawPct)) {
                    planUsedPercent = Math.max(0, Math.min(100, Math.round(rawPct)));
                  } else if (qStatus === 'DEPLETED') {
                    planUsedPercent = 100;
                  }
                  const rawVal = (typeof s.usageRowValueLabel === 'string' && s.usageRowValueLabel.trim())
                    || (typeof s.usage_row_value_label === 'string' && s.usage_row_value_label.trim())
                    || '';
                  const planValue = rawVal
                    || (u.state === 'UNLIMITED' ? 'Kuota tanpa batas'
                      : planUsedPercent !== null ? ('Terpakai ' + planUsedPercent + '%')
                      : qStatus === 'DEPLETED' ? 'Kuota habis'
                      : qStatus === 'LOW' ? 'Kuota menipis'
                      : 'Kuota cukup');
                  let planSubtext = (typeof s.statusSubtitle === 'string' && s.statusSubtitle.trim())
                    || (typeof s.status_subtitle === 'string' && s.status_subtitle.trim())
                    || (typeof s.usageRowFooter === 'string' && s.usageRowFooter.trim())
                    || (typeof s.usage_row_footer === 'string' && s.usage_row_footer.trim())
                    || null;
                  if (!planSubtext) {
                    const rawReset = u.resetsAt ?? u.resets_at;
                    if (typeof rawReset === 'number' && rawReset > 1000000000) {
                      const ms = rawReset > 100000000000 ? rawReset : rawReset * 1000;
                      const d = new Date(ms);
                      if (!Number.isNaN(d.getTime())) {
                        planSubtext = 'Reset pada ' + d.getDate() + '/' + (d.getMonth() + 1);
                      }
                    }
                  }
                  const topupVal = (typeof s.topupRowValueLabel === 'string' && s.topupRowValueLabel.trim())
                    || (typeof s.topup_row_value_label === 'string' && s.topup_row_value_label.trim())
                    || '';
                  const topupBal = typeof s.topupBalance === 'number' ? s.topupBalance : s.topup_balance;
                  const topupTot = typeof s.topupTotal === 'number' ? s.topupTotal : s.topup_total;
                  let extraLabel = null;
                  let extraValue = null;
                  let extraSubtext = null;
                  let extraUsedPercent = null;
                  if (topupVal || (typeof topupTot === 'number' && topupTot > 0)) {
                    extraLabel = (typeof s.topupRowLabel === 'string' && s.topupRowLabel.trim())
                      || (typeof s.topup_row_label === 'string' && s.topup_row_label.trim())
                      || 'Kuota tambahan';
                    if (typeof topupTot === 'number' && topupTot > 0 && typeof topupBal === 'number') {
                      extraUsedPercent = Math.max(0, Math.min(100, Math.round(((topupTot - topupBal) / topupTot) * 100)));
                    }
                    extraValue = topupVal || (extraUsedPercent !== null ? ('Terpakai ' + extraUsedPercent + '%') : null);
                    extraSubtext = 'Tidak kedaluwarsa';
                  }
                  return {
                    planLabel,
                    planValue,
                    planSubtext,
                    planUsedPercent,
                    extraLabel,
                    extraValue,
                    extraSubtext,
                    extraUsedPercent
                  };
                };
                window.__musehubMapSub = mapSub;
                window.__musehubSaveDetail = saveDetail;
                const inspectNode = (node, depth, skipSub) => {
                  if (!node || typeof node !== 'object' || depth > 6) return;
                  if (Array.isArray(node)) {
                    for (let i = 0; i < node.length && i < 15; i++) inspectNode(node[i], depth + 1, skipSub);
                    return;
                  }
                  if (typeof node.email === 'string' && /^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$/.test(node.email.trim())) {
                    window.__musehubApiEmail = node.email.trim().toLowerCase();
                  }
                  let nextSkipSub = Boolean(skipSub);
                  if (!nextSkipSub) {
                    const mapped = mapSub(node);
                    if (mapped) {
                      saveDetail(mapped);
                      nextSkipSub = true;
                    }
                  }
                  const remCredits = node.remaining_credits ?? node.credits_remaining ?? node.credit_balance ?? node.quota_remaining;
                  if (typeof remCredits === 'number' && Number.isFinite(remCredits)) {
                    const total = node.total_credits ?? node.monthly_limit ?? node.quota_limit;
                    if (typeof total === 'number' && total > 0) {
                      const pct = Math.max(0, Math.min(100, Math.round((remCredits / total) * 100)));
                      setQuota('Sisa ' + remCredits + '/' + total, pct);
                    } else {
                      setQuota('Sisa kuota ' + remCredits, null);
                    }
                  }
                  if (node.code === 'out_of_credits' || node.error === 'rate_limit_exceeded') {
                    setQuota('Kuota habis', 0);
                  }
                  const keys = Object.keys(node);
                  for (let i = 0; i < keys.length && i < 24; i++) {
                    const v = node[keys[i]];
                    if (v && typeof v === 'object') inspectNode(v, depth + 1, nextSkipSub);
                  }
                };
                const inspectText = (txt) => {
                  if (typeof txt !== 'string' || txt.length < 2 || txt.length > 600000) return;
                  if (!/percent_used|percentUsed|quota_status|quotaStatus|usage_row_value_label|usageRowValueLabel|topup_balance|topupBalance|remaining_credits|credit_balance|out_of_credits|UNLIMITED|email|credits|allowance|balance|usage|tokens|billing|subscription/i.test(txt)) return;
                  try {
                    inspectNode(JSON.parse(txt), 0, false);
                    return;
                  } catch (_) {}
                  const lines = txt.split('\n');
                  for (let i = 0; i < lines.length && i < 80; i++) {
                    const idx = lines[i].indexOf(':');
                    if (idx > 0 && idx < 12) {
                      const rest = lines[i].slice(idx + 1).trim();
                      if (rest.startsWith('{') || rest.startsWith('[')) {
                        try { inspectNode(JSON.parse(rest), 0, false); } catch (_) {}
                      }
                    }
                  }
                };
                if (isPrimaryHost) {
                  const origFetch = window.fetch;
                  if (typeof origFetch === 'function') {
                    window.__musehubOrigFetch = origFetch;
                    const UPLOAD_PATH_RE = /\/(?:fs\/|upload|files\/|attachments?\/|media\/|presign|blob)/i;
                    const isBinaryReqBody = (body) => {
                      if (!body) return false;
                      try {
                        if (typeof FormData !== 'undefined' && body instanceof FormData) return true;
                        if (typeof Blob !== 'undefined' && body instanceof Blob) return true;
                        if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return true;
                        if (typeof ReadableStream !== 'undefined' && body instanceof ReadableStream) return true;
                      } catch (_) {}
                      return false;
                    };
                    window.fetch = function(...args) {
                      const reqUrl = typeof args[0] === 'string' ? args[0] : (args[0] && args[0].url) || '';
                      const reqInit = args[1];
                      const reqMethod = String((reqInit && reqInit.method) || (args[0] && args[0].method) || 'GET').toUpperCase();
                      const isUploadReq = reqMethod === 'PUT' || isBinaryReqBody(reqInit && reqInit.body);
                      const p = origFetch.apply(this, args);
                      p.then((res) => {
                        try {
                          let reqPath = '';
                          try {
                            const parsedUrl = new URL(reqUrl || '', location.origin);
                            if (parsedUrl.origin === location.origin) {
                              reqPath = parsedUrl.pathname;
                            }
                          } catch (_) {}
                          const ct = (res.headers && res.headers.get('content-type')) || '';
                          const contentLen = parseInt((res.headers && res.headers.get('content-length')) || '0', 10) || 0;
                          const skipBodyClone = !reqPath || isUploadReq || res.bodyUsed || contentLen > 1048576 || UPLOAD_PATH_RE.test(reqPath);
                          if (!skipBodyClone && !ct.includes('event-stream') && !ct.includes('ndjson') && !ct.includes('stream') && (ct.includes('json') || ct.includes('text'))) {
                            res.clone().text().then(inspectText).catch(() => {});
                          }
                        } catch (_) {}
                      }).catch(() => {});
                      return p;
                    };
                  }
                  const OrigWS = window.WebSocket;
                  const skipWsHook = ['muse.ai', 'museai.com', 'metaaivm.com', 'ecto1usercontent.com', 'metaaiusercontent.com', 'meta-agents-apps.workers.dev', 'd2wd4rtwmj1kpu.cloudfront.net', 'hatch.ai', 'meta.ai', 'meta.com', 'e2b.dev', 'e2b.app', 'daytona.io', 'browserbase.com', 'livekit.cloud', 'novnc.com'].some((d) => initHost === d || initHost.endsWith('.' + d));
                  if (!skipWsHook && typeof OrigWS === 'function') {
                    window.WebSocket = new Proxy(OrigWS, {
                      construct(target, args, newTarget) {
                        const ws = Reflect.construct(target, args, newTarget);
                        ws.addEventListener('message', (ev) => {
                          if (typeof ev.data === 'string') inspectText(ev.data);
                        });
                        return ws;
                      }
                    });
                  }
                }
              } catch (_) {}
            })();
        """

        private const val ANDROID_DOWNLOAD_BRIDGE_NAME = "__musehubAndroidDownload"
        private const val MAX_BLOB_DOWNLOAD_BYTES = 64L * 1024L * 1024L
        private const val BLOB_DOWNLOAD_INIT_SCRIPT = """
            (() => {
              try {
                if (window.__musehubBlobDownloads) return;
                const objectUrls = new Map();
                const downloads = new Map();
                const recent = new Map();
                window.__musehubObjectUrls = objectUrls;
                window.__musehubBlobDownloads = downloads;
                const dlHost = (location.hostname || '').toLowerCase();
                const skipObjectUrlHook = ['metaaivm.com', 'novnc.com', 'livekit.cloud', 'browserbase.com', 'e2b.dev', 'e2b.app', 'daytona.io'].some((d) => dlHost === d || dlHost.endsWith('.' + d));
                if (!skipObjectUrlHook) {
                  const createObjectURL = URL.createObjectURL.bind(URL);
                  const revokeObjectURL = URL.revokeObjectURL.bind(URL);
                  URL.createObjectURL = (object) => {
                    const url = createObjectURL(object);
                    if (object instanceof Blob && object.size <= 67108864) {
                      if (objectUrls.size >= 32) {
                        const oldest = objectUrls.keys().next().value;
                        if (oldest) objectUrls.delete(oldest);
                      }
                      objectUrls.set(url, object);
                    }
                    return url;
                  };
                  URL.revokeObjectURL = (url) => {
                    const key = String(url);
                    if (objectUrls.has(key)) {
                      setTimeout(() => {
                        objectUrls.delete(key);
                        try { revokeObjectURL(key); } catch (_) {}
                      }, 15000);
                      return;
                    }
                    return revokeObjectURL(url);
                  };
                }
                const shouldSkipDuplicate = (key) => {
                  const now = Date.now();
                  const prev = recent.get(key) || 0;
                  if (now - prev < 1500) return true;
                  recent.set(key, now);
                  setTimeout(() => {
                    if (recent.get(key) === now) recent.delete(key);
                  }, 2000);
                  return false;
                };
                const streamBlobToBridge = (blobUrl, hintName, blobHint) => {
                  const bridge = window.$ANDROID_DOWNLOAD_BRIDGE_NAME;
                  if (!bridge || typeof bridge.beginDirectBlobDownload !== 'function') return false;
                  const token = 'dl_' + Date.now() + '_' + Math.random().toString(36).slice(2);
                  (async () => {
                    try {
                      let blob = blobHint || objectUrls.get(blobUrl);
                      if (!blob) {
                        const res = await fetch(blobUrl);
                        if (!res.ok) throw new Error('HTTP ' + res.status);
                        blob = await res.blob();
                      }
                      if (blob.size > $MAX_BLOB_DOWNLOAD_BYTES) {
                        throw new Error('File exceeds 64MB limit');
                      }
                      bridge.beginDirectBlobDownload(token, hintName || '', blob.type || '');
                      const chunkSize = 384 * 1024;
                      let offset = 0;
                      while (offset < blob.size) {
                        const slice = blob.slice(offset, offset + chunkSize);
                        const buf = await slice.arrayBuffer();
                        const bytes = new Uint8Array(buf);
                        let binary = '';
                        const step = 0x8000;
                        for (let i = 0; i < bytes.length; i += step) {
                          binary += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
                        }
                        bridge.appendBlobChunk(token, btoa(binary));
                        offset += chunkSize;
                      }
                      bridge.finishBlobDownload(token, false);
                    } catch (e) {
                      try {
                        bridge.failBlobDownload(token, (e && e.message) ? String(e.message) : 'Failed to read blob', false);
                      } catch (_) {}
                    }
                  })();
                  return true;
                };
                const handleAnchorDownload = (link) => {
                  const url = link?.href;
                  if (!url) return false;
                  const hasDownloadAttr = link.hasAttribute('download');
                  const isBlob = url.startsWith('blob:');
                  const isData = url.startsWith('data:');
                  if (!hasDownloadAttr && !isBlob && !isData) return false;
                  const name = link.download || '';
                  if (isBlob) {
                    const expiresAt = Date.now() + 15000;
                    downloads.set(url, { name, blob: objectUrls.get(url), expiresAt });
                    setTimeout(() => {
                      if (downloads.get(url)?.expiresAt === expiresAt) downloads.delete(url);
                    }, 15000);
                    if (shouldSkipDuplicate(url)) return true;
                    return streamBlobToBridge(url, name, objectUrls.get(url));
                  }
                  if (isData || url.startsWith('https://') || url.startsWith('http://')) {
                    const bridge = window.$ANDROID_DOWNLOAD_BRIDGE_NAME;
                    if (!bridge || typeof bridge.requestDirectDownload !== 'function') return false;
                    if (shouldSkipDuplicate(url)) return true;
                    bridge.requestDirectDownload(url, name);
                    return true;
                  }
                  return false;
                };
                const click = HTMLAnchorElement.prototype.click;
                HTMLAnchorElement.prototype.click = function () {
                  if (handleAnchorDownload(this)) return;
                  return click.call(this);
                };
                document.addEventListener('click', (event) => {
                  const path = typeof event.composedPath === 'function' ? event.composedPath() : null;
                  let link = path ? path.find((el) => el instanceof HTMLAnchorElement && el.hasAttribute('href')) : null;
                  if (!link) link = event.target?.closest?.('a[href]');
                  if (link instanceof HTMLAnchorElement && handleAnchorDownload(link)) {
                    event.preventDefault();
                    event.stopPropagation();
                  }
                }, true);
              } catch (_) {}
            })();
        """

        private val DOWNLOAD_HINT_EXTENSIONS = setOf(
            "pdf", "zip", "rar", "7z", "tar", "gz", "tgz",
            "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico",
            "mp4", "mov", "webm", "mkv", "avi", "mp3", "wav", "m4a", "ogg", "flac",
            "csv", "tsv", "json", "txt", "md", "xml", "yaml", "yml",
            "doc", "docx", "xls", "xlsx", "ppt", "pptx", "apk",
        )

        private fun sanitizeAndroidUserAgent(raw: String): String {
            return raw
                .replace("; wv)", ")")
                .replace(Regex("""Version/\d+(?:\.\d+)*\s+"""), "")
        }

        private fun parseContentDispositionFilename(header: String?): String? {
            if (header.isNullOrBlank()) return null
            val extMatch = Regex("""filename\*\s*=\s*(?:UTF-8|utf-8)''([^;\r\n]+)""").find(header)
            if (extMatch != null) {
                val decoded = runCatching {
                    URLDecoder.decode(extMatch.groupValues[1].trim().trim('"', '\''), "UTF-8")
                }.getOrNull()?.trim()
                if (!decoded.isNullOrEmpty()) return decoded
            }
            val plainMatch = Regex("""filename\s*=\s*(?:"([^"\r\n]+)"|([^;\r\n]+))""", RegexOption.IGNORE_CASE).find(header)
            val raw = plainMatch?.groupValues?.get(1)?.ifEmpty { plainMatch.groupValues[2] }?.trim()
            return raw?.trim('"', '\'')?.takeIf { it.isNotEmpty() }
        }

        private fun sanitizeDownloadFilename(rawName: String?, mimeType: String?): String {
            val cleaned = (rawName ?: "")
                .substringAfterLast('/')
                .substringAfterLast('\\')
                .replace(Regex("""[\r\n\t\u0000-\u001F]"""), "")
                .replace(Regex("""[:*?"<>|]"""), "_")
                .trim()
                .trimStart('.')
            val base = if (cleaned.isEmpty()) "download_${System.currentTimeMillis()}" else cleaned
            val cleanMime = mimeType?.substringBefore(';')?.trim()?.lowercase().orEmpty()
            val hasExt = base.contains('.') && base.substringAfterLast('.').length in 1..8
            if (!hasExt && cleanMime.isNotEmpty() && cleanMime != "application/octet-stream") {
                val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(cleanMime)
                if (!ext.isNullOrEmpty()) {
                    return "$base.$ext"
                }
            }
            return base
        }

        private fun resolveMimeType(filename: String, declaredMime: String?): String {
            val trimmed = declaredMime?.substringBefore(';')?.trim()?.lowercase().orEmpty()
            if (trimmed.isNotEmpty() && trimmed != "application/octet-stream") {
                return trimmed
            }
            val ext = filename.substringAfterLast('.', "").lowercase()
            if (ext.isNotEmpty()) {
                MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
            }
            return trimmed.ifEmpty { "application/octet-stream" }
        }

        private fun shouldInterceptUrlAsDownload(uri: Uri?, checkExtension: Boolean): Boolean {
            if (uri == null) return false
            val scheme = uri.scheme?.lowercase().orEmpty()
            if (scheme == "data") return true
            if (scheme != "https" && scheme != "http") return false
            val queryNames = runCatching { uri.queryParameterNames }.getOrDefault(emptySet())
            if (queryNames.any {
                    it.equals("response-content-disposition", ignoreCase = true) ||
                        it.equals("content-disposition", ignoreCase = true) ||
                        it.equals("rscd", ignoreCase = true) ||
                        it.equals("download", ignoreCase = true) ||
                        it.equals("media_grant", ignoreCase = true) ||
                        it.equals("x-amz-signature", ignoreCase = true)
                }
            ) {
                return true
            }
            val pathLower = uri.path.orEmpty().lowercase()
            if (pathLower.contains("/media/raw/") || pathLower.contains("/fs/raw/")) {
                return true
            }
            val disp = runCatching { uri.getQueryParameter("response-content-disposition") }.getOrNull().orEmpty()
            if (disp.contains("attachment", ignoreCase = true)) {
                return true
            }
            if (checkExtension) {
                val lastSeg = uri.lastPathSegment.orEmpty().lowercase()
                val ext = lastSeg.substringAfterLast('.', "")
                if (ext in DOWNLOAD_HINT_EXTENSIONS) {
                    return true
                }
            }
            return false
        }

        private fun isSameSiteOrAllowedHost(initialHost: String?, targetHost: String?, allowedHosts: List<String>): Boolean {
            if (initialHost.isNullOrBlank() || targetHost.isNullOrBlank()) return false
            val a = initialHost.lowercase()
            val b = targetHost.lowercase()
            if (a == b) return true
            for (allowed in allowedHosts) {
                if (allowed == "*") continue
                val clean = allowed.lowercase()
                val aMatch = a == clean || a.endsWith(".$clean")
                val bMatch = b == clean || b.endsWith(".$clean")
                if (aMatch && bMatch) return true
            }
            return false
        }

        // Cookie sesi hanya untuk muse.ai dan subdomain persisnya,
        // bukan seluruh allowedHosts (CDN/SSO tidak menerima cookie).
        private fun isMuseCookieHost(host: String?): Boolean {
            val h = host?.trim()?.lowercase()?.trimEnd('.') ?: return false
            return h == "muse.ai" || h.endsWith(".muse.ai")
        }

        private fun isPrivateIpv4(addr: Long): Boolean {
            val a = (addr shr 24) and 0xff
            val b = (addr shr 16) and 0xff
            return a == 0L || a == 10L || a == 127L ||
                (a == 100L && b in 64L..127L) ||
                (a == 169L && b == 254L) ||
                (a == 172L && b in 16L..31L) ||
                (a == 192L && (b == 0L || b == 88L || b == 168L)) ||
                (a == 198L && (b == 18L || b == 19L || b == 51L)) ||
                (a == 203L && b == 0L) ||
                a >= 224L
        }

        // Bentuk numerik inet_aton (desimal/oktal/heksadesimal, 1-4
        // bagian): "2130706433", "127.1", "0x7f.1" semua loopback.
        // Mengembalikan null bila bukan numerik; -1 bila numerik rusak.
        private fun parseNumericIpv4(host: String): Long? {
            val labels = host.split('.')
            if (labels.size > 4) return null
            val numeric = labels.all { label ->
                (label.startsWith("0x") || label.startsWith("0X")) &&
                    label.length > 2 &&
                    label.substring(2).all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' } ||
                    label.isNotEmpty() && label.all { it in '0'..'9' }
            }
            if (!numeric) return null
            val values = ArrayList<Long>(labels.size)
            for (label in labels) {
                val v = when {
                    label.startsWith("0x") || label.startsWith("0X") ->
                        label.substring(2).toLongOrNull(16)
                    label.length > 1 && label.startsWith("0") -> label.toLongOrNull(8)
                    else -> label.toLongOrNull(10)
                } ?: return -1L
                values.add(v)
            }
            for (i in 0 until values.size - 1) {
                if (values[i] > 255L) return -1L
            }
            val lastMax = (1L shl (8 * (5 - values.size))) - 1L
            if (values.last() > lastMax) return -1L
            var addr = values.last()
            for (i in 0 until values.size - 1) {
                addr = addr or (values[i] shl (24 - 8 * i))
            }
            return addr
        }

        // Hanya literal IP dan nama lokal yang bisa diputuskan tanpa DNS.
        // Nama publik yang me-resolve ke IP privat (DNS rebinding) tidak
        // tertangkap di sini: HttpURLConnection me-resolve sendiri dan
        // tidak ada API pinning; itu sisa risiko yang diketahui.
        private fun isPrivateOrLocalHost(rawHost: String?): Boolean {
            val h = rawHost?.trim()?.lowercase()?.trimEnd('.')
                ?.removeSurrounding("[", "]") ?: return true
            if (h.isEmpty()) return true
            if (h == "localhost" || h.endsWith(".localhost") ||
                h.endsWith(".local") || h.endsWith(".internal") ||
                h.endsWith(".home.arpa")
            ) {
                return true
            }
            if (h.contains(':')) {
                if (!h.all { it in '0'..'9' || it in 'a'..'f' || it == ':' || it == '.' }) {
                    return true
                }
                val addr = runCatching { InetAddress.getByName(h) }.getOrNull() ?: return true
                val bytes = addr.address
                if (bytes.size == 4) {
                    var v4 = 0L
                    for (byte in bytes) v4 = (v4 shl 8) or (byte.toLong() and 0xff)
                    return isPrivateIpv4(v4)
                }
                // ::ffff:a.b.c.d (IPv4-mapped) dinilai sebagai IPv4-nya.
                val mapped = bytes.size == 16 &&
                    (0 until 10).all { bytes[it].toInt() == 0 } &&
                    bytes[10].toInt() == -1 && bytes[11].toInt() == -1
                if (mapped) {
                    var v4 = 0L
                    for (i in 12 until 16) v4 = (v4 shl 8) or (bytes[i].toLong() and 0xff)
                    return isPrivateIpv4(v4)
                }
                val first = bytes[0].toInt() and 0xff
                return addr.isLoopbackAddress || addr.isLinkLocalAddress ||
                    addr.isMulticastAddress || addr.isAnyLocalAddress ||
                    (first and 0xfe) == 0xfc
            }
            val numeric = parseNumericIpv4(h)
            if (numeric != null) {
                return numeric < 0L || isPrivateIpv4(numeric)
            }
            return false
        }

        private fun isPublicHttpsDownloadUrl(rawUrl: String): Boolean {
            val uri = runCatching { Uri.parse(rawUrl.trim()) }.getOrNull() ?: return false
            if (!uri.scheme.equals("https", ignoreCase = true)) return false
            val host = uri.host ?: return false
            return !isPrivateOrLocalHost(host)
        }

        private const val IDENTITY_PROBE_SCRIPT = QUOTA_HOOK_INIT_SCRIPT + BLOB_DOWNLOAD_INIT_SCRIPT + """
            (() => {
              try {
                if (!window.__musehubHooked) {
                  window.__musehubHooked = true;
                  const saveVal = (el) => {
                    if (!el || typeof el.value !== 'string') return;
                    const v = el.value.trim();
                    if (/^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$/.test(v)) {
                      window.__musehubTyped = v.toLowerCase();
                      try { sessionStorage.setItem('__musehub_typed_identity__', window.__musehubTyped); } catch (_) {}
                    }
                  };
                  document.addEventListener('input', (e) => saveVal(e.target), true);
                  document.addEventListener('change', (e) => saveVal(e.target), true);
                }
                document.querySelectorAll('input').forEach((el) => {
                  const v = (el.value || '').trim();
                  if (/^[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}$/.test(v)) {
                    window.__musehubTyped = v.toLowerCase();
                    try { sessionStorage.setItem('__musehub_typed_identity__', window.__musehubTyped); } catch (_) {}
                  }
                });
                let typed = window.__musehubTyped || '';
                try { typed = typed || sessionStorage.getItem('__musehub_typed_identity__') || ''; } catch (_) {}
                const host = (location.hostname || '').toLowerCase();
                const path = (location.pathname || '').toLowerCase();
                const isCustom = Boolean(window.__musehubIsCustom);
                const customHost = (window.__musehubCustomHost || '').toLowerCase();
                const matchesDomain = (h, d) => Boolean(d) && (h === d || h.endsWith('.' + d));
                const baseDomain = (h) => {
                  const parts = (h || '').split('.').filter(Boolean);
                  return parts.length >= 2 ? parts.slice(-2).join('.') : h;
                };
                const customBase = isCustom ? baseDomain(customHost) : '';
                const isPrimary = isCustom
                  ? (matchesDomain(host, customHost) || matchesDomain(host, customBase))
                  : (host === 'muse.ai' || host.endsWith('.muse.ai'));
                const isExternalLoginHost =
                  host === 'meta.com' || host.endsWith('.meta.com') ||
                  host === 'facebook.com' || host.endsWith('.facebook.com') ||
                  host === 'appleid.apple.com' ||
                  (isCustom && (
                    matchesDomain(host, 'accounts.google.com')
                  ));
                const makeLoggedOut = () => {
                  window.__musehubQuota = null;
                  window.__musehubQuotaDetail = null;
                  try {
                    localStorage.removeItem('__musehub_cached_quota__');
                    localStorage.removeItem('__musehub_cached_quota_detail_v2__');
                  } catch (_) {}
                  return JSON.stringify({ auth: false, loggedOut: true, typed, email: '' });
                };
                const makeLoading = () => JSON.stringify({ auth: false, loggedOut: false, typed, email: '' });
                if (document.readyState === 'loading') {
                  return makeLoading();
                }
                const loginInputs = document.querySelectorAll('input[type="email"], input[type="password"], input[autocomplete="one-time-code"], input[placeholder*="邮箱"], input[placeholder*="手机"], input[placeholder*="email" i], input[placeholder*="phone" i]');
                const hasVisibleLoginInput = () => {
                  for (const inp of loginInputs) {
                    if (inp.disabled || inp.readOnly) continue;
                    const r = inp.getBoundingClientRect();
                    if (r.width > 20 && r.height > 15) return true;
                  }
                  return false;
                };
                const hasChatComposer = Array.from(document.querySelectorAll('textarea, [contenteditable="true"]')).some((el) => {
                  if (el.disabled || el.readOnly) return false;
                  const r = el.getBoundingClientRect();
                  return r.width > 120 && r.height > 20;
                });
                if (isExternalLoginHost) {
                  if (/^\/(login|signin|signup|auth)\b/.test(path) || hasVisibleLoginInput()) {
                    return makeLoggedOut();
                  }
                  return makeLoading();
                }
                if (!isPrimary) {
                  return makeLoading();
                }
                if (/^\/(login|signin|signup|auth|sso|verify-phone)(?:\/|$)/.test(path)) {
                  return makeLoggedOut();
                }
                const bodyText = (document.body && document.body.innerText) || '';
                const isDomLoginSuspected =
                  (!hasChatComposer && !/^\/(settings|profile|account)\b/.test(path) && hasVisibleLoginInput()) ||
                  (!hasChatComposer && /登录或创建账户|Log in or sign up|Sign in to|登录以继续|通过 Google 继续|Continue with Google|通过 Apple 继续|Continue with Apple/i.test(bodyText));
                if (isDomLoginSuspected) {
                  if (host.endsWith('muse.ai')) {
                    const mState = window.__musehubMuseAuth || (window.__musehubMuseAuth = { status: 'unknown', checkedAt: 0, inflight: false });
                    const nowMuseTs = Date.now();
                    if (!mState.inflight && (!mState.checkedAt || nowMuseTs - mState.checkedAt > 8000)) {
                      mState.inflight = true;
                      const fetchFn = window.__musehubOrigFetch || window.fetch;
                      fetchFn.call(window, '/api/auth/check', {
                        method: 'POST',
                        credentials: 'include',
                        cache: 'no-store'
                      }).then(r => {
                        mState.checkedAt = Date.now();
                        if (r && (r.status === 401 || r.status === 403)) {
                          mState.status = 'invalid';
                        } else if (r && r.ok) {
                          mState.status = 'ok';
                        }
                      }).catch(() => {
                        mState.checkedAt = Date.now();
                      }).finally(() => {
                        mState.inflight = false;
                      });
                    }
                    if (mState.status === 'invalid') {
                      return makeLoggedOut();
                    }
                    if (mState.status !== 'ok') {
                      return makeLoading();
                    }
                  } else {
                    return makeLoggedOut();
                  }
                }
                if (document.readyState !== 'complete') {
                  return makeLoading();
                }
                const bad = /^(support|privacy|help|legal|press|noreply|no-reply|info|security|contact|abuse|feedback|sales|terms)@/i;
                const re = /[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}/g;
                const candidates = [];
                if (window.__musehubApiEmail) candidates.push(window.__musehubApiEmail);
                document.querySelectorAll('[data-email],[aria-label*="@"],[title*="@"],a[href^="mailto:"]').forEach((el) => {
                  const raw = (el.getAttribute('data-email') || el.getAttribute('aria-label') || el.getAttribute('title') || el.getAttribute('href') || '').replace(/^mailto:/i, '');
                  const m = raw.match(re);
                  if (m) candidates.push(...m);
                });
                try {
                  for (let i = 0; i < localStorage.length; i++) {
                    const k = localStorage.key(i);
                    const val = k ? localStorage.getItem(k) : '';
                    if (val && val.includes('@') && val.length < 4000) {
                      const m = val.match(re);
                      if (m) candidates.push(...m);
                    }
                  }
                } catch (_) {}
                const textMatches = bodyText.match(re);
                if (textMatches) candidates.push(...textMatches);
                const extractAvatar = () => {
                  const list = document.querySelectorAll('[data-hatch-media-owner="avatar-layer"], [data-hatch-avatar-host] img, [data-hatch-avatar-host] video, [class*="hatch-avatar"] img, [class*="avatar" i] img');
                  for (const el of list) {
                    if (el.closest && el.closest('.landing-rebus-avatar-slot')) continue;
                    const r = el.getBoundingClientRect();
                    if (r.width < 16 || r.height < 16 || r.width > 520) continue;
                    try {
                      const sw = el.tagName === 'VIDEO' ? el.videoWidth : el.naturalWidth;
                      const sh = el.tagName === 'VIDEO' ? el.videoHeight : el.naturalHeight;
                      if (!sw || !sh) continue;
                      const c = document.createElement('canvas');
                      c.width = 72; c.height = 72;
                      const ctx = c.getContext('2d');
                      if (!ctx) continue;
                      const side = Math.min(sw, sh);
                      ctx.drawImage(el, (sw - side) / 2, (sh - side) / 2, side, side, 0, 0, 72, 72);
                      const px = ctx.getImageData(0, 0, 72, 72).data;
                      let vis = 0;
                      for (let i = 3; i < px.length; i += 64) { if (px[i] > 12 && ++vis >= 4) break; }
                      if (vis < 4) continue;
                      const d = c.toDataURL('image/webp', 0.85);
                      if (d && d.startsWith('data:image/')) return d;
                    } catch (_) {}
                  }
                  return '';
                };
                if ((host === 'muse.ai' || host.endsWith('.muse.ai')) && !window.__musehubQuotaInflight && (!window.__musehubQuotaFetchedAt || Date.now() - window.__musehubQuotaFetchedAt > 90000)) {
                  const tpGlobal = globalThis.TURBOPACK;
                  if (tpGlobal && !Array.isArray(tpGlobal) && typeof tpGlobal.push === 'function') {
                    window.__musehubQuotaInflight = true;
                    (async () => {
                      try {
                        if (!window.__musehubTp) {
                          tpGlobal.push(['__musehub_init__', 999999991, (ctx) => { window.__musehubTp = ctx; }]);
                          tpGlobal.push(['__musehub_run__', { otherChunks: [], runtimeModuleIds: [999999991] }]);
                        }
                        const tp = window.__musehubTp;
                        if (!tp) return;
                        if (!window.__musehubSubActionId && !window.__musehubScriptsScanned) {
                          window.__musehubScriptsScanned = true;
                          const fetchFn = window.__musehubOrigFetch || window.fetch;
                          for (const sc of document.querySelectorAll('script[src*="/_next/static/"]')) {
                            if (!sc.src) continue;
                            try {
                              const txt = await fetchFn.call(window, sc.src, { cache: 'force-cache' }).then((r) => r.text());
                              const mPre = txt.match(/\.A\((\d+)\)\.then\(\(\{preloadHatchSettingsData\b/);
                              if (mPre) window.__musehubPreloadModId = parseInt(mPre[1], 10);
                              const mAct = txt.match(/createServerReference\)\("([0-9a-f]{32,64})"[^)]*"fetchSubscriptionAction"\)/);
                              if (mAct) window.__musehubSubActionId = mAct[1];
                            } catch (_) {}
                          }
                        }
                        if (window.__musehubPreloadModId && !window.__musehubSubActionId && typeof tp.A === 'function') {
                          const origPush = tpGlobal.push.bind(tpGlobal);
                          tpGlobal.push = (...items) => {
                            for (const ch of items) {
                              if (!Array.isArray(ch)) continue;
                              for (let i = 0; i < ch.length; i++) {
                                if (typeof ch[i] === 'function') {
                                  const src = String(ch[i]);
                                  const m = src.match(/createServerReference\)\("([0-9a-f]{32,64})"[^)]*"fetchSubscriptionAction"\)/);
                                  if (m) window.__musehubSubActionId = m[1];
                                }
                              }
                            }
                            return origPush(...items);
                          };
                          await tp.A(window.__musehubPreloadModId).catch(() => {});
                        }
                        let callServerFn = null;
                        if (tp.c && typeof tp.c.values === 'function') {
                          for (const m of tp.c.values()) {
                            if (m && m.exports && typeof m.exports.callServer === 'function') {
                              callServerFn = m.exports.callServer;
                              break;
                            }
                          }
                        }
                        const aid = window.__musehubSubActionId || '40e0249eeae158685b6a8d0c3b203f53dd4f2c7d63';
                        if (callServerFn && aid && typeof window.__musehubMapSub === 'function') {
                          const res = await callServerFn(aid, [{ includeAgreement: true }]);
                          const mapped = window.__musehubMapSub(res);
                          if (mapped) {
                            window.__musehubQuotaFetchedAt = Date.now();
                            if (typeof window.__musehubSaveDetail === 'function') {
                              window.__musehubSaveDetail(mapped);
                            } else {
                              window.__musehubQuotaDetail = mapped;
                              try { localStorage.setItem('__musehub_cached_quota_detail_v2__', JSON.stringify(mapped)); } catch (_) {}
                            }
                          }
                        }
                      } catch (_) {
                      } finally {
                        window.__musehubQuotaInflight = false;
                      }
                    })();
                  }
                }
                let qText = isCustom ? '' : 'Menyinkronkan kuota…';
                let qPct = -1;
                let qDetailStr = '';
                let dObj = isCustom ? null : (window.__musehubQuotaDetail || null);
                if (!isCustom && !dObj) {
                  try {
                    const cached = localStorage.getItem('__musehub_cached_quota_detail_v2__');
                    if (cached) dObj = JSON.parse(cached);
                  } catch (_) {}
                }
                if (!isCustom && dObj && dObj.planLabel) {
                  window.__musehubQuotaDetail = dObj;
                  qText = dObj.planValue || dObj.planLabel;
                  if (typeof dObj.planUsedPercent === 'number') qPct = Math.max(0, 100 - dObj.planUsedPercent);
                  qDetailStr = JSON.stringify(dObj);
                } else if (!isCustom) {
                  let qObj = window.__musehubQuota || null;
                  if (!qObj) {
                    try {
                      const cachedQ = localStorage.getItem('__musehub_cached_quota__');
                      if (cachedQ) qObj = JSON.parse(cachedQ);
                    } catch (_) {}
                  }
                  if (qObj && qObj.text) {
                    window.__musehubQuota = qObj;
                    qText = qObj.text;
                    if (typeof qObj.pct === 'number') qPct = qObj.pct;
                  }
                }
                const av = extractAvatar();
                for (const c of candidates) {
                  const clean = c.toLowerCase();
                  if (!bad.test(clean) && !clean.endsWith('@example.com') && !clean.endsWith('@sentry.io')) {
                    return JSON.stringify({ auth: true, loggedOut: false, typed, email: clean, avatar: av, quotaText: qText, quotaPct: qPct, quotaDetail: qDetailStr });
                  }
                }
                return JSON.stringify({ auth: true, loggedOut: false, typed, email: '', avatar: av, quotaText: qText, quotaPct: qPct, quotaDetail: qDetailStr });
              } catch (_) {
                return JSON.stringify({ auth: false, loggedOut: false, typed: '', email: '' });
              }
            })()
        """
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // Keputusan produk: screenshot diizinkan (tanpa FLAG_SECURE).
        AccountSessionLanguage.init(this)
        runCatching { enableEdgeToEdge() }
        super.onCreate(savedInstanceState)
        AccountSessionCoordinator.attachActivity(this)
        buildNativeHierarchy()
        val dark = isDarkUi()
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (customView != null) {
                        hideFullscreenCustomView()
                        return
                    }
                    if (popupWebView != null) {
                        destroyPopupWebView()
                        return
                    }
                    returnToAccountList()
                }
            },
        )

        val resolvedSpec = if (savedInstanceState != null) {
            AccountSessionCoordinator.recoverSpecOnActivityRecreate()
        } else {
            AccountSessionCoordinator.currentActiveSpec()
        }

        if (resolvedSpec == null) {
            closingFromManager = true
            finish()
            return
        }

        if (isAppLocked()) {
            // Sesi akun tidak boleh tampil saat aplikasi terkunci
            // (mis. dibuka lagi dari recents); MainActivity menampilkan
            // layar PIN. Lihat kontrak setAppLocked di plugin.
            closingFromManager = true
            AccountSessionCoordinator.emitActivityClosed(
                resolvedSpec.switchSeq,
                resolvedSpec.viewInstanceId,
            )
            finish()
            return
        }

        bindSessionSpec(resolvedSpec)
    }

    private fun isAppLocked(): Boolean =
        applicationContext
            .getSharedPreferences("musehub_ui_prefs", Context.MODE_PRIVATE)
            .getBoolean("app_locked", false)

    /** Tutup activity akun bila cermin status kunci menyatakan terkunci. */
    fun finishIfAppLocked(): Boolean {
        if (!isAppLocked() || isFinishing || isDestroyed) return false
        val spec = currentSpec
        closingFromManager = true
        releaseSessionViews(keepPage = false)
        if (spec != null) {
            AccountSessionCoordinator.emitActivityClosed(spec.switchSeq, spec.viewInstanceId)
        }
        finish()
        return true
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.remove("android:viewHierarchyState")
    }

    override fun onResume() {
        super.onResume()
        if (finishIfAppLocked()) return
        val spec = currentSpec
        mainWebView?.onResume()
        popupWebView?.onResume()
        if (mainInputEnabled) spec?.let(::startIdentityProbeLoop)
    }

    override fun onPause() {
        snapshotSecureVaultIfNeeded(currentSpec, mainWebView?.url)
        stopIdentityProbeLoop()
        mainWebView?.onPause()
        popupWebView?.onPause()
        super.onPause()
    }

    override fun onDestroy() {
        val spec = currentSpec
        cancelDownloadBannerTimer()
        cancelPendingWebPermissionRequest()
        releaseSessionViews()
        downloadExecutor.shutdownNow()
        probeExecutor.shutdownNow()
        AccountSessionCoordinator.detachActivity(this)
        if (!closingFromManager && isFinishing && spec != null) {
            AccountSessionCoordinator.emitActivityClosed(spec.switchSeq, spec.viewInstanceId)
        }
        super.onDestroy()
    }

    private fun dp(value: Int): Int {
        return TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            resources.displayMetrics,
        ).toInt()
    }

    private fun isDarkUi(): Boolean {
        val prefs = applicationContext.getSharedPreferences("musehub_ui_prefs", Context.MODE_PRIVATE)
        return if (prefs.contains("effective_dark")) {
            prefs.getBoolean("effective_dark", false)
        } else {
            (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) == android.content.res.Configuration.UI_MODE_NIGHT_YES
        }
    }

    private fun buildNativeHierarchy() {
        val dark = isDarkUi()
        val rootBg = Color.parseColor(if (dark) "#0F141F" else "#F7F7F7")
        val topBarBg = Color.parseColor(if (dark) "#151B28" else "#EDEDED")
        val titleColor = Color.parseColor(if (dark) "#F1F5F9" else "#191919")
        val btnTextColor = Color.parseColor(if (dark) "#E2E8F0" else "#191919")
        val popupBg = Color.parseColor(if (dark) "#0F141F" else "#FFFFFF")
        val popupHeaderBg = Color.parseColor(if (dark) "#151B28" else "#F2F5FA")
        val primaryTextColor = Color.parseColor(if (dark) "#F1F5F9" else "#111827")
        val bannerBg = Color.parseColor(if (dark) "#182133" else "#FFFFFF")
        val bannerStroke = Color.parseColor(if (dark) "#334155" else "#CBD5E1")

        val root = FrameLayout(this).apply {
            setBackgroundColor(rootBg)
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        val topBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(topBarBg)
            setPadding(dp(10), dp(6), dp(12), dp(6))
            minimumHeight = dp(52)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        backBtn = Button(this).apply {
            textSize = 13f
            isAllCaps = false
            setTextColor(btnTextColor)
            if (dark) {
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#1E293B"))
                    cornerRadius = dp(8).toFloat()
                }
            }
            setOnClickListener {
                if (popupWebView != null) {
                    destroyPopupWebView()
                } else {
                    returnToAccountList()
                }
            }
        }

        headerTitleView = TextView(this).apply {
            setTextColor(titleColor)
            textSize = 15f
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            setPadding(dp(10), 0, dp(10), 0)
            layoutParams = LinearLayout.LayoutParams(
                0,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                1f,
            )
        }

        refreshBtn = Button(this).apply {
            textSize = 13f
            isAllCaps = false
            setTextColor(btnTextColor)
            if (dark) {
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#1E293B"))
                    cornerRadius = dp(8).toFloat()
                }
            }
            setOnClickListener {
                val target = popupWebView ?: mainWebView
                if (target != null) {
                    if (target.url.isNullOrBlank()) {
                        currentSpec?.let { target.loadUrl(it.entryUrl) }
                    } else {
                        target.reload()
                    }
                }
            }
        }

        topBar.addView(backBtn)
        topBar.addView(headerTitleView)
        topBar.addView(refreshBtn)

        val contentFrame = FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f,
            )
        }

        loadingView = ProgressBar(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                dp(36),
                dp(36),
                Gravity.CENTER,
            )
        }

        mainWebContainer = FrameLayout(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        contentFrame.addView(loadingView)
        contentFrame.addView(mainWebContainer)
        column.addView(topBar)
        column.addView(contentFrame)

        popupOverlayRoot = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
            setBackgroundColor(popupBg)
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        val popupHeader = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setBackgroundColor(popupHeaderBg)
            setPadding(dp(12), dp(6), dp(10), dp(6))
            minimumHeight = dp(48)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        popupDomainLabel = TextView(this).apply {
            text = ""
            setTextColor(primaryTextColor)
            textSize = 13f
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
            layoutParams = LinearLayout.LayoutParams(
                0,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                1f,
            )
        }

        closePopupBtn = Button(this).apply {
            textSize = 12f
            isAllCaps = false
            setTextColor(btnTextColor)
            setOnClickListener {
                destroyPopupWebView()
            }
        }

        popupHeader.addView(popupDomainLabel)
        popupHeader.addView(closePopupBtn)

        val popupContentFrame = FrameLayout(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                0,
                1f,
            )
        }

        popupWebContainer = FrameLayout(this).apply {
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        popupLoadingView = ProgressBar(this).apply {
            visibility = View.GONE
            layoutParams = FrameLayout.LayoutParams(
                dp(36),
                dp(36),
                Gravity.CENTER,
            )
        }

        popupContentFrame.addView(popupWebContainer)
        popupContentFrame.addView(popupLoadingView)

        popupOverlayRoot.addView(popupHeader)
        popupOverlayRoot.addView(popupContentFrame)

        downloadBannerRoot = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(dp(12), dp(8), dp(8), dp(8))
            elevation = dp(6).toFloat()
            background = GradientDrawable().apply {
                setColor(bannerBg)
                cornerRadius = dp(12).toFloat()
                setStroke(dp(1), bannerStroke)
            }
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                Gravity.BOTTOM,
            ).apply {
                setMargins(dp(10), 0, dp(10), dp(10))
            }
        }

        downloadBannerText = TextView(this).apply {
            text = ""
            setTextColor(primaryTextColor)
            textSize = 12.5f
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            layoutParams = LinearLayout.LayoutParams(
                0,
                ViewGroup.LayoutParams.WRAP_CONTENT,
                1f,
            )
        }

        downloadOpenBtn = Button(this).apply {
            textSize = 12f
            isAllCaps = false
            visibility = View.GONE
            minWidth = 0
            minimumWidth = 0
            setPadding(dp(8), dp(4), dp(8), dp(4))
            setOnClickListener { openLastDownloadedFile() }
        }

        downloadDirBtn = Button(this).apply {
            textSize = 12f
            isAllCaps = false
            visibility = View.GONE
            minWidth = 0
            minimumWidth = 0
            setPadding(dp(8), dp(4), dp(8), dp(4))
            setOnClickListener { openDownloadsFolder() }
        }

        val closeBannerBtn = Button(this).apply {
            text = "✕"
            textSize = 12f
            isAllCaps = false
            minWidth = 0
            minimumWidth = 0
            setPadding(dp(6), dp(4), dp(6), dp(4))
            setOnClickListener { hideDownloadBanner() }
        }

        downloadBannerRoot.addView(downloadBannerText)
        downloadBannerRoot.addView(downloadOpenBtn)
        downloadBannerRoot.addView(downloadDirBtn)
        downloadBannerRoot.addView(closeBannerBtn)

        fullscreenContainer = FrameLayout(this).apply {
            visibility = View.GONE
            setBackgroundColor(Color.BLACK)
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        root.addView(column)
        root.addView(popupOverlayRoot)
        root.addView(downloadBannerRoot)
        root.addView(fullscreenContainer)
        ViewCompat.setOnApplyWindowInsetsListener(root) { _, insets ->
            val sysBars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            val ime = insets.getInsets(WindowInsetsCompat.Type.ime())
            val bottomInset = maxOf(sysBars.bottom, ime.bottom)
            topBar.minimumHeight = dp(52) + sysBars.top
            topBar.setPadding(
                dp(10) + sysBars.left,
                dp(6) + sysBars.top,
                dp(12) + sysBars.right,
                dp(6),
            )
            popupHeader.minimumHeight = dp(48) + sysBars.top
            popupHeader.setPadding(
                dp(12) + sysBars.left,
                dp(6) + sysBars.top,
                dp(10) + sysBars.right,
                dp(6),
            )
            contentFrame.setPadding(sysBars.left, 0, sysBars.right, bottomInset)
            popupContentFrame.setPadding(sysBars.left, 0, sysBars.right, bottomInset)
            val lp = downloadBannerRoot.layoutParams as FrameLayout.LayoutParams
            lp.setMargins(sysBars.left + dp(10), 0, sysBars.right + dp(10), bottomInset + dp(10))
            downloadBannerRoot.layoutParams = lp
            WindowInsetsCompat.CONSUMED
        }
        setContentView(root)
        ViewCompat.requestApplyInsets(root)
    }

    private fun supportsMultiProfile(): Boolean =
        WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)

    private fun supportsPageParking(): Boolean =
        supportsMultiProfile() && Build.VERSION.SDK_INT < 35

    private fun buildVaultUrls(spec: AndroidAccountSessionSpec): List<String> {
        val urls = ArrayList<String>(1 + spec.allowedHosts.size)
        urls.add(spec.entryUrl)
        for (h in spec.allowedHosts) {
            val clean = h.trim().trimStart('.').lowercase()
            if (clean.isNotEmpty() && !clean.startsWith("*")) {
                urls.add("https://$clean/")
            }
        }
        return urls
    }

    private fun snapshotSecureVaultIfNeeded(spec: AndroidAccountSessionSpec?, currentUrl: String? = null) {
        if (spec == null || supportsMultiProfile()) return
        val urls = buildVaultUrls(spec)
        val visited = listOfNotNull(currentUrl?.takeIf { it.isNotBlank() })
        SecureCookieVault.snapshotFromCookieManager(applicationContext, spec.uuid, urls, visited)
    }

    @SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
    fun bindSessionSpec(spec: AndroidAccountSessionSpec) {
        val hasMultiProfile = supportsMultiProfile()
        val canPark = supportsPageParking()
        releaseSessionViews(keepPage = canPark)

        currentSpec = spec
        activeSessionGeneration.incrementAndGet()
        mainInputEnabled = false
        isConnectorOAuthMain = false
        backBtn.text = AccountSessionLanguage.text("← Akun", "← Akun")
        refreshBtn.text = AccountSessionLanguage.text("Muat ulang", "Muat ulang")
        closePopupBtn.text = AccountSessionLanguage.text("Tutup", "Tutup")
        downloadOpenBtn.text = AccountSessionLanguage.text("Buka", "Buka")
        downloadDirBtn.text = AccountSessionLanguage.text("Unduhan", "Unduhan")
        headerTitleView.text = AccountSessionLanguage.text("Memverifikasi sesi…", "Memverifikasi sesi…")
        loadingView.visibility = View.VISIBLE

        val cached = if (canPark) RecentAccountPages.take(this, spec) else null
        var wv: WebView? = cached
        try {
            val created = wv ?: if (canPark) {
                WebView(MutableContextWrapper(applicationContext))
            } else {
                WebView(this)
            }
            wv = created
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                runCatching {
                    created.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
                }
            }
            if (hasMultiProfile) {
                if (cached == null) WebViewCompat.setProfile(created, spec.uuid)
                val actualProfile = WebViewCompat.getProfile(created).name
                if (actualProfile != spec.uuid) {
                    runCatching { created.destroy() }
                    AccountSessionCoordinator.emitSessionFailed(
                        spec.switchSeq,
                        spec.viewInstanceId,
                        AccountSessionLanguage.text("Verifikasi profil WebView Android gagal", "Verifikasi profil WebView Android gagal",
                        ),
                    )
                    closingFromManager = true
                    finish()
                    return
                }
            }

            (created.context as? MutableContextWrapper)?.baseContext = this
            created.visibility = View.INVISIBLE
            created.isFocusable = false
            created.isFocusableInTouchMode = false
            created.setOnTouchListener { _, event ->
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN) {
                lastUserTouchMs = android.os.SystemClock.elapsedRealtime()
            }
            !mainInputEnabled
        }

            configureAccountWebView(
                wv = created,
                spec = spec,
                supportMultipleWindows = true,
                applyInitialSettings = cached == null,
                isPopup = false,
            )

            var mainLoadFailed = false
            created.webViewClient = object : WebViewClient() {
                override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                    if (view !== mainWebView || currentSpec !== spec) return
                    mainLoadFailed = false
                    committedAuthority = null
                    spec.timezoneInitScript?.takeIf { it.isNotBlank() }?.let { tzScript ->
                        runCatching { view.evaluateJavascript(tzScript, null) }
                    }
                }

                override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                    if (view === mainWebView && currentSpec === spec && request.isForMainFrame) {
                        mainLoadFailed = true
                        committedAuthority = null
                    }
                }

                override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) {
                    if (view === mainWebView && currentSpec === spec && request.isForMainFrame) {
                        mainLoadFailed = true
                        committedAuthority = null
                    }
                }

                override fun shouldOverrideUrlLoading(
                    view: WebView,
                    request: WebResourceRequest,
                ): Boolean {
                    if (tryHandleOAuthCallbackUri(spec, request.url)) {
                        return true
                    }
                    val scheme = request.url?.scheme?.lowercase() ?: ""
                    if (scheme !in setOf("http", "https", "about", "blob", "data")) {
                        return true
                    }
                    if (!request.isForMainFrame) {
                        return false
                    }
                    if (!ownsMainView(view, spec)) return true
                    return decideMainFrameOverride(view, spec, request, isPopup = false)
                }

                override fun onPageCommitVisible(view: WebView, url: String) {
                    if (!ownsMainView(view, spec)) return
                    val boundOk = if (supportsMultiProfile()) {
                        runCatching { WebViewCompat.getProfile(view).name }.getOrDefault("") == spec.uuid
                    } else {
                        SecureCookieVault.activeUuid(applicationContext) == spec.uuid
                    }
                    val uri = Uri.parse(url)
                    if (!boundOk ||
                        !AccountSessionCoordinator.hostMatchesAllowed(uri, spec.allowedHosts)
                    ) {
                        AccountSessionCoordinator.emitSessionFailed(
                            spec.switchSeq,
                            spec.viewInstanceId,
                            AccountSessionLanguage.text("Pemeriksaan asal halaman utama atau kepemilikan profil gagal", "Pemeriksaan asal halaman utama atau kepemilikan profil gagal",
                            ),
                        )
                        closeAndFinishFromManager()
                        return
                    }

                    committedAuthority = if (mainLoadFailed) null else uri.encodedAuthority
                    AccountSessionCoordinator.emitPageCommitVisible(spec, url)
                }

                override fun onPageFinished(view: WebView, url: String?) {
                    if (!ownsMainView(view, spec)) return
                    runCatching { view.evaluateJavascript(BLOB_DOWNLOAD_INIT_SCRIPT, null) }
                    snapshotSecureVaultIfNeeded(spec, url)
                    val runnable = identityProbeRunnable
                    if (runnable != null && mainInputEnabled &&
                        lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) &&
                        !probeAwaitingConfirm
                    ) {
                        uiHandler.removeCallbacks(runnable)
                        uiHandler.post(runnable)
                    }
                }

                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                    if (view === mainWebView && currentSpec === spec) {
                        runCatching { mainWebContainer.removeView(view) }
                        runCatching { view.destroy() }
                        mainWebView = null
                        AccountSessionCoordinator.emitSessionFailed(
                            spec.switchSeq,
                            spec.viewInstanceId,
                            AccountSessionLanguage.text("Halaman akun diambil alih sistem. Buka lagi ya.", "Halaman akun diambil alih sistem. Buka lagi ya.",
                            ),
                        )
                        closeAndFinishFromManager(keepPage = false)
                    }
                    return true
                }
            }

            created.webChromeClient = object : WebChromeClient() {
                override fun onCreateWindow(
                    view: WebView,
                    isDialog: Boolean,
                    isUserGesture: Boolean,
                    resultMsg: Message?,
                ): Boolean {
                    if (resultMsg == null || !ownsMainView(view, spec)) {
                        return false
                    }
                    if (popupWebView != null) {
                        destroyPopupWebView()
                    }
                    return createBoundAuthPopup(spec, resultMsg)
                }

                override fun onPermissionRequest(request: PermissionRequest) {
                    uiHandler.post { handleWebPermissionRequest(request) }
                }

                override fun onPermissionRequestCanceled(request: PermissionRequest) {
                    if (pendingWebPermissionRequest === request) {
                        pendingWebPermissionRequest = null
                        pendingWebPermissionAllowedResources = null
                    }
                }

                override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
                    if (view == null) {
                        callback?.onCustomViewHidden()
                        return
                    }
                    hideFullscreenCustomView()
                    customView = view
                    customViewCallback = callback
                    fullscreenContainer.removeAllViews()
                    fullscreenContainer.addView(
                        view,
                        FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.MATCH_PARENT,
                            ViewGroup.LayoutParams.MATCH_PARENT,
                        ),
                    )
                    fullscreenContainer.visibility = View.VISIBLE
                }

                override fun onHideCustomView() {
                    hideFullscreenCustomView()
                }

                override fun onShowFileChooser(
                    webView: WebView,
                    filePathCallback: ValueCallback<Array<Uri>>,
                    fileChooserParams: FileChooserParams?,
                ): Boolean {
                    if (!ownsMainView(webView, spec)) {
                        filePathCallback.onReceiveValue(null)
                        return true
                    }
                    cancelPendingFileChooser()
                    pendingFilePathCallback = filePathCallback
                    val allowMultiple = fileChooserParams?.mode == FileChooserParams.MODE_OPEN_MULTIPLE
                    val primaryIntent = runCatching {
                        fileChooserParams?.createIntent()?.apply {
                            if (allowMultiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                        }
                    }.getOrNull()
                    if (primaryIntent != null && runCatching { fileChooserLauncher.launch(primaryIntent) }.isSuccess) {
                        return true
                    }
                    val fallbackIntent = Intent(Intent.ACTION_GET_CONTENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = "*/*"
                        if (allowMultiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                    }
                    if (runCatching { fileChooserLauncher.launch(fallbackIntent) }.isSuccess) {
                        return true
                    }
                    cancelPendingFileChooser()
                    return false
                }
            }

            mainWebView = created
            mainWebContainer.addView(
                created,
                FrameLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                ),
            )
            val restoredUrl = cached?.url
            val startNavigation = {
                run {
                    if (isDestroyed || isFinishing || !ownsMainView(created, spec)) return@run
                    if (restoredUrl == null) {
                        created.loadUrl(spec.entryUrl)
                    } else {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                            created.setRendererPriorityPolicy(WebView.RENDERER_PRIORITY_IMPORTANT, false)
                        }
                        created.onResume()
                        spec.timezoneInitScript?.takeIf { it.isNotBlank() }?.let { tzScript ->
                            created.evaluateJavascript(tzScript, null)
                        }
                        committedAuthority = Uri.parse(restoredUrl).encodedAuthority
                        AccountSessionCoordinator.emitPageCommitVisible(spec, restoredUrl)
                    }
                }
            }
            if (hasMultiProfile) {
                startNavigation()
            } else {
                SecureCookieVault.switchToProfile(applicationContext, spec.uuid, buildVaultUrls(spec)) {
                    if (!isDestroyed && !isFinishing && ownsMainView(created, spec)) {
                        startNavigation()
                    }
                }
            }
        } catch (t: Throwable) {
            mainWebView = null
            mainWebContainer.removeAllViews()
            runCatching { wv?.destroy() }
            val detail = t.message ?: t.javaClass.simpleName
            AccountSessionCoordinator.emitSessionFailed(
                spec.switchSeq,
                spec.viewInstanceId,
                AccountSessionLanguage.text("Gagal membuka sesi WebView Android: $detail", "Gagal membuka sesi WebView Android: $detail",
                ),
            )
            closingFromManager = true
            finish()
            return
        }
    }

    private fun ownsMainView(view: WebView, spec: AndroidAccountSessionSpec) =
        view === mainWebView && currentSpec === spec &&
            AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)

    @SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
    private fun createBoundAuthPopup(
        spec: AndroidAccountSessionSpec,
        resultMsg: Message,
    ): Boolean {
        if (popupWebView != null) {
            destroyPopupWebView()
        }
        val popup = WebView(this)
        if (supportsMultiProfile()) {
            try {
                WebViewCompat.setProfile(popup, spec.uuid)
                if (WebViewCompat.getProfile(popup).name != spec.uuid) {
                    popup.destroy()
                    return false
                }
            } catch (ignored: Throwable) {
                popup.destroy()
                return false
            }
        }

        popupCommitted = false
        popupInputEnabled = false
        popup.visibility = View.INVISIBLE
        popup.isFocusable = false
        popup.isFocusableInTouchMode = false
        popup.setOnTouchListener { _, event ->
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN) {
                lastUserTouchMs = android.os.SystemClock.elapsedRealtime()
            }
            !popupInputEnabled
        }

        configureAccountWebView(
            wv = popup,
            spec = spec,
            supportMultipleWindows = false,
            applyInitialSettings = true,
            isPopup = true,
        )

        popup.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(
                view: WebView,
                request: WebResourceRequest,
            ): Boolean {
                if (tryHandleOAuthCallbackUri(spec, request.url)) {
                    return true
                }
                val scheme = request.url?.scheme?.lowercase() ?: ""
                if (scheme !in setOf("http", "https", "about", "blob", "data")) {
                    return true
                }
                if (!request.isForMainFrame) {
                    return false
                }
                if (view !== popupWebView || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    return true
                }
                return decideMainFrameOverride(view, spec, request, isPopup = true)
            }

            override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
                if (view !== popupWebView || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    return
                }
                spec.timezoneInitScript?.takeIf { it.isNotBlank() }?.let { tzScript ->
                    view.evaluateJavascript(tzScript, null)
                }
                if (!url.isNullOrBlank() && url != "about:blank") {
                    val uri = Uri.parse(url)
                    val connectorAllowed = spec.providerId == "muse" && isConnectorOAuthPopup
                    if (AccountSessionCoordinator.hostMatchesAllowed(uri, spec.allowedHosts) || connectorAllowed) {
                        popupDomainLabel.text = uri.host?.takeIf { it.isNotBlank() }?.let { "$it" }
                            ?: AccountSessionLanguage.text("Memuat…", "Memuat…")
                        popupOverlayRoot.visibility = View.VISIBLE
                        popupLoadingView.visibility = View.VISIBLE
                        view.visibility = View.VISIBLE
                    }
                }
            }

            override fun onPageCommitVisible(view: WebView, url: String) {
                if (view !== popupWebView || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    return
                }
                if (url == "about:blank") {
                    return
                }
                val boundOk = if (supportsMultiProfile()) {
                    runCatching { WebViewCompat.getProfile(view).name }.getOrDefault("") == spec.uuid
                } else {
                    SecureCookieVault.activeUuid(applicationContext) == spec.uuid
                }
                val uri = Uri.parse(url)
                val connectorAllowed = spec.providerId == "muse" && isConnectorOAuthPopup
                if (!boundOk ||
                    (!AccountSessionCoordinator.hostMatchesAllowed(uri, spec.allowedHosts) && !connectorAllowed)
                ) {
                    destroyPopupWebView()
                    return
                }
                val host = uri.host.orEmpty()
                popupCommitted = true
                popupLoadingView.visibility = View.GONE
                popupDomainLabel.text = if (host.isNotEmpty()) "$host" else ""
                popupOverlayRoot.visibility = View.VISIBLE
                view.visibility = View.VISIBLE
                view.isFocusable = true
                view.isFocusableInTouchMode = true
                popupInputEnabled = true
            }

            override fun onPageFinished(view: WebView, url: String?) {
                if (view !== popupWebView || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    return
                }
                runCatching { view.evaluateJavascript(BLOB_DOWNLOAD_INIT_SCRIPT, null) }
                if (popupCommitted) {
                    popupLoadingView.visibility = View.GONE
                } else if (url == "about:blank") {
                    uiHandler.postDelayed({
                        if (view !== popupWebView || popupCommitted ||
                            !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)
                        ) {
                            return@postDelayed
                        }
                        runCatching {
                            view.evaluateJavascript("Boolean(document.body && document.body.children.length > 0)") { res ->
                                if (view !== popupWebView || popupCommitted ||
                                    !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)
                                ) {
                                    return@evaluateJavascript
                                }
                                if (res == "true") {
                                    popupCommitted = true
                                    popupLoadingView.visibility = View.GONE
                                    popupOverlayRoot.visibility = View.VISIBLE
                                    view.visibility = View.VISIBLE
                                    view.isFocusable = true
                                    view.isFocusableInTouchMode = true
                                    popupInputEnabled = true
                                }
                            }
                        }
                    }, 600L)
                }
            }

            override fun onReceivedError(
                view: WebView,
                request: WebResourceRequest,
                error: WebResourceError,
            ) {
                if (view === popupWebView && request.isForMainFrame) {
                    popupLoadingView.visibility = View.GONE
                    if (!popupCommitted) {
                        destroyPopupWebView()
                    }
                }
            }

            override fun onReceivedHttpError(
                view: WebView,
                request: WebResourceRequest,
                errorResponse: WebResourceResponse,
            ) {
                if (view === popupWebView && request.isForMainFrame) {
                    popupLoadingView.visibility = View.GONE
                    if (!popupCommitted && popupOverlayRoot.visibility != View.VISIBLE && errorResponse.statusCode >= 400) {
                        destroyPopupWebView()
                    }
                }
            }

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (view === popupWebView) destroyPopupWebView()
                return true
            }
        }

        popup.webChromeClient = object : WebChromeClient() {
            override fun onCloseWindow(window: WebView?) {
                if (window === popupWebView) destroyPopupWebView()
            }

            override fun onPermissionRequest(request: PermissionRequest) {
                uiHandler.post { handleWebPermissionRequest(request) }
            }

            override fun onPermissionRequestCanceled(request: PermissionRequest) {
                if (pendingWebPermissionRequest === request) {
                    pendingWebPermissionRequest = null
                    pendingWebPermissionAllowedResources = null
                }
            }

            override fun onShowCustomView(view: View?, callback: CustomViewCallback?) {
                if (view == null) {
                    callback?.onCustomViewHidden()
                    return
                }
                hideFullscreenCustomView()
                customView = view
                customViewCallback = callback
                fullscreenContainer.removeAllViews()
                fullscreenContainer.addView(
                    view,
                    FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                    ),
                )
                fullscreenContainer.visibility = View.VISIBLE
            }

            override fun onHideCustomView() {
                hideFullscreenCustomView()
            }

            override fun onShowFileChooser(
                webView: WebView,
                filePathCallback: ValueCallback<Array<Uri>>,
                fileChooserParams: FileChooserParams?,
            ): Boolean {
                if (webView !== popupWebView || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    filePathCallback.onReceiveValue(null)
                    return true
                }
                cancelPendingFileChooser()
                pendingFilePathCallback = filePathCallback
                val allowMultiple = fileChooserParams?.mode == FileChooserParams.MODE_OPEN_MULTIPLE
                val primaryIntent = runCatching {
                    fileChooserParams?.createIntent()?.apply {
                        if (allowMultiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                    }
                }.getOrNull()
                if (primaryIntent != null && runCatching { fileChooserLauncher.launch(primaryIntent) }.isSuccess) {
                    return true
                }
                val fallbackIntent = Intent(Intent.ACTION_GET_CONTENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                    if (allowMultiple) putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
                }
                if (runCatching { fileChooserLauncher.launch(fallbackIntent) }.isSuccess) {
                    return true
                }
                cancelPendingFileChooser()
                return false
            }
        }

        popupWebView = popup
        popupDomainLabel.text = ""
        popupOverlayRoot.visibility = View.GONE
        popupWebContainer.removeAllViews()
        popupWebContainer.addView(
            popup,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            ),
        )

        val transport = resultMsg.obj as? WebView.WebViewTransport ?: run {
            destroyPopupWebView()
            return false
        }
        transport.webView = popup
        resultMsg.sendToTarget()
        return true
    }

    fun revealCommittedSession(switchSeq: Long, viewInstanceId: Long, title: String) {
        val spec = currentSpec ?: return
        if (spec.switchSeq != switchSeq || spec.viewInstanceId != viewInstanceId) {
            return
        }
        val wv = mainWebView ?: return
        headerTitleView.text = AccountSessionLanguage.localizeTitle(title)
        loadingView.visibility = View.GONE
        wv.visibility = View.VISIBLE
        wv.isFocusable = true
        wv.isFocusableInTouchMode = true
        mainInputEnabled = true
        if (lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED)) startIdentityProbeLoop(spec)
    }

    private fun stopIdentityProbeLoop() {
        identityProbeRunnable?.let { uiHandler.removeCallbacks(it) }
        identityProbeRunnable = null
        probeAwaitingConfirm = false
    }

    private data class ProbeData(
        val auth: Boolean,
        val loggedOut: Boolean,
        val typed: String,
        val email: String,
        val avatar: String,
        val quotaText: String,
        val quotaPct: Int?,
        val quotaDetailJson: String,
    )

    private fun buildProbeScript(spec: AndroidAccountSessionSpec): String {
        val isCustom = spec.providerId != "muse"
        if (!isCustom) return IDENTITY_PROBE_SCRIPT
        val customHost = runCatching { Uri.parse(spec.entryUrl).host?.lowercase().orEmpty() }.getOrDefault("")
        return "window.__musehubIsCustom = true; window.__musehubCustomHost = ${JSONObject.quote(customHost)};\n$IDENTITY_PROBE_SCRIPT"
    }

    private fun startIdentityProbeLoop(spec: AndroidAccountSessionSpec) {
        stopIdentityProbeLoop()
        val probeScript = buildProbeScript(spec)
        var consecutiveLoggedOut = 0
        var loggedOutReported = false
        val task = object : Runnable {
            override fun run() {
                if (!AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
                    stopIdentityProbeLoop()
                    return
                }
                val popup = popupWebView
                runCatching {
                    popup?.evaluateJavascript(probeScript) { raw ->
                        if (identityProbeRunnable !== this || popup !== popupWebView ||
                            !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) return@evaluateJavascript
                        parseProbeOutput(raw)?.let { parsed ->
                            if (parsed.typed.isNotEmpty()) {
                                capturedIdentityHint = parsed.typed
                            }
                        }
                    }
                }
                runCatching {
                    mainWebView?.evaluateJavascript(probeScript) { raw ->
                    if (identityProbeRunnable !== this ||
                        !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) return@evaluateJavascript
                    val parsed = parseProbeOutput(raw)
                    if (parsed != null) {
                        if (parsed.typed.isNotEmpty()) {
                            capturedIdentityHint = parsed.typed
                        }
                        if (parsed.auth) {
                            consecutiveLoggedOut = 0
                            probeAwaitingConfirm = false
                            loggedOutReported = false
                            val resolved = parsed.email.ifEmpty { capturedIdentityHint.orEmpty() }
                            AccountSessionCoordinator.emitIdentityDetected(
                                spec,
                                resolved,
                                parsed.avatar.ifEmpty { null },
                                parsed.quotaText.ifEmpty { null },
                                parsed.quotaPct,
                                parsed.quotaDetailJson.ifEmpty { null },
                            )
                        } else if (parsed.loggedOut) {
                            consecutiveLoggedOut += 1
                            if (consecutiveLoggedOut == 1) {
                                probeAwaitingConfirm = true
                                uiHandler.removeCallbacks(this)
                                uiHandler.postDelayed(this, 350L)
                            } else if (consecutiveLoggedOut >= 2 && !loggedOutReported) {
                                probeAwaitingConfirm = false
                                loggedOutReported = true
                                AccountSessionCoordinator.emitSessionLoggedOut(spec)
                            } else {
                                probeAwaitingConfirm = false
                            }
                        } else {
                            consecutiveLoggedOut = 0
                            probeAwaitingConfirm = false
                        }
                    }
                }
                }
                uiHandler.postDelayed(this, 4500L)
            }
        }
        identityProbeRunnable = task
        uiHandler.postDelayed(task, 250L)
    }

    private fun parseProbeOutput(raw: String?): ProbeData? {
        if (raw.isNullOrBlank() || raw == "null") return null
        return try {
            val decoded = org.json.JSONTokener(raw).nextValue() as? String ?: return null
            val obj = JSONObject(decoded)
            val pctRaw = obj.optInt("quotaPct", -1)
            ProbeData(
                auth = obj.optBoolean("auth", false),
                loggedOut = obj.optBoolean("loggedOut", false),
                typed = obj.optString("typed", ""),
                email = obj.optString("email", ""),
                avatar = obj.optString("avatar", ""),
                quotaText = obj.optString("quotaText", ""),
                quotaPct = if (pctRaw in 0..100) pctRaw else null,
                quotaDetailJson = obj.optString("quotaDetail", ""),
            )
        } catch (ignored: Throwable) {
            null
        }
    }

    fun closeAndFinishFromManager(keepPage: Boolean = false) {
        closingFromManager = true
        releaseSessionViews(keepPage)
        if (!isFinishing) {
            finish()
        }
    }

    private fun returnToAccountList() {
        val spec = currentSpec
        closingFromManager = true
        releaseSessionViews(keepPage = true)
        if (spec != null) {
            AccountSessionCoordinator.emitActivityClosed(spec.switchSeq, spec.viewInstanceId)
        }
        finish()
    }

    private fun cancelPendingFileChooser() {
        pendingFilePathCallback?.onReceiveValue(null)
        pendingFilePathCallback = null
    }

    private fun cancelPendingWebPermissionRequest() {
        pendingWebPermissionRequest?.let { req ->
            runCatching { req.deny() }
        }
        pendingWebPermissionRequest = null
        pendingWebPermissionAllowedResources = null
    }

    private fun hideFullscreenCustomView() {
        val view = customView ?: return
        val cb = customViewCallback
        customView = null
        customViewCallback = null
        fullscreenContainer.removeView(view)
        fullscreenContainer.visibility = View.GONE
        runCatching { cb?.onCustomViewHidden() }
    }

    private fun isMuseConnectorOAuthUrl(uri: Uri?): Boolean {
        if (uri == null || !uri.scheme.equals("https", ignoreCase = true)) return false
        val host = uri.host?.lowercase() ?: return false
        if (host == "accounts.google.com" || host.endsWith(".accounts.google.com")) return false
        val keys = runCatching { uri.queryParameterNames }.getOrNull().orEmpty()
        if ((keys.contains("client_id") && keys.any { it in setOf("redirect_uri", "response_type", "scope", "state") }) ||
            (keys.contains("response_type") && keys.contains("redirect_uri"))
        ) {
            return true
        }
        val path = uri.path?.lowercase() ?: ""
        val oauthPaths = listOf(
            "/oauth", "/authorize", "/consent", "/connect/", "/connectors/", "/mcp/oauth",
            "/sso", "/login/oauth", "/dialog/oauth", "/installations", "/login/device",
            "/sessions/two-factor", "/sessions/verified-device",
        )
        if (oauthPaths.any { path.contains(it) }) return true
        return false
    }

    private fun destroyPopupWebView() {
        val popup = popupWebView
        popupWebView = null
        popupCommitted = false
        popupInputEnabled = false
        isConnectorOAuthPopup = false
        popupLoadingView.visibility = View.GONE
        popupOverlayRoot.visibility = View.GONE
        popupDomainLabel.text = ""
        popupWebContainer.removeAllViews()
        popup?.setDownloadListener(null)
        popup?.removeJavascriptInterface(ANDROID_DOWNLOAD_BRIDGE_NAME)
        popup?.destroy()
    }

    private fun releaseSessionViews(keepPage: Boolean = false) {
        val spec = currentSpec
        val view = mainWebView
        snapshotSecureVaultIfNeeded(spec, view?.url)
        val retain = keepPage && supportsPageParking() && mainInputEnabled &&
            popupWebView == null && committedAuthority != null &&
            view?.url?.let(Uri::parse)?.encodedAuthority == committedAuthority
        activeSessionGeneration.incrementAndGet()
        cancelAllBlobTransfers()
        mainWebView = null
        currentSpec = null
        committedAuthority = null
        stopIdentityProbeLoop()
        cancelPendingFileChooser()
        cancelPendingWebPermissionRequest()
        hideFullscreenCustomView()
        capturedIdentityHint = null
        mainInputEnabled = false
        destroyPopupWebView()
        mainWebContainer.removeAllViews()
        if (view == null) return
        view.setDownloadListener(null)
        view.removeJavascriptInterface(ANDROID_DOWNLOAD_BRIDGE_NAME)
        if (retain && spec != null) {
            runCatching { view.stopLoading() }
            view.visibility = View.INVISIBLE
            view.clearFocus()
            view.setOnTouchListener(null)
            view.setOnLongClickListener(null)
            view.webChromeClient = null
            RecentAccountPages.park(view, spec)
        } else {
            runCatching { view.stopLoading() }
            runCatching { view.onPause() }
            runCatching { view.webChromeClient = null }
            runCatching { view.webViewClient = WebViewClient() }
            runCatching { view.destroy() }
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun configureAccountWebView(
        wv: WebView,
        spec: AndroidAccountSessionSpec,
        supportMultipleWindows: Boolean,
        applyInitialSettings: Boolean,
        isPopup: Boolean,
    ) {
        runCatching {
            val cm = if (supportsMultiProfile()) {
                WebViewCompat.getProfile(wv).cookieManager
            } else {
                android.webkit.CookieManager.getInstance()
            }
            cm.setAcceptCookie(true)
            cm.setAcceptThirdPartyCookies(wv, true)
        }
        if (applyInitialSettings) {
            wv.settings.apply {
                javaScriptEnabled = true
                domStorageEnabled = true
                databaseEnabled = true
                setSupportMultipleWindows(supportMultipleWindows)
                javaScriptCanOpenWindowsAutomatically = true
                allowFileAccess = false
                allowContentAccess = false
                mediaPlaybackRequiresUserGesture = false
                useWideViewPort = true
                loadWithOverviewMode = true
                mixedContentMode = WebSettings.MIXED_CONTENT_COMPATIBILITY_MODE
                val cleanUa = sanitizeAndroidUserAgent(userAgentString)
                if (cleanUa != userAgentString) {
                    userAgentString = cleanUa
                }
            }
            if (!isPopup && WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
                runCatching {
                    WebViewCompat.addDocumentStartJavaScript(
                        wv,
                        QUOTA_HOOK_INIT_SCRIPT,
                        setOf(
                            "https://muse.ai",
                            "https://*.muse.ai",
                        ),
                    )
                }
            }
            if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
                // Hook download hanya di origin yang diizinkan, bukan "*":
                // halaman eksternal tidak perlu (dan tidak boleh) memasang
                // penangkap klik unduhan. Objek bridge-nya sendiri tetap
                // terekspos ke semua frame — addJavascriptInterface tidak
                // punya API pembatas origin/frame; mitigasinya
                // directCallAllowed() + token blob, lihat di bawah.
                val originRules = if (spec.allowedHosts.any { it.trim() == "*" }) {
                    setOf("*")
                } else {
                    val rules = LinkedHashSet<String>()
                    for (h in spec.allowedHosts) {
                        val clean = h.trim().trimStart('.').lowercase()
                        if (clean.isEmpty() || clean.contains('/') ||
                            clean.contains(' ') || clean.contains(':')
                        ) {
                            continue
                        }
                        rules.add("https://$clean")
                        rules.add("https://*.$clean")
                    }
                    rules
                }
                if (originRules.isNotEmpty()) {
                    runCatching {
                        WebViewCompat.addDocumentStartJavaScript(wv, BLOB_DOWNLOAD_INIT_SCRIPT, originRules)
                    }
                }
            }
            spec.timezoneInitScript?.takeIf { it.isNotBlank() }?.let { tzScript ->
                if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
                    runCatching {
                        WebViewCompat.addDocumentStartJavaScript(
                            wv,
                            tzScript,
                            setOf("*"),
                        )
                    }
                }
            }
        }
        wv.addJavascriptInterface(blobBridge, ANDROID_DOWNLOAD_BRIDGE_NAME)
        wv.setDownloadListener(DownloadListener { url, userAgent, contentDisposition, mimeType, _ ->
            handleDownloadRequest(wv, spec, url, userAgent, contentDisposition, mimeType, isPopup)
        })
        wv.setOnLongClickListener {
            val hit = wv.hitTestResult
            val extra = hit.extra?.trim().orEmpty()
            val isImageHit = (hit.type == WebView.HitTestResult.IMAGE_TYPE ||
                hit.type == WebView.HitTestResult.SRC_IMAGE_ANCHOR_TYPE) &&
                (extra.startsWith("https://", ignoreCase = true) ||
                    extra.startsWith("http://", ignoreCase = true) ||
                    extra.startsWith("data:", ignoreCase = true) ||
                    extra.startsWith("blob:", ignoreCase = true))
            if (!isImageHit || isFinishing || isDestroyed) {
                return@setOnLongClickListener false
            }
            AlertDialog.Builder(this)
                .setItems(arrayOf(AccountSessionLanguage.text("Simpan gambar", "Simpan gambar"))) { _, _ ->
                    if (currentSpec !== spec || isFinishing || isDestroyed) return@setItems
                    val ua = runCatching { wv.settings.userAgentString }.getOrNull()
                    handleDownloadRequest(wv, spec, extra, ua, null, null, isPopup)
                }
                .show()
            true
        }
    }

    private fun handleWebPermissionRequest(request: PermissionRequest) {
        val spec = currentSpec
        if (spec == null || isFinishing || isDestroyed) {
            runCatching { request.deny() }
            return
        }
        val originTrusted = AccountSessionCoordinator.hostMatchesAllowed(request.origin, spec.allowedHosts)
        val requested = request.resources ?: emptyArray()
        val targetResources = ArrayList<String>()
        for (res in requested) {
            when (res) {
                PermissionRequest.RESOURCE_PROTECTED_MEDIA_ID -> targetResources.add(res)
                PermissionRequest.RESOURCE_AUDIO_CAPTURE,
                PermissionRequest.RESOURCE_VIDEO_CAPTURE -> {
                    if (originTrusted) targetResources.add(res)
                }
            }
        }
        if (targetResources.isEmpty()) {
            runCatching { request.deny() }
            return
        }
        val missingPerms = ArrayList<String>()
        if (PermissionRequest.RESOURCE_AUDIO_CAPTURE in targetResources &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED
        ) {
            missingPerms.add(Manifest.permission.RECORD_AUDIO)
        }
        if (PermissionRequest.RESOURCE_VIDEO_CAPTURE in targetResources &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED
        ) {
            missingPerms.add(Manifest.permission.CAMERA)
        }
        if (missingPerms.isEmpty()) {
            runCatching { request.grant(targetResources.toTypedArray()) }
                .onFailure { runCatching { request.deny() } }
            return
        }
        cancelPendingWebPermissionRequest()
        pendingWebPermissionRequest = request
        pendingWebPermissionAllowedResources = targetResources.toTypedArray()
        mediaPermissionLauncher.launch(missingPerms.toTypedArray())
    }

    private fun tryHandleOAuthCallbackUri(spec: AndroidAccountSessionSpec, uri: Uri?): Boolean {
        if (uri == null) return false
        val scheme = uri.scheme?.lowercase() ?: return false
        val resolvedUrl = when (scheme) {
            "musehub" -> uri.toString().trim()
            "intent" -> runCatching {
                val parsed = Intent.parseUri(uri.toString(), Intent.URI_INTENT_SCHEME)
                val target = parsed.dataString?.trim().orEmpty()
                val targetScheme = parsed.data?.scheme?.lowercase() ?: ""
                if (targetScheme == "musehub") target else ""
            }.getOrDefault("")
            else -> ""
        }
        if (resolvedUrl.isEmpty()) return false
        AccountSessionCoordinator.emitOAuthCallback(applicationContext, resolvedUrl)
        return true
    }

    private fun decideMainFrameOverride(
        view: WebView,
        spec: AndroidAccountSessionSpec,
        request: WebResourceRequest,
        isPopup: Boolean,
    ): Boolean {
        val uri = request.url
        val raw = uri.toString()
        if (isPopup && raw == "about:blank") {
            return false
        }
        if (raw == "about:srcdoc") {
            return false
        }
        if (raw.startsWith("blob:", ignoreCase = true)) {
            val innerUri = runCatching { Uri.parse(raw.substring(5)) }.getOrNull()
            val allowed = AccountSessionCoordinator.hostMatchesAllowed(innerUri, spec.allowedHosts)
            if (allowed) {
                handleDownloadRequest(view, spec, raw, null, null, null, isPopup)
            } else if (isPopup) {
                destroyPopupWebView()
            }
            return true
        }
        if (AccountSessionCoordinator.isGoogleOAuthHost(uri) && !spec.allowedHosts.any { it == "*" }) {
            if (isPopup) destroyPopupWebView()
            AccountSessionCoordinator.emitExternalAuthUnavailable(
                spec.switchSeq,
                spec.viewInstanceId,
                AccountSessionLanguage.text("OAuth Google butuh browser sistem. Masuk dengan email/nomor HP atau impor cookie di Pengaturan Akun.", "OAuth Google butuh browser sistem. Masuk dengan email/nomor HP atau impor cookie di Pengaturan Akun.",
                ),
                raw,
            )
            return true
        }
        val allowed = AccountSessionCoordinator.hostMatchesAllowed(uri, spec.allowedHosts)
        if (allowed && !isPopup) {
            isConnectorOAuthMain = false
        }
        if (!allowed && spec.providerId == "muse" && uri.scheme.equals("https", ignoreCase = true)) {
            if ((isPopup && isConnectorOAuthPopup) || (!isPopup && isConnectorOAuthMain) || isMuseConnectorOAuthUrl(uri)) {
                if (isPopup) isConnectorOAuthPopup = true else isConnectorOAuthMain = true
                return false
            }
        }
        val isHttpExternal = !allowed && (uri.scheme.equals("http", ignoreCase = true) || uri.scheme.equals("https", ignoreCase = true))
        val userInitiatedExternal = isHttpExternal && (request.hasGesture() || isPopup)
        val downloadHint = shouldInterceptUrlAsDownload(uri, checkExtension = request.isRedirect || !allowed || isPopup)
        val sourceUrl = if (isPopup && !popupCommitted) mainWebView?.url else view.url
        val probeAttachment = !allowed && !downloadHint && uri.scheme.equals("https", ignoreCase = true) &&
            request.method == "GET" && (request.hasGesture() || request.isRedirect || isPopup) &&
            AccountSessionCoordinator.hostMatchesAllowed(sourceUrl?.let(Uri::parse), spec.allowedHosts)
        if (downloadHint || probeAttachment) {
            handleDownloadRequest(
                view = view,
                spec = spec,
                url = raw,
                userAgent = view.settings.userAgentString,
                contentDisposition = null,
                mimeType = null,
                isPopup = isPopup,
                probeAttachment = probeAttachment,
                openExternalOnNonAttachment = probeAttachment && userInitiatedExternal,
            )
            return true
        }
        if (userInitiatedExternal) {
            if (isPopup) {
                destroyPopupWebView()
            }
            openExternalBrowserFromPage(raw)
            return true
        }
        if (!allowed && isPopup) {
            destroyPopupWebView()
        }
        return !allowed
    }

    private fun openExternalBrowserFromPage(rawUrl: String) {
        if (isFinishing || isDestroyed) return
        ExternalBrowserLauncher.open(this, rawUrl).onFailure { t ->
            Toast.makeText(
                this,
                t.message ?: AccountSessionLanguage.text("Gagal membuka URL di browser sistem", "Gagal membuka URL di browser sistem"),
                Toast.LENGTH_SHORT,
            ).show()
        }
    }

    private fun handleDownloadRequest(
        view: WebView,
        spec: AndroidAccountSessionSpec,
        url: String?,
        userAgent: String?,
        contentDisposition: String?,
        mimeType: String?,
        isPopup: Boolean,
        probeAttachment: Boolean = false,
        openExternalOnNonAttachment: Boolean = false,
    ) {
        if (url.isNullOrBlank()) return
        if (currentSpec !== spec || !AccountSessionCoordinator.isCurrent(spec.switchSeq, spec.viewInstanceId)) {
            return
        }
        val gen = activeSessionGeneration.get()
        val hiddenPopup = isPopup && !popupCommitted
        when {
            url.startsWith("blob:", ignoreCase = true) -> {
                val defaultName = sanitizeDownloadFilename(
                    parseContentDispositionFilename(contentDisposition),
                    mimeType,
                )
                val source = if (hiddenPopup) mainWebView ?: view else view
                startBlobDownload(source, gen, url, defaultName, mimeType, hiddenPopup && source === view)
            }
            url.startsWith("data:", ignoreCase = true) -> {
                startDataDownload(gen, url, contentDisposition, mimeType)
            }
            // Hanya HTTPS: cleartext memang mati di network security
            // config, jadi unduhan http ditolak di sini dengan jelas.
            url.startsWith("https://", ignoreCase = true) -> {
                val guessed = parseContentDispositionFilename(contentDisposition)
                    ?: runCatching { URLUtil.guessFileName(url, contentDisposition, mimeType) }.getOrNull()
                val initialName = sanitizeDownloadFilename(guessed, mimeType)
                val profileCookies = runCatching {
                    if (supportsMultiProfile()) {
                        WebViewCompat.getProfile(view).cookieManager
                    } else {
                        android.webkit.CookieManager.getInstance()
                    }
                }.getOrNull()
                val refererUrl = view.url?.takeIf { it.startsWith("https://") || it.startsWith("http://") }
                    ?: mainWebView?.url
                val effectiveUa = userAgent?.takeIf { it.isNotBlank() } ?: view.settings.userAgentString
                startHttpDownload(
                    sessionGen = gen,
                    spec = spec,
                    rawUrl = url,
                    initialName = initialName,
                    declaredMime = mimeType,
                    userAgent = effectiveUa,
                    refererUrl = refererUrl,
                    profileCookieManager = profileCookies,
                    probeAttachment = probeAttachment,
                    openExternalOnNonAttachment = openExternalOnNonAttachment,
                )
            }
            else -> {
                showDownloadStatus(
                    AccountSessionLanguage.text("Protokol tautan unduhan tidak didukung", "Protokol tautan unduhan tidak didukung"),
                    canOpen = false, showDir = false, isError = true, autoHide = true,
                )
            }
        }
        if (hiddenPopup && (!url.startsWith("blob:", ignoreCase = true) || mainWebView != null)) {
            uiHandler.post {
                if (view === popupWebView && !popupCommitted) destroyPopupWebView()
            }
        }
    }

    private fun startHttpDownload(
        sessionGen: Long,
        spec: AndroidAccountSessionSpec,
        rawUrl: String,
        initialName: String,
        declaredMime: String?,
        userAgent: String,
        refererUrl: String?,
        profileCookieManager: android.webkit.CookieManager?,
        probeAttachment: Boolean,
        openExternalOnNonAttachment: Boolean = false,
    ) {
        if (!probeAttachment) {
            showDownloadStatus(
                AccountSessionLanguage.text("Mengunduh $initialName…", "Mengunduh $initialName…"),
                canOpen = false, showDir = false, isError = false, autoHide = false,
            )
        }
        val executor = if (probeAttachment) probeExecutor else downloadExecutor
        executor.execute {
            if (sessionGen != activeSessionGeneration.get()) return@execute
            var conn: HttpURLConnection? = null
            var confirmedDownload = !probeAttachment
            try {
                val initialParsed = URL(rawUrl)
                var currentUrl = initialParsed
                for (hop in 0 until 10) {
                    if (sessionGen != activeSessionGeneration.get()) return@execute
                    val scheme = currentUrl.protocol.lowercase()
                    // Setiap hop (termasuk redirect) wajib HTTPS publik:
                    // bridge/halaman tidak boleh mengarahkan unduhan ke
                    // layanan privat/loopback/link-local di jaringan lokal.
                    if (scheme != "https" || isPrivateOrLocalHost(currentUrl.host)) {
                        throw IllegalArgumentException(AccountSessionLanguage.text("URL unduhan ditolak: hanya HTTPS publik yang diizinkan", "URL unduhan ditolak: hanya HTTPS publik yang diizinkan"))
                    }
                    val rawConn = currentUrl.openConnection()
                    val connection = (rawConn as HttpURLConnection).apply {
                        connectTimeout = if (probeAttachment) 3_000 else 20_000
                        readTimeout = if (probeAttachment) 3_000 else 60_000
                        requestMethod = "GET"
                        instanceFollowRedirects = false
                        if (userAgent.isNotEmpty()) setRequestProperty("User-Agent", userAgent)
                        if (!probeAttachment && isMuseCookieHost(currentUrl.host)) {
                            // Cookie sesi hanya ke muse.ai/subdomain
                            // persisnya, termasuk sesudah redirect.
                            profileCookieManager?.getCookie(currentUrl.toString())
                                ?.takeIf { it.isNotEmpty() }
                                ?.let { setRequestProperty("Cookie", it) }
                        }
                        if (!probeAttachment && !refererUrl.isNullOrBlank() &&
                            isSameSiteOrAllowedHost(initialParsed.host, Uri.parse(refererUrl).host, spec.allowedHosts)
                        ) {
                            setRequestProperty("Referer", refererUrl)
                        }
                    }
                    conn = connection
                    val code = connection.responseCode
                    if (code == HttpURLConnection.HTTP_MOVED_PERM ||
                        code == HttpURLConnection.HTTP_MOVED_TEMP ||
                        code == HttpURLConnection.HTTP_SEE_OTHER ||
                        code == 307 ||
                        code == 308
                    ) {
                        val loc = connection.getHeaderField("Location")
                        connection.disconnect()
                        conn = null
                        if (loc.isNullOrBlank()) throw IllegalStateException(AccountSessionLanguage.text("Pengalihan unduhan tidak punya URL tujuan", "Pengalihan unduhan tidak punya URL tujuan"))
                        currentUrl = URL(currentUrl, loc)
                        continue
                    }
                    break
                }
                if (sessionGen != activeSessionGeneration.get()) return@execute
                val response = conn ?: throw IllegalStateException(AccountSessionLanguage.text("Terlalu banyak pengalihan unduhan", "Terlalu banyak pengalihan unduhan"))
                val status = response.responseCode
                if (status !in 200..299) {
                    throw IllegalStateException(AccountSessionLanguage.text("Kesalahan server (HTTP $status)", "Kesalahan server (HTTP $status)"))
                }
                val contentDisp = response.getHeaderField("Content-Disposition")
                val serverMime = response.contentType ?: declaredMime
                if (probeAttachment &&
                    !contentDisp?.substringBefore(';')?.trim().equals("attachment", ignoreCase = true) &&
                    !serverMime?.substringBefore(';')?.trim().equals("application/octet-stream", ignoreCase = true)
                ) {
                    if (openExternalOnNonAttachment) {
                        uiHandler.post { openExternalBrowserFromPage(rawUrl) }
                    }
                    return@execute
                }
                val rawName = parseContentDispositionFilename(contentDisp)
                    ?: runCatching { URLUtil.guessFileName(currentUrl.toString(), contentDisp, serverMime) }.getOrNull()
                    ?: initialName
                val finalName = sanitizeDownloadFilename(rawName, serverMime)
                val finalMime = resolveMimeType(finalName, serverMime)
                confirmedDownload = true
                // Cap sama seperti blob (64 MB): Content-Length dicek di
                // muka, streaming dicek copyStreamWithCheck (server bisa
                // berbohong/tidak mengirim header).
                val declaredLength = response.getHeaderField("Content-Length")?.trim()?.toLongOrNull()
                if (declaredLength != null && declaredLength > MAX_BLOB_DOWNLOAD_BYTES) {
                    throw IllegalStateException(AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"))
                }
                if (probeAttachment) {
                    runCatching { response.readTimeout = 60_000 }
                    uiHandler.post {
                        if (activeSessionGeneration.get() == sessionGen) {
                            showDownloadStatus(
                                AccountSessionLanguage.text("Mengunduh $finalName…", "Mengunduh $finalName…"),
                                canOpen = false, showDir = false, isError = false, autoHide = false,
                            )
                        }
                    }
                }
                val saved = response.inputStream.use { input ->
                    AndroidDownloads.save(applicationContext, finalName, finalMime) { out ->
                        copyStreamWithCheck(input, out, sessionGen)
                    }
                }
                onDownloadCompleted(sessionGen, saved)
            } catch (t: Throwable) {
                if (confirmedDownload) {
                    onDownloadFailed(sessionGen, t.message ?: AccountSessionLanguage.text("Unduhan jaringan gagal", "Unduhan jaringan gagal"))
                } else if (probeAttachment && openExternalOnNonAttachment) {
                    uiHandler.post { openExternalBrowserFromPage(rawUrl) }
                }
            } finally {
                conn?.disconnect()
            }
        }
    }

    private fun startDataDownload(
        sessionGen: Long,
        dataUrl: String,
        contentDisposition: String?,
        declaredMime: String?,
    ) {
        val commaIdx = dataUrl.indexOf(',')
        if (commaIdx <= 5) {
            showDownloadStatus(
                AccountSessionLanguage.text("Tautan unduhan data tidak valid", "Tautan unduhan data tidak valid"),
                canOpen = false, showDir = false, isError = true, autoHide = true,
            )
            return
        }
        val meta = dataUrl.substring(5, commaIdx)
        val payload = dataUrl.substring(commaIdx + 1)
        val isBase64 = meta.split(';').any { it.trim().equals("base64", ignoreCase = true) }
        // Tolak sebelum decode penuh (cap sama seperti blob, 64 MB):
        // base64 mengembang ~4/3 dari hasil decode; payload non-base64
        // yang sudah melewati cap tidak didecode sama sekali.
        val maxPayloadLength = if (isBase64) {
            (MAX_BLOB_DOWNLOAD_BYTES / 3L + 1L) * 4L
        } else {
            MAX_BLOB_DOWNLOAD_BYTES
        }
        if (payload.length.toLong() > maxPayloadLength) {
            showDownloadStatus(
                AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"),
                canOpen = false, showDir = false, isError = true, autoHide = true,
            )
            return
        }
        val dataMime = meta.substringBefore(';').trim().ifEmpty { declaredMime ?: "application/octet-stream" }
        val fileName = sanitizeDownloadFilename(parseContentDispositionFilename(contentDisposition), dataMime)
        showDownloadStatus(
            AccountSessionLanguage.text("Menyimpan $fileName…", "Menyimpan $fileName…"),
            canOpen = false, showDir = false, isError = false, autoHide = false,
        )
        downloadExecutor.execute {
            try {
                val bytes = if (isBase64) {
                    Base64.decode(payload, Base64.DEFAULT)
                } else {
                    URLDecoder.decode(payload, "UTF-8").toByteArray(Charsets.UTF_8)
                }
                if (bytes.size.toLong() > MAX_BLOB_DOWNLOAD_BYTES) {
                    throw IllegalStateException(AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"))
                }
                val finalMime = resolveMimeType(fileName, dataMime)
                val saved = AndroidDownloads.save(applicationContext, fileName, finalMime) { out ->
                    out.write(bytes)
                }
                onDownloadCompleted(sessionGen, saved)
            } catch (t: Throwable) {
                onDownloadFailed(sessionGen, t.message ?: AccountSessionLanguage.text("Gagal menyimpan data", "Gagal menyimpan data"))
            }
        }
    }

    private fun startBlobDownload(
        view: WebView,
        sessionGen: Long,
        blobUrl: String,
        defaultName: String,
        mimeType: String?,
        isPopup: Boolean,
    ) {
        val token = UUID.randomUUID().toString()
        synchronized(blobLock) {
            pendingBlobTokens[token] = BlobInitMeta(
                generation = sessionGen,
                defaultName = defaultName,
                fallbackMime = mimeType?.trim().orEmpty(),
            )
        }
        showDownloadStatus(
            AccountSessionLanguage.text("Mengunduh $defaultName…", "Mengunduh $defaultName…"),
            canOpen = false, showDir = false, isError = false, autoHide = false,
        )
        val quotedToken = JSONObject.quote(token)
        val quotedUrl = JSONObject.quote(blobUrl)
        val js = """
            (() => {
              const token = $quotedToken;
              const blobUrl = $quotedUrl;
              const bridge = window.$ANDROID_DOWNLOAD_BRIDGE_NAME;
              if (!bridge) return;
              (async () => {
                try {
                  const pending = window.__musehubBlobDownloads;
                  const request = pending?.get(blobUrl);
                  pending?.delete(blobUrl);
                  const hintName = request?.name || '';
                  let blob = request?.blob || window.__musehubObjectUrls?.get(blobUrl);
                  if (!blob) {
                    const response = await fetch(blobUrl);
                    if (!response.ok) throw new Error('HTTP ' + response.status);
                    blob = await response.blob();
                  }
                  if (blob.size > $MAX_BLOB_DOWNLOAD_BYTES) {
                    throw new Error(${JSONObject.quote(AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"))});
                  }
                  const mime = blob.type || '';
                  bridge.beginBlobDownload(token, hintName, mime);
                  const chunkSize = 384 * 1024;
                  let offset = 0;
                  while (offset < blob.size) {
                    const slice = blob.slice(offset, offset + chunkSize);
                    const buf = await slice.arrayBuffer();
                    const bytes = new Uint8Array(buf);
                    let binary = '';
                    const step = 0x8000;
                    for (let i = 0; i < bytes.length; i += step) {
                      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
                    }
                    bridge.appendBlobChunk(token, btoa(binary));
                    offset += chunkSize;
                  }
                  bridge.finishBlobDownload(token, ${if (isPopup) "true" else "false"});
                } catch (e) {
                  try {
                    bridge.failBlobDownload(token, (e && e.message) ? String(e.message) : ${JSONObject.quote(AccountSessionLanguage.text("Gagal membaca berkas blob", "Gagal membaca berkas blob"))}, ${if (isPopup) "true" else "false"});
                  } catch (_) {}
                }
              })();
            })();
        """.trimIndent()
        view.evaluateJavascript(js, null)
    }

    private inner class AndroidBlobDownloadBridge {
        // Bridge terekspos ke semua frame (addJavascriptInterface tidak
        // memberi tahu frame/origin pemanggil, dan tidak ada API untuk
        // membatasinya ke main frame): panggilan langsung hanya sah saat
        // halaman teratas origin terpercaya sesaat setelah gestur
        // pengguna. Sisa risiko: subframe asing di halaman terpercaya
        // dalam jendela sentuh itu bisa memicu unduhan HTTPS publik
        // (tanpa cookie, cap 64 MB) atau blob; append/finish/fail tetap
        // butuh token sesi yang tidak diketahui subframe lain.
        // Pengganti yang benar adalah WebMessageListener per-origin,
        // tetapi itu mengubah protokol JS sinkron bridge ini.
        private fun directCallAllowed(): Boolean {
            val spec = currentSpec ?: return false
            val view = if (popupOverlayRoot.visibility == View.VISIBLE && popupWebView != null) {
                popupWebView
            } else {
                mainWebView
            } ?: return false
            val pageUrl = view.url?.let { runCatching { Uri.parse(it) }.getOrNull() }
            if (!AccountSessionCoordinator.hostMatchesAllowed(pageUrl, spec.allowedHosts)) {
                return false
            }
            val sinceTouch = android.os.SystemClock.elapsedRealtime() - lastUserTouchMs
            return lastUserTouchMs > 0L && sinceTouch in 0..60_000L
        }

        @JavascriptInterface
        fun requestDirectDownload(url: String, filename: String) {
            val cleanedUrl = url.trim()
            if (cleanedUrl.isEmpty()) return
            uiHandler.post {
                if (!directCallAllowed()) return@post
                // Bridge hanya boleh meminta data: (dicap di
                // startDataDownload) atau HTTPS publik; http dan host
                // privat/loopback/link-local ditolak di sini dan lagi
                // per-hop redirect di startHttpDownload.
                if (!cleanedUrl.startsWith("data:", ignoreCase = true) &&
                    !isPublicHttpsDownloadUrl(cleanedUrl)
                ) {
                    showDownloadStatus(
                        AccountSessionLanguage.text("Tautan unduhan ditolak: hanya HTTPS publik yang diizinkan", "Tautan unduhan ditolak: hanya HTTPS publik yang diizinkan"),
                        canOpen = false, showDir = false, isError = true, autoHide = true,
                    )
                    return@post
                }
                val spec = currentSpec ?: return@post
                val view = if (popupOverlayRoot.visibility == View.VISIBLE && popupWebView != null) {
                    popupWebView
                } else {
                    mainWebView
                } ?: return@post
                val isPopup = view === popupWebView
                val cleanName = filename.trim().replace("\"", "_")
                val disposition = if (cleanName.isNotEmpty()) "attachment; filename=\"$cleanName\"" else null
                handleDownloadRequest(
                    view = view,
                    spec = spec,
                    url = cleanedUrl,
                    userAgent = view.settings.userAgentString,
                    contentDisposition = disposition,
                    mimeType = null,
                    isPopup = isPopup,
                )
            }
        }

        @JavascriptInterface
        fun beginDirectBlobDownload(token: String, hintName: String, mimeType: String) {
            if (!android.os.Looper.getMainLooper().isCurrentThread) {
                uiHandler.post { beginDirectBlobDownload(token, hintName, mimeType) }
                return
            }
            if (!directCallAllowed()) return
            if (token.length !in 4..128) return
            synchronized(blobLock) {
                if (activeBlobSessions.size + pendingBlobTokens.size >= 2) return
            }
            val gen = activeSessionGeneration.get()
            val defaultName = sanitizeDownloadFilename(hintName.trim().ifEmpty { null }, mimeType)
            synchronized(blobLock) {
                pendingBlobTokens[token] = BlobInitMeta(
                    generation = gen,
                    defaultName = defaultName,
                    fallbackMime = mimeType.trim(),
                )
            }
            beginBlobDownload(token, hintName, mimeType)
        }

        @JavascriptInterface
        fun beginBlobDownload(token: String, hintName: String, mimeType: String) {
            val meta = synchronized(blobLock) {
                val m = pendingBlobTokens.remove(token) ?: return
                if (m.generation != activeSessionGeneration.get()) return
                m
            }
            val effectiveMime = mimeType.trim().ifEmpty { meta.fallbackMime }
            val resolvedName = sanitizeDownloadFilename(
                hintName.trim().ifEmpty { meta.defaultName },
                effectiveMime,
            )
            val tmpDir = File(applicationContext.cacheDir, "dl_tmp").apply { mkdirs() }
            val tempFile = File(tmpDir, "blob_${UUID.randomUUID()}.part")
            try {
                val fos = FileOutputStream(tempFile)
                val session = BlobTransferSession(
                    token = token,
                    generation = meta.generation,
                    defaultName = resolvedName,
                    tempFile = tempFile,
                    stream = fos,
                    mimeType = effectiveMime,
                    hintName = hintName.trim(),
                )
                synchronized(blobLock) {
                    if (meta.generation != activeSessionGeneration.get()) {
                        runCatching { fos.close() }
                        tempFile.delete()
                        return
                    }
                    activeBlobSessions[token] = session
                }
                uiHandler.post {
                    if (activeSessionGeneration.get() == meta.generation) {
                        showDownloadStatus(
                            AccountSessionLanguage.text("Mengunduh $resolvedName…", "Mengunduh $resolvedName…"),
                            canOpen = false, showDir = false, isError = false, autoHide = false,
                        )
                    }
                }
            } catch (t: Throwable) {
                tempFile.delete()
                onDownloadFailed(meta.generation, t.message ?: AccountSessionLanguage.text("Gagal membuat berkas unduhan sementara", "Gagal membuat berkas unduhan sementara"))
            }
        }

        @JavascriptInterface
        fun appendBlobChunk(token: String, base64Chunk: String) {
            if (base64Chunk.length > 1_400_000) {
                abortBlobSession(token)
                return
            }
            val session = synchronized(blobLock) { activeBlobSessions[token] } ?: return
            if (session.generation != activeSessionGeneration.get()) {
                abortBlobSession(token)
                return
            }
            try {
                val bytes = Base64.decode(base64Chunk, Base64.DEFAULT)
                synchronized(blobLock) {
                    val active = activeBlobSessions[token] ?: return
                    if (active.generation != activeSessionGeneration.get()) {
                        activeBlobSessions.remove(token)
                        runCatching { active.stream.close() }
                        active.tempFile.delete()
                        return
                    }
                    if (active.totalBytes + bytes.size > MAX_BLOB_DOWNLOAD_BYTES) {
                        activeBlobSessions.remove(token)
                        runCatching { active.stream.close() }
                        active.tempFile.delete()
                        onDownloadFailed(active.generation, AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"))
                        return
                    }
                    active.stream.write(bytes)
                    active.totalBytes += bytes.size
                }
            } catch (t: Throwable) {
                abortBlobSession(token)
                onDownloadFailed(session.generation, t.message ?: AccountSessionLanguage.text("Gagal menulis bagian unduhan", "Gagal menulis bagian unduhan"))
            }
        }

        @JavascriptInterface
        fun finishBlobDownload(token: String, closeHiddenPopup: Boolean) {
            val session = synchronized(blobLock) { activeBlobSessions.remove(token) }
            if (closeHiddenPopup) {
                uiHandler.post {
                    if ((session == null || session.generation == activeSessionGeneration.get()) &&
                        popupOverlayRoot.visibility != View.VISIBLE
                    ) {
                        destroyPopupWebView()
                    }
                }
            }
            if (session == null) return
            runCatching {
                session.stream.flush()
                session.stream.close()
            }
            if (closeHiddenPopup) {
                uiHandler.post {
                    if (session.generation == activeSessionGeneration.get() && popupOverlayRoot.visibility != View.VISIBLE) {
                        destroyPopupWebView()
                    }
                }
            }
            if (session.generation != activeSessionGeneration.get()) {
                session.tempFile.delete()
                return
            }
            val finalName = sanitizeDownloadFilename(
                session.hintName.ifEmpty { session.defaultName },
                session.mimeType,
            )
            val finalMime = resolveMimeType(finalName, session.mimeType)
            downloadExecutor.execute {
                try {
                    val saved = FileInputStream(session.tempFile).use { input ->
                        AndroidDownloads.save(applicationContext, finalName, finalMime) { out ->
                            copyStreamWithCheck(input, out, session.generation)
                        }
                    }
                    onDownloadCompleted(session.generation, saved)
                } catch (t: Throwable) {
                    onDownloadFailed(session.generation, t.message ?: AccountSessionLanguage.text("Gagal mengekspor berkas", "Gagal mengekspor berkas"))
                } finally {
                    session.tempFile.delete()
                }
            }
        }

        @JavascriptInterface
        fun failBlobDownload(token: String, reason: String, closeHiddenPopup: Boolean) {
            val gen = abortBlobSession(token) ?: synchronized(blobLock) {
                pendingBlobTokens.remove(token)?.generation
            }
            if (closeHiddenPopup) {
                uiHandler.post {
                    if ((gen == null || gen == activeSessionGeneration.get()) && popupOverlayRoot.visibility != View.VISIBLE) {
                        destroyPopupWebView()
                    }
                }
            }
            if (gen != null) {
                onDownloadFailed(gen, reason.ifBlank { AccountSessionLanguage.text("Unduhan gagal", "Unduhan gagal") })
            }
        }
    }

    fun evaluateMainWebViewJs(script: String) {
        val wv = mainWebView ?: return
        wv.evaluateJavascript(script, null)
    }





    private fun abortBlobSession(token: String): Long? {
        val session = synchronized(blobLock) { activeBlobSessions.remove(token) } ?: return null
        runCatching { session.stream.close() }
        session.tempFile.delete()
        return session.generation
    }

    private fun cancelAllBlobTransfers() {
        val sessions = synchronized(blobLock) {
            pendingBlobTokens.clear()
            activeBlobSessions.values.toList().also { activeBlobSessions.clear() }
        }
        for (s in sessions) {
            runCatching { s.stream.close() }
            s.tempFile.delete()
        }
    }

    private fun copyStreamWithCheck(input: InputStream, output: OutputStream, sessionGen: Long) {
        val buf = ByteArray(16 * 1024)
        var total = 0L
        while (true) {
            if (Thread.currentThread().isInterrupted || sessionGen != activeSessionGeneration.get()) {
                throw InterruptedException(AccountSessionLanguage.text("Sesi diganti", "Sesi diganti"))
            }
            val n = input.read(buf)
            if (n <= 0) break
            total += n
            if (total > MAX_BLOB_DOWNLOAD_BYTES) {
                throw IllegalStateException(AccountSessionLanguage.text("Berkas melebihi batas 64 MB", "Berkas melebihi batas 64 MB"))
            }
            output.write(buf, 0, n)
        }
        output.flush()
    }

    private fun onDownloadCompleted(sessionGen: Long, saved: AndroidDownloads.Saved) {
        uiHandler.post {
            if (isFinishing || isDestroyed || sessionGen != activeSessionGeneration.get()) return@post
            lastDownloadedUri = saved.openUri
            lastDownloadedMime = saved.mimeType
            lastDownloadedFallbackDir = saved.directory
            val prefix = when {
                saved.inGallery -> AccountSessionLanguage.text("Tersimpan di Foto: ", "Tersimpan di Foto: ")
                saved.publicDownloads -> AccountSessionLanguage.text("Tersimpan di Unduhan: ", "Tersimpan di Unduhan: ")
                else -> AccountSessionLanguage.text("Tersimpan di unduhan aplikasi: ", "Tersimpan di unduhan aplikasi: ")
            }
            showDownloadStatus(
                text = "$prefix${saved.filename}",
                canOpen = saved.openUri != null,
                showDir = saved.publicDownloads,
                isError = false,
                autoHide = true,
            )
        }
    }

    private fun onDownloadFailed(sessionGen: Long, reason: String) {
        uiHandler.post {
            if (isFinishing || isDestroyed || sessionGen != activeSessionGeneration.get()) return@post
            lastDownloadedUri = null
            showDownloadStatus(
                text = AccountSessionLanguage.text("Unduhan gagal: $reason", "Unduhan gagal: $reason"),
                canOpen = false,
                showDir = false,
                isError = true,
                autoHide = true,
            )
        }
    }

    private fun showDownloadStatus(
        text: String,
        canOpen: Boolean,
        showDir: Boolean,
        isError: Boolean,
        autoHide: Boolean,
    ) {
        cancelDownloadBannerTimer()
        downloadBannerText.text = text
        downloadBannerText.setTextColor(
            Color.parseColor(if (isError) "#B91C1C" else "#111827")
        )
        downloadOpenBtn.visibility = if (canOpen) View.VISIBLE else View.GONE
        downloadDirBtn.visibility = if (showDir) View.VISIBLE else View.GONE
        downloadBannerRoot.visibility = View.VISIBLE
        if (autoHide) {
            val task = Runnable { hideDownloadBanner() }
            downloadBannerHideRunnable = task
            uiHandler.postDelayed(task, 10_000L)
        }
    }

    private fun cancelDownloadBannerTimer() {
        downloadBannerHideRunnable?.let { uiHandler.removeCallbacks(it) }
        downloadBannerHideRunnable = null
    }

    private fun hideDownloadBanner() {
        cancelDownloadBannerTimer()
        downloadBannerRoot.visibility = View.GONE
    }

    private fun openLastDownloadedFile() {
        val uri = lastDownloadedUri ?: return
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, lastDownloadedMime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        try {
            startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            val generic = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "*/*")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            if (runCatching { startActivity(generic) }.isFailure) {
                showDownloadStatus(
                    text = AccountSessionLanguage.text("Tidak ada aplikasi untuk membuka jenis berkas ini. Cari di Unduhan.", "Tidak ada aplikasi untuk membuka jenis berkas ini. Cari di Unduhan.",
                    ),
                    canOpen = false,
                    showDir = true,
                    isError = false,
                    autoHide = true,
                )
            }
        } catch (_: Throwable) {
            openDownloadsFolder()
        }
    }

    private fun openDownloadsFolder() {
        val openedDownloads = runCatching {
            startActivity(Intent(DownloadManager.ACTION_VIEW_DOWNLOADS))
        }.isSuccess
        if (openedDownloads) return

        val openedDoc = runCatching {
            val docIntent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
            }
            startActivity(docIntent)
        }.isSuccess
        if (!openedDoc) {
            val hint = lastDownloadedFallbackDir?.absolutePath
                ?: AccountSessionLanguage.text("Berkas → Unduhan", "Berkas → Unduhan")
            showDownloadStatus(
                text = AccountSessionLanguage.text("Cari berkas unduhan di $hint", "Cari berkas unduhan di $hint"),
                canOpen = lastDownloadedUri != null,
                showDir = false,
                isError = false,
                autoHide = true,
            )
        }
    }
}
