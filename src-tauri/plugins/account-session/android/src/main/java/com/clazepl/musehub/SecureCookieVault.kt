package com.clazepl.musehub

import android.content.Context
import android.net.Uri
import android.webkit.CookieManager
import android.webkit.WebStorage
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicInteger

object SecureCookieVault {
    private const val PREFS_NAME = "musehub_secure_cookie_vault"
    private const val LEGACY_PREFS_NAME = "musehub_legacy_cookie_vault"
    private const val KEY_PROFILES = "known_profiles"
    private const val KEY_ACTIVE_UUID = "active_uuid"
    private const val KEY_ACTIVE_URLS = "active_urls"
    private const val KEY_PROFILE_PREFIX = "profile_"

    private val lock = Any()

    // Serialisasi switch profil: CookieManager bersama tidak boleh diutak-atik
    // dua switch sekaligus. Switch berikutnya antre FIFO; token generasi
    // memastikan onReady switch lama yang sudah digantikan tidak membuka
    // halaman dengan cookie profil yang salah.
    private var switchInProgress = false
    private var switchGeneration = 0L

    // Generasi dibawa antrean apa adanya: switch yang menunggu tidak
    // boleh dianggap "terbaru" hanya karena baru dijalankan.
    private data class PendingSwitch(
        val ctx: Context,
        val uuid: String,
        val urls: Collection<String>,
        val generation: Long,
        val onReady: () -> Unit,
    )

    private val pendingSwitches = ArrayDeque<PendingSwitch>()

