package com.clazepl.musehub

import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Keputusan produk: screenshot diizinkan (tanpa FLAG_SECURE).
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }
}
