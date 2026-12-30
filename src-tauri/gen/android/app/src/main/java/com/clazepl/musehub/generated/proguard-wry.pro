# THIS FILE IS AUTO-GENERATED. DO NOT MODIFY!!

# Copyright 2020-2023 Tauri Programme within The Commons Conservancy
# SPDX-License-Identifier: Apache-2.0
# SPDX-License-Identifier: MIT

-keep class com.clazepl.musehub.* {
  native <methods>;
}

-keep class com.clazepl.musehub.WryActivity {
  public <init>(...);

  void setWebView(com.clazepl.musehub.RustWebView);
  java.lang.Class getAppClass(...);
  int getId();
  java.lang.String getVersion();
  int startActivity(...);
}

-keep class com.clazepl.musehub.Ipc {
  public <init>(...);

  @android.webkit.JavascriptInterface public <methods>;
}

-keep class com.clazepl.musehub.RustWebView {
  public <init>(...);

  void loadUrlMainThread(...);
  void loadHTMLMainThread(...);
  void evalScript(...);
  java.lang.String getCookies(java.lang.String);
  void clearAllBrowsingData();
}

-keep class com.clazepl.musehub.RustWebChromeClient,com.clazepl.musehub.RustWebViewClient {
  public <init>(...);
}