    // Tahap 3: semua nilai prefs (cookie per akun, daftar profil, akun aktif)
    // disimpan terenkripsi AES-256-GCM dengan kunci Android Keystore yang
    // tidak pernah keluar dari Keystore. Prefs legacy plaintext lama dihapus
    // permanen pada akses pertama, tidak dimigrasi.
    private fun prefs(ctx: Context): android.content.SharedPreferences {
        val app = ctx.applicationContext
        runCatching {
            val legacy = app.getSharedPreferences(LEGACY_PREFS_NAME, Context.MODE_PRIVATE)
            if (legacy.all.isNotEmpty()) legacy.edit().clear().commit()
        }
        return EncryptedPrefs(app.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE))
    }

    fun allProfileNames(ctx: Context): List<String> = synchronized(lock) {
        val raw = prefs(ctx).getString(KEY_PROFILES, null) ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        val out = ArrayList<String>(arr.length())
        for (i in 0 until arr.length()) {
            val s = arr.optString(i, "").trim()
            if (s.isNotEmpty()) out.add(s)
        }
        out
    }

    fun ensureProfile(ctx: Context, uuid: String) = synchronized(lock) {
        val clean = uuid.trim()
        if (clean.isEmpty()) return@synchronized
        val p = prefs(ctx)
        val arr = runCatching { JSONArray(p.getString(KEY_PROFILES, "[]")) }.getOrNull() ?: JSONArray()
        for (i in 0 until arr.length()) {
            if (arr.optString(i) == clean) return@synchronized
        }
        arr.put(clean)
        p.edit().putString(KEY_PROFILES, arr.toString()).apply()
    }

    fun activeUuid(ctx: Context): String = synchronized(lock) {
        prefs(ctx).getString(KEY_ACTIVE_UUID, "") ?: ""
    }

    private fun normalizeHostUrl(raw: String): String? {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        val uri = runCatching { Uri.parse(trimmed) }.getOrNull() ?: return null
        val scheme = uri.scheme?.lowercase()
        val host = uri.host?.lowercase()?.trimStart('.')
        return if (!host.isNullOrEmpty() && (scheme == "http" || scheme == "https")) {
            "$scheme://$host/"
        } else if (!trimmed.contains("://") && !trimmed.contains('/') && !trimmed.contains(' ')) {
            "https://${trimmed.trimStart('.').lowercase()}/"
        } else {
            null
        }
    }

    private fun loadProfileMapLocked(ctx: Context, uuid: String): JSONObject {
        val raw = prefs(ctx).getString("$KEY_PROFILE_PREFIX$uuid", null) ?: return JSONObject()
        return runCatching { JSONObject(raw) }.getOrNull() ?: JSONObject()
    }

    private fun saveProfileMapLocked(ctx: Context, uuid: String, map: JSONObject) {
        prefs(ctx).edit().putString("$KEY_PROFILE_PREFIX$uuid", map.toString()).apply()
    }

    private fun loadStringListLocked(ctx: Context, key: String): LinkedHashSet<String> {
        val out = LinkedHashSet<String>()
        val raw = prefs(ctx).getString(key, null) ?: return out
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return out
        for (i in 0 until arr.length()) {
            val s = arr.optString(i, "").trim()
            if (s.isNotEmpty()) out.add(s)
        }
        return out
    }

    private fun saveStringListLocked(ctx: Context, key: String, items: Collection<String>) {
        val arr = JSONArray()
        for (s in items) arr.put(s)
        prefs(ctx).edit().putString(key, arr.toString()).apply()
    }

    fun snapshotFromCookieManager(
        ctx: Context,
        uuid: String,
        urls: Collection<String>,
        visitedUrls: Collection<String> = emptyList(),
        duringSwitch: Boolean = false,
    ) {
        val cleanUuid = uuid.trim()
        if (cleanUuid.isEmpty()) return
        val cm = runCatching { CookieManager.getInstance() }.getOrNull() ?: return
        synchronized(lock) {
            if (switchInProgress && !duringSwitch) return
            if (prefs(ctx).getString(KEY_ACTIVE_UUID, "") != cleanUuid) return
            val activeUrls = loadStringListLocked(ctx, KEY_ACTIVE_URLS)
            for (u in urls) {
                normalizeHostUrl(u)?.let { activeUrls.add(it) }
            }
            val visitedHosts = HashSet<String>()
            for (u in visitedUrls) {
                normalizeHostUrl(u)?.let {
                    activeUrls.add(it)
                    visitedHosts.add(it)
                }
            }
            saveStringListLocked(ctx, KEY_ACTIVE_URLS, activeUrls)
            val map = loadProfileMapLocked(ctx, cleanUuid)
            for (hostUrl in activeUrls) {
                val raw = cm.getCookie(hostUrl)
                if (raw.isNullOrBlank()) {
                    if (visitedHosts.contains(hostUrl)) {
                        map.remove(hostUrl)
                    }
                    continue
                }
                val existingHost = map.optJSONObject(hostUrl) ?: JSONObject()
                val nextHost = JSONObject()
                val secure = hostUrl.startsWith("https://", ignoreCase = true)
                for (pair in raw.split(';')) {
                    val trimmed = pair.trim()
                    val eq = trimmed.indexOf('=')
                    if (eq <= 0) continue
                    val name = trimmed.substring(0, eq).trim()
                    val value = trimmed.substring(eq + 1).trim()
                    if (name.isEmpty()) continue
                    val prevHeader = existingHost.optString(name, "")
                    // CookieManager hanya memberi name=value; atribut lama
                    // (HttpOnly/Secure/SameSite/Path/Domain) dipertahankan
                    // agar snapshot tidak menurunkan metadata cookie.
                    // Max-Age/Expires lama dibuang (tidak diketahui sisa umurnya).
                    val prevAttrs = prevHeader.substringAfter(';', "")
                        .split(';').map { it.trim() }
                        .filter {
                            it.isNotEmpty() &&
                                !it.startsWith("max-age", ignoreCase = true) &&
                                !it.startsWith("expires", ignoreCase = true)
                        }
                    val header = when {
                        prevHeader.startsWith("$name=$value;") || prevHeader == "$name=$value" -> prevHeader
                        prevAttrs.isNotEmpty() -> "$name=$value; " + prevAttrs.joinToString("; ")
                        secure -> "$name=$value; Path=/; Secure"
                        else -> "$name=$value; Path=/"
                    }
                    nextHost.put(name, header)
                }
                if (nextHost.length() > 0) {
                    map.put(hostUrl, nextHost)
                } else {
                    map.remove(hostUrl)
                }
            }
            saveProfileMapLocked(ctx, cleanUuid, map)
        }
    }

    fun switchToProfile(
        ctx: Context,
        targetUuid: String,
        targetUrls: Collection<String>,
        onReady: () -> Unit,
    ) {
        var generation = 0L
        synchronized(lock) {
            generation = ++switchGeneration
            if (switchInProgress) {
                pendingSwitches.addLast(PendingSwitch(ctx, targetUuid, targetUrls, generation, onReady))
                return
            }
            switchInProgress = true
        }
        runQueuedSwitch(PendingSwitch(ctx, targetUuid, targetUrls, generation, onReady))
    }

    private fun runQueuedSwitch(current: PendingSwitch) {
        runSwitch(current.ctx, current.uuid, current.urls) {
            val next: PendingSwitch?
            val isLatest: Boolean
            synchronized(lock) {
                isLatest = current.generation == switchGeneration
                next = if (pendingSwitches.isEmpty()) {
                    switchInProgress = false
                    null
                } else {
                    pendingSwitches.removeFirst()
                }
            }
            // onReady hanya untuk switch terakhir yang diminta; perantara
            // yang sudah digantikan antrean berikutnya tidak boleh membuka
            // halaman. Generasi antrean tidak dinaikkan ulang saat
            // dijalankan, jadi perbandingan ini tetap jujur. Bila isLatest,
            // antrean pasti kosong (next == null).
            if (isLatest) current.onReady()
            // switchInProgress tetap true selama antrean berjalan: tidak
            // ada celah bagi switch baru menyalip di tengah.
            if (next != null) runQueuedSwitch(next)
        }
    }

    private fun runSwitch(
        ctx: Context,
        targetUuid: String,
        targetUrls: Collection<String>,
        onReady: () -> Unit,
    ) {
        val cleanTarget = targetUuid.trim()
        ensureProfile(ctx, cleanTarget)
        val cm = runCatching { CookieManager.getInstance() }.getOrNull()
        if (cm == null) {
            onReady()
            return
        }
        val (sameProfile, pairs) = synchronized(lock) {
            val prevUuid = prefs(ctx).getString(KEY_ACTIVE_UUID, "") ?: ""
            if (prevUuid == cleanTarget) {
                val activeUrls = loadStringListLocked(ctx, KEY_ACTIVE_URLS)
                for (u in targetUrls) {
                    normalizeHostUrl(u)?.let { activeUrls.add(it) }
                }
                saveStringListLocked(ctx, KEY_ACTIVE_URLS, activeUrls)
                return@synchronized Pair(true, emptyList<Pair<String, String>>())
            }
            if (prevUuid.isNotEmpty()) {
                // Snapshot profil lama hanya dari active_urls miliknya;
                // targetUrls milik profil tujuan tidak boleh ikut tersimpan
                // (atau mengotori active_urls) atas nama profil lama.
                snapshotFromCookieManager(ctx, prevUuid, emptyList(), duringSwitch = true)
            }
            val map = loadProfileMapLocked(ctx, cleanTarget)
            val restorePairs = ArrayList<Pair<String, String>>()
            val keys = map.keys()
            while (keys.hasNext()) {
                val hostUrl = keys.next()
                val hostObj = map.optJSONObject(hostUrl) ?: continue
                val cKeys = hostObj.keys()
                while (cKeys.hasNext()) {
                    val cname = cKeys.next()
                    val header = hostObj.optString(cname, "").trim()
                    if (header.isNotEmpty()) {
                        restorePairs.add(Pair(hostUrl, header))
                    }
                }
            }
            Pair(false, restorePairs)
        }
        if (sameProfile) {
            cm.setAcceptCookie(true)
            onReady()
            return
        }
        cm.removeAllCookies {
            runCatching { WebStorage.getInstance().deleteAllData() }
            runCatching { android.webkit.WebView(ctx).apply { clearCache(true); destroy() } }
            cm.setAcceptCookie(true)
            val nextUrls = LinkedHashSet<String>()
            for (u in targetUrls) {
                normalizeHostUrl(u)?.let { nextUrls.add(it) }
            }
            for ((u, _) in pairs) {
                normalizeHostUrl(u)?.let { nextUrls.add(it) }
            }
            val finishSwitch = {
                synchronized(lock) {
                    prefs(ctx).edit().putString(KEY_ACTIVE_UUID, cleanTarget).apply()
                    saveStringListLocked(ctx, KEY_ACTIVE_URLS, nextUrls)
                }
                runCatching { cm.flush() }
                onReady()
            }
            if (pairs.isEmpty()) {
                finishSwitch()
            } else {
                val remaining = AtomicInteger(pairs.size)
                for ((url, header) in pairs) {
                    cm.setCookie(url, header) {
                        if (remaining.decrementAndGet() == 0) {
                            finishSwitch()
                        }
                    }
                }
            }
        }
    }

    fun getCookieForUrl(ctx: Context, uuid: String, url: String): String? {
        val cleanUuid = uuid.trim()
        if (cleanUuid.isEmpty()) return null
        if (activeUuid(ctx) == cleanUuid) {
            val live = runCatching { CookieManager.getInstance().getCookie(url) }.getOrNull()
            if (!live.isNullOrEmpty()) return live
        }
        val targetHostUrl = normalizeHostUrl(url) ?: return null
        val targetHost = Uri.parse(targetHostUrl).host?.lowercase() ?: return null
        return synchronized(lock) {
            val map = loadProfileMapLocked(ctx, cleanUuid)
            val pairs = ArrayList<String>()
            val seen = HashSet<String>()
            val keys = map.keys()
            while (keys.hasNext()) {
                val hostUrl = keys.next()
                val h = runCatching { Uri.parse(hostUrl).host?.lowercase() }.getOrNull() ?: continue
                if (h == targetHost || targetHost.endsWith(".$h")) {
                    val hostObj = map.optJSONObject(hostUrl) ?: continue
                    val cKeys = hostObj.keys()
                    while (cKeys.hasNext()) {
                        val cname = cKeys.next()
                        if (!seen.add(cname)) continue
                        val header = hostObj.optString(cname, "")
                        val semi = header.indexOf(';')
                        val kv = (if (semi >= 0) header.substring(0, semi) else header).trim()
                        if (kv.isNotEmpty()) pairs.add(kv)
                    }
                }
            }
            if (pairs.isEmpty()) null else pairs.joinToString("; ")
        }
    }

    fun setCookies(
        ctx: Context,
        uuid: String,
        pairs: List<Pair<String, String>>,
        clearHosts: List<String>,
        onDone: () -> Unit,
    ) {
        val cleanUuid = uuid.trim()
        ensureProfile(ctx, cleanUuid)
        val isActive = synchronized(lock) {
            val map = loadProfileMapLocked(ctx, cleanUuid)
            for (rawHost in clearHosts) {
                val host = rawHost.trim().trimStart('.').lowercase()
                if (host.isEmpty() || host.contains('/') || host.contains(' ')) continue
                map.remove("https://$host/")
                map.remove("http://$host/")
            }
            val activeUrls = loadStringListLocked(ctx, KEY_ACTIVE_URLS)
            val activeNow = (prefs(ctx).getString(KEY_ACTIVE_UUID, "") ?: "") == cleanUuid
            for ((targetUrl, header) in pairs) {
                val hostUrl = normalizeHostUrl(targetUrl) ?: continue
                val semi = header.indexOf(';')
                val kv = (if (semi >= 0) header.substring(0, semi) else header).trim()
                val eq = kv.indexOf('=')
                if (eq <= 0) continue
                val name = kv.substring(0, eq).trim()
                if (name.isEmpty()) continue
                val hostObj = map.optJSONObject(hostUrl) ?: JSONObject()
                hostObj.put(name, header)
                map.put(hostUrl, hostObj)
                if (activeNow) activeUrls.add(hostUrl)
            }
            saveProfileMapLocked(ctx, cleanUuid, map)
            if (activeNow) saveStringListLocked(ctx, KEY_ACTIVE_URLS, activeUrls)
            activeNow
        }
        if (!isActive || pairs.isEmpty()) {
            onDone()
            return
        }
        val cm = runCatching { CookieManager.getInstance() }.getOrNull()
        if (cm == null) {
            onDone()
            return
        }
        cm.setAcceptCookie(true)
        val clearOps = ArrayList<Pair<String, String>>()
        for (rawHost in clearHosts) {
            val host = rawHost.trim().trimStart('.').lowercase()
            if (host.isEmpty() || host.contains('/') || host.contains(' ')) continue
            val hostUrl = "https://$host/"
            val existing = cm.getCookie(hostUrl)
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
        val writePairs = {
            val remaining = AtomicInteger(pairs.size)
            for ((targetUrl, header) in pairs) {
                cm.setCookie(targetUrl, header) {
                    if (remaining.decrementAndGet() == 0) {
                        cm.flush()
                        onDone()
                    }
                }
            }
        }
        if (clearOps.isEmpty()) {
            writePairs()
        } else {
            val clearRemaining = AtomicInteger(clearOps.size)
            for ((clearUrl, clearHeader) in clearOps) {
                cm.setCookie(clearUrl, clearHeader) {
                    if (clearRemaining.decrementAndGet() == 0) {
                        writePairs()
                    }
                }
            }
        }
    }

    fun exportCookies(
        ctx: Context,
        uuid: String,
        urls: List<String>,
        allowedHosts: List<String>,
    ): JSArray {
        val arr = JSArray()
        val allowedSet = allowedHosts
            .map { it.trim().trimStart('.').lowercase() }
            .filter { it.isNotEmpty() }
            .toSet()
        if (allowedSet.isEmpty()) return arr
        val seen = HashSet<String>()
        for (rawUrl in urls) {
            val u = rawUrl.trim()
            if (u.isEmpty()) continue
            val host = runCatching { Uri.parse(u).host?.lowercase()?.trimStart('.') ?: "" }.getOrDefault("")
            if (host.isEmpty()) continue
            // Tegakkan allowedHosts di sini, bukan hanya percaya pemanggil.
            if (allowedSet.none { host == it || host.endsWith(".$it") }) continue
            val rawCookie = getCookieForUrl(ctx, uuid, u) ?: continue
            for (pair in rawCookie.split(';')) {
                val trimmed = pair.trim()
                val eqIdx = trimmed.indexOf('=')
                if (eqIdx <= 0) continue
                val name = trimmed.substring(0, eqIdx).trim()
                val value = trimmed.substring(eqIdx + 1).trim()
                if (name.isEmpty()) continue
                if (!seen.add("$host|$name")) continue
                val exportedDomain = if (!name.startsWith("__Host-") && allowedSet.contains(host)) {
                    ".$host"
                } else {
                    host
                }
                // Metadata dari header tersimpan bila ada; CookieManager
                // sendiri tidak mengekspos HttpOnly/expiry.
                val storedHeader = synchronized(lock) {
                    val map = loadProfileMapLocked(ctx, uuid.trim())
                    var found = ""
                    val keys = map.keys()
                    while (keys.hasNext() && found.isEmpty()) {
                        val hostObj = map.optJSONObject(keys.next()) ?: continue
                        found = hostObj.optString(name, "")
                    }
                    found
                }
                val attrs = storedHeader.substringAfter(';', "")
                    .split(';').map { it.trim() }
                fun attr(key: String): String? = attrs.firstOrNull {
                    it.startsWith("$key=", ignoreCase = true)
                }?.substringAfter('=')?.trim()
                val maxAge = attr("max-age")?.toLongOrNull()?.coerceIn(1L, 365L * 86400L)
                val item = JSObject().apply {
                    put("name", name)
                    put("value", value)
                    put("domain", exportedDomain)
                    put("path", attr("path")?.ifEmpty { "/" } ?: "/")
                    put("secure", attrs.any { it.equals("secure", ignoreCase = true) } ||
                        u.startsWith("https://", ignoreCase = true))
                    put("httpOnly", attrs.any { it.equals("httponly", ignoreCase = true) })
                    if (maxAge != null) put("maxAgeSecs", maxAge)
                    attr("samesite")?.let { put("sameSite", it.lowercase()) }
                }
                arr.put(item)
            }
        }
        return arr
    }

    fun deleteProfile(ctx: Context, uuid: String) {
        val clean = uuid.trim()
        if (clean.isEmpty()) return
        val wasActive = synchronized(lock) {
            val p = prefs(ctx)
            val arr = runCatching { JSONArray(p.getString(KEY_PROFILES, "[]")) }.getOrNull() ?: JSONArray()
            val next = JSONArray()
            for (i in 0 until arr.length()) {
                val s = arr.optString(i, "")
                if (s.isNotEmpty() && s != clean) next.put(s)
            }
            val activeNow = (p.getString(KEY_ACTIVE_UUID, "") ?: "") == clean
            val editor = p.edit()
                .putString(KEY_PROFILES, next.toString())
                .remove("$KEY_PROFILE_PREFIX$clean")
            if (activeNow) {
                editor.remove(KEY_ACTIVE_UUID).remove(KEY_ACTIVE_URLS)
            }
            editor.apply()
            activeNow
        }
        if (wasActive) {
            runCatching { CookieManager.getInstance().removeAllCookies(null) }
            runCatching { WebStorage.getInstance().deleteAllData() }
            runCatching { android.webkit.WebView(ctx).apply { clearCache(true); destroy() } }
        }
    }
}

