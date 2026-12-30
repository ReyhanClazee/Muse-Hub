package com.clazepl.musehub

import android.app.Activity
import android.content.Context
import android.os.Build
import android.os.CancellationSignal
import android.util.Base64
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Tahap 3: kunci data acak 256-bit untuk enkripsi database lokal.
 * Kunci data tidak pernah disimpan plaintext: yang tersimpan di prefs
 * hanya bungkusnya (AES-256-GCM) dengan kunci Android Keystore yang
 * tidak bisa diekspor. Nilai kunci hanya dikembalikan ke proses Rust
 * aplikasi sendiri lewat command plugin internal, tidak ke webview.
 *
 * Batas jujur: kunci wrap TIDAK auth-bound (tanpa
 * setUserAuthenticationRequired) karena kunci data dibutuhkan saat
 * startup sebelum PIN/biometrik dan pengguna PIN-saja akan terkunci
 * permanen. PIN/biometrik adalah gerbang aplikasi, bukan pengikat
 * kriptografis; akses proses/root dapat membuka vault tanpa PIN.
 * Auth-bound butuh redesign: database dibuka hanya setelah unlock.
 */
object SecureKeyStore {
    private const val ALIAS = "musehub_data_key_wrap"
    private const val PREFS_NAME = "musehub_secure_key_store"
    private const val KEY_WRAPPED = "wrapped_data_key_v1"
    private val lock = Any()

    private fun wrapKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(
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

    /** Base64 kunci data 32 byte; dibuat sekali lalu dibungkus Keystore. */
    fun dataKeyBase64(ctx: Context): String = synchronized(lock) {
        val prefs = ctx.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val stored = prefs.getString(KEY_WRAPPED, null)
        if (stored != null) {
            val parts = stored.split(":", limit = 2)
            require(parts.size == 2) { "MH-KEY-01" }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(
                Cipher.DECRYPT_MODE, wrapKey(),
                GCMParameterSpec(128, Base64.decode(parts[0], Base64.NO_WRAP)),
            )
            val raw = cipher.doFinal(Base64.decode(parts[1], Base64.NO_WRAP))
            require(raw.size == 32) { "MH-KEY-01" }
            return Base64.encodeToString(raw, Base64.NO_WRAP)
        }
        val raw = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, wrapKey())
        val wrapped = Base64.encodeToString(cipher.iv, Base64.NO_WRAP) + ":" +
            Base64.encodeToString(cipher.doFinal(raw), Base64.NO_WRAP)
        check(prefs.edit().putString(KEY_WRAPPED, wrapped).commit()) { "MH-KEY-01" }
        Base64.encodeToString(raw, Base64.NO_WRAP)
    }

    /** "available", "none_enrolled", "no_hardware", atau "unsupported". */
    fun biometricStatus(ctx: Context): String {
        if (Build.VERSION.SDK_INT < 28) return "unsupported"
        val manager = ctx.getSystemService(android.hardware.biometrics.BiometricManager::class.java)
            ?: return "unsupported"
        val result = if (Build.VERSION.SDK_INT >= 30) {
            manager.canAuthenticate(
                android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG,
            )
        } else {
            @Suppress("DEPRECATION") manager.canAuthenticate()
        }
        return when (result) {
            android.hardware.biometrics.BiometricManager.BIOMETRIC_SUCCESS -> "available"
            android.hardware.biometrics.BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> "none_enrolled"
            android.hardware.biometrics.BiometricManager.BIOMETRIC_ERROR_NO_HARDWARE -> "no_hardware"
            else -> "unsupported"
        }
    }

    /**
     * Prompt sidik jari/wajah framework (API 28+), tanpa dependensi baru.
     * onResult menerima "ok", "cancelled", "lockout", atau "unavailable";
     * errString mentah Android tidak diteruskan.
     */
    fun authenticateBiometric(activity: Activity, onResult: (String) -> Unit) {
        if (Build.VERSION.SDK_INT < 28 || biometricStatus(activity) != "available") {
            onResult("unavailable")
            return
        }
        val executor = activity.mainExecutor
        val prompt = android.hardware.biometrics.BiometricPrompt.Builder(activity)
            .setTitle("Muse Hub terkunci")
            .setSubtitle("Verifikasi sidik jari atau wajah untuk membuka")
            .setNegativeButton("Pakai PIN", executor) { _, _ -> onResult("cancelled") }
            .build()
        prompt.authenticate(
            CancellationSignal(), executor,
            object : android.hardware.biometrics.BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(
                    result: android.hardware.biometrics.BiometricPrompt.AuthenticationResult?,
                ) {
                    onResult("ok")
                }

                override fun onAuthenticationError(errorCode: Int, errString: CharSequence?) {
                    onResult(
                        when (errorCode) {
                            android.hardware.biometrics.BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT,
                            android.hardware.biometrics.BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT,
                            -> "lockout"
                            android.hardware.biometrics.BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED,
                            android.hardware.biometrics.BiometricPrompt.BIOMETRIC_ERROR_CANCELED,
                            -> "cancelled"
                            else -> "unavailable"
                        },
                    )
                }
            },
        )
    }
}