internal object VaultCrypto {
    private const val ALIAS = "musehub_secure_vault_key"
    private const val PREFIX = "v1:"

    private fun key(): javax.crypto.SecretKey {
        val ks = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(ALIAS, null) as? java.security.KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = javax.crypto.KeyGenerator.getInstance(
            android.security.keystore.KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore",
        )
        gen.init(
            android.security.keystore.KeyGenParameterSpec.Builder(
                ALIAS,
                android.security.keystore.KeyProperties.PURPOSE_ENCRYPT or
                    android.security.keystore.KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(android.security.keystore.KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }

    fun encrypt(plain: String): String {
        val cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(javax.crypto.Cipher.ENCRYPT_MODE, key())
        val ct = cipher.doFinal(plain.toByteArray(Charsets.UTF_8))
        val enc = android.util.Base64.NO_WRAP
        return PREFIX + android.util.Base64.encodeToString(cipher.iv, enc) + ":" +
            android.util.Base64.encodeToString(ct, enc)
    }

    fun decrypt(stored: String?): String? {
        if (stored == null || !stored.startsWith(PREFIX)) return null
        return runCatching {
            val parts = stored.removePrefix(PREFIX).split(":", limit = 2)
            val cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(
                javax.crypto.Cipher.DECRYPT_MODE, key(),
                javax.crypto.spec.GCMParameterSpec(
                    128, android.util.Base64.decode(parts[0], android.util.Base64.NO_WRAP),
                ),
            )
            String(
                cipher.doFinal(android.util.Base64.decode(parts[1], android.util.Base64.NO_WRAP)),
                Charsets.UTF_8,
            )
        }.getOrNull()
    }
}

private class EncryptedPrefs(
    private val delegate: android.content.SharedPreferences,
) : android.content.SharedPreferences by delegate {
    override fun getString(key: String, defValue: String?): String? =
        VaultCrypto.decrypt(delegate.getString(key, null)) ?: defValue

    override fun edit(): android.content.SharedPreferences.Editor =
        EncryptedEditor(delegate.edit())
}

private class EncryptedEditor(
    private val delegate: android.content.SharedPreferences.Editor,
) : android.content.SharedPreferences.Editor by delegate {
    override fun putString(
        key: String,
        value: String?,
    ): android.content.SharedPreferences.Editor {
        if (value == null) delegate.remove(key) else delegate.putString(key, VaultCrypto.encrypt(value))
        return this
    }
}
