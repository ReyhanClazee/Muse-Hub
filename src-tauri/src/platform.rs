use std::path::Path;
#[cfg(desktop)]
use uuid::Uuid;

pub fn current_platform_name() -> &'static str {
  #[cfg(target_os = "macos")]
  {
    "macos"
  }
  #[cfg(windows)]
  {
    "windows"
  }
  #[cfg(target_os = "android")]
  {
    "android"
  }
  #[cfg(target_os = "ios")]
  {
    "ios"
  }
  #[cfg(all(
    not(target_os = "macos"),
    not(windows),
    not(target_os = "android"),
    not(target_os = "ios")
  ))]
  {
    "linux"
  }
}

#[cfg(desktop)]
static PREVENT_SLEEP_ACTIVE: std::sync::atomic::AtomicBool =
  std::sync::atomic::AtomicBool::new(false);

#[cfg(all(desktop, not(windows)))]
static SLEEP_INHIBITOR_CHILD: std::sync::OnceLock<std::sync::Mutex<Option<std::process::Child>>> =
  std::sync::OnceLock::new();

#[cfg(windows)]
static WIN_SLEEP_TX: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::mpsc::Sender<bool>>>> =
  std::sync::OnceLock::new();

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
  fn SetThreadExecutionState(es_flags: u32) -> u32;
}

#[cfg(desktop)]
pub fn set_prevent_sleep(enabled: bool) {
  PREVENT_SLEEP_ACTIVE.store(enabled, std::sync::atomic::Ordering::SeqCst);
  #[cfg(target_os = "macos")]
  {
    let lock = SLEEP_INHIBITOR_CHILD.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
      let alive = guard
        .as_mut()
        .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
      if enabled {
        if !alive {
          *guard = None;
          let pid = std::process::id().to_string();
          if let Ok(child) = std::process::Command::new("/usr/bin/caffeinate")
            .args(["-i", "-s", "-w", &pid])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
          {
            *guard = Some(child);
          }
        }
      } else if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
      }
    }
  }
  #[cfg(windows)]
  {
    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    let lock = WIN_SLEEP_TX.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
      if guard.is_none() && enabled {
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        if std::thread::Builder::new()
          .name("musehub-sleep-guard".to_string())
          .spawn(move || {
            while let Ok(on) = rx.recv() {
              let flags = if on {
                ES_CONTINUOUS | ES_SYSTEM_REQUIRED
              } else {
                ES_CONTINUOUS
              };
              unsafe {
                let _ = SetThreadExecutionState(flags);
              }
            }
            unsafe {
              let _ = SetThreadExecutionState(ES_CONTINUOUS);
            }
          })
          .is_ok()
        {
          *guard = Some(tx);
        }
      }
      if let Some(tx) = guard.as_ref() {
        let _ = tx.send(enabled);
      }
    }
  }
  #[cfg(all(desktop, not(target_os = "macos"), not(windows)))]
  {
    let lock = SLEEP_INHIBITOR_CHILD.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = lock.lock() {
      let alive = guard
        .as_mut()
        .is_some_and(|c| matches!(c.try_wait(), Ok(None)));
      if enabled {
        if !alive {
          *guard = None;
          if let Ok(child) = std::process::Command::new("systemd-inhibit")
            .args([
              "--what=idle:sleep",
              "--why=Prevent sleep enabled",
              "--mode=block",
              "cat",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
          {
            *guard = Some(child);
          }
        }
      } else if let Some(mut child) = guard.take() {
        let _ = child.kill();
        let _ = child.wait();
      }
    }
  }
}

#[cfg(target_os = "macos")]
pub fn disable_macos_app_nap() {
  use objc2::rc::Retained;
  use objc2::runtime::{AnyClass, AnyObject};
  use objc2_foundation::NSString;
  use std::sync::OnceLock;

  // NSActivityUserInitiatedAllowingIdleSystemSleep (verified in macOS SDK NSProcessInfo.h):
  // prevents App Nap throttling while preserving normal system idle sleep.
  const NS_ACTIVITY_USER_INITIATED_ALLOWING_IDLE_SYSTEM_SLEEP: u64 =
    0x00FF_FFFFu64 & !(1u64 << 20);
  static MACOS_APP_NAP_ACTIVITY: OnceLock<usize> = OnceLock::new();
  if MACOS_APP_NAP_ACTIVITY.get().is_some() {
    return;
  }
  unsafe {
    let Some(cls) = AnyClass::get(c"NSProcessInfo") else {
      return;
    };
    let info: *mut AnyObject = objc2::msg_send![cls, processInfo];
    if info.is_null() {
      return;
    }
    let reason = NSString::from_str("Keep embedded AI session WebViews responsive");
    let activity: Option<Retained<AnyObject>> = objc2::msg_send![
      info,
      beginActivityWithOptions: NS_ACTIVITY_USER_INITIATED_ALLOWING_IDLE_SYSTEM_SLEEP,
      reason: &*reason
    ];
    if let Some(act) = activity {
      let raw = Retained::into_raw(act) as usize;
      let _ = MACOS_APP_NAP_ACTIVITY.set(raw);
    }
  }
}

#[cfg(desktop)]
pub fn shutdown_prevent_sleep() {
  set_prevent_sleep(false);
}

#[cfg(desktop)]
pub fn open_external_browser(url: &str) -> Result<(), String> {
  let clean = url.trim();
  if clean.is_empty() {
    return Err("目标链接为空".to_string());
  }
  #[cfg(target_os = "macos")]
  {
    let out = std::process::Command::new("/usr/bin/open")
      .arg("-u")
      .arg(clean)
      .output();
    match out {
      Ok(o) if o.status.success() => return Ok(()),
      Ok(o) => {
        let out2 = std::process::Command::new("/usr/bin/open")
          .arg(clean)
          .output();
        if matches!(out2, Ok(ref o2) if o2.status.success()) {
          return Ok(());
        }
        let escaped = clean.replace('\\', "\\\\").replace('"', "\\\"");
        let out3 = std::process::Command::new("/usr/bin/osascript")
          .arg("-e")
          .arg(format!("open location \"{escaped}\""))
          .output();
        if matches!(out3, Ok(ref o3) if o3.status.success()) {
          return Ok(());
        }
        let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
        return Err(if err.is_empty() {
          format!("打开系统浏览器失败 (exit {})", o.status)
        } else {
          format!("打开系统浏览器失败: {err}")
        });
      }
      Err(_) => {}
    }
  }
  #[cfg(windows)]
  {
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", clean]).spawn().map(|_| ()).map_err(|e| format!("打开系统浏览器失败: {e}"))
  }
  #[cfg(not(windows))]
  {
    std::process::Command::new("xdg-open").arg(clean).spawn().map(|_| ()).map_err(|e| format!("打开系统浏览器失败: {e}"))
  }
}


pub fn parse_account_timezone(raw: &str) -> Result<Option<String>, String> {
  let trimmed = raw.trim();
  if trimmed.is_empty() {
    return Ok(None);
  }
  let invalid = || {
    "时区格式无效，请使用 IANA 时区名称（例如 America/New_York、Asia/Tokyo）".to_string()
  };
  if trimmed.len() > 64
    || !trimmed
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'/'))
  {
    return Err(invalid());
  }
  if trimmed.eq_ignore_ascii_case("UTC") || trimmed.eq_ignore_ascii_case("GMT") {
    return Ok(Some(trimmed.to_ascii_uppercase()));
  }
  if !trimmed.contains('/')
    || trimmed.starts_with('/')
    || trimmed.ends_with('/')
    || trimmed.contains("//")
    || trimmed.contains("..")
  {
    return Err(invalid());
  }
  Ok(Some(trimmed.to_string()))
}

#[cfg_attr(all(not(desktop), not(mobile)), allow(dead_code))]
pub fn build_timezone_override_init_js(timezone: &str) -> String {
  let tz_json = serde_json::to_string(timezone).unwrap_or_else(|_| "\"UTC\"".to_string());
  format!(
    r#"(() => {{
  const TZ = {tz_json};
  const NativeDate = window.Date;
  const NativeIntl = window.Intl;
  if (!NativeDate || !NativeIntl || !NativeIntl.DateTimeFormat) return;
  const NativeDTF = NativeIntl.DateTimeFormat;
  try {{
    new NativeDTF('en-US', {{ timeZone: TZ }});
  }} catch (_) {{
    return;
  }}

  const nativeResolvedOptions = NativeDTF.prototype.resolvedOptions;
  const nativeFormat = NativeDTF.prototype.format;
  const nativeFormatToParts = NativeDTF.prototype.formatToParts;
  const nativeValueOf = NativeDate.prototype.valueOf;
  const nativeGetUTCFullYear = NativeDate.prototype.getUTCFullYear;
  const nativeGetUTCMonth = NativeDate.prototype.getUTCMonth;
  const nativeGetUTCDate = NativeDate.prototype.getUTCDate;
  const nativeGetUTCDay = NativeDate.prototype.getUTCDay;
  const nativeGetUTCHours = NativeDate.prototype.getUTCHours;
  const nativeGetUTCMinutes = NativeDate.prototype.getUTCMinutes;
  const nativeGetUTCSeconds = NativeDate.prototype.getUTCSeconds;
  const nativeGetUTCMilliseconds = NativeDate.prototype.getUTCMilliseconds;
  const nativeSetTime = NativeDate.prototype.setTime;
  const nativeToLocaleString = NativeDate.prototype.toLocaleString;
  const nativeToLocaleDateString = NativeDate.prototype.toLocaleDateString;
  const nativeToLocaleTimeString = NativeDate.prototype.toLocaleTimeString;

  const partsFmt = new NativeDTF('en-US', {{
    timeZone: TZ,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23'
  }});

  let longNameFmt = null;
  try {{
    longNameFmt = new NativeDTF('en-US', {{ timeZone: TZ, timeZoneName: 'long' }});
  }} catch (_) {{}}

  const getOffsetMinutes = (ms) => {{
    if (!Number.isFinite(ms)) return 0;
    const parts = nativeFormatToParts.call(partsFmt, new NativeDate(ms));
    let y = 1970, mo = 1, d = 1, h = 0, mi = 0, s = 0;
    for (let i = 0; i < parts.length; i++) {{
      const p = parts[i];
      if (p.type === 'year') y = Number(p.value);
      else if (p.type === 'month') mo = Number(p.value);
      else if (p.type === 'day') d = Number(p.value);
      else if (p.type === 'hour') h = Number(p.value) % 24;
      else if (p.type === 'minute') mi = Number(p.value);
      else if (p.type === 'second') s = Number(p.value);
    }}
    const wallUtc = NativeDate.UTC(y, mo - 1, d, h, mi, s);
    const realSec = Math.floor(ms / 1000) * 1000;
    return Math.round((realSec - wallUtc) / 60000);
  }};

  const shiftedUtcDate = (dateObj) => {{
    const ms = nativeValueOf.call(dateObj);
    if (!Number.isFinite(ms)) return null;
    const offsetMin = getOffsetMinutes(ms);
    return new NativeDate(ms - offsetMin * 60000);
  }};

  const injectTzOpt = (options) => {{
    if (!options || typeof options !== 'object') return {{ timeZone: TZ }};
    if (options.timeZone === undefined) return Object.assign({{}}, options, {{ timeZone: TZ }});
    return options;
  }};

  const WrappedDTF = function DateTimeFormat(locales, options) {{
    const nextOpts = injectTzOpt(options);
    if (new.target) {{
      return new NativeDTF(locales, nextOpts);
    }}
    return NativeDTF(locales, nextOpts);
  }};
  WrappedDTF.prototype = NativeDTF.prototype;
  WrappedDTF.supportedLocalesOf = NativeDTF.supportedLocalesOf.bind(NativeDTF);
  try {{
    Object.defineProperty(NativeIntl, 'DateTimeFormat', {{
      configurable: true,
      writable: true,
      value: WrappedDTF
    }});
  }} catch (_) {{}}

  const pad2 = (n) => (n < 10 ? '0' + n : String(n));
  const pad4 = (n) => {{
    const sign = n < 0 ? '-' : '';
    const abs = String(Math.abs(n)).padStart(4, '0');
    return sign + abs;
  }};
  const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

  const formatGmtSuffix = (ms) => {{
    const offsetMin = getOffsetMinutes(ms);
    const west = offsetMin;
    const total = Math.abs(west);
    const hh = pad2(Math.floor(total / 60));
    const mm = pad2(total % 60);
    const sign = west <= 0 ? '+' : '-';
    let tzLabel = TZ;
    if (longNameFmt) {{
      try {{
        const ps = nativeFormatToParts.call(longNameFmt, new NativeDate(ms));
        const tn = ps.find((x) => x.type === 'timeZoneName');
        if (tn && tn.value) tzLabel = tn.value;
      }} catch (_) {{}}
    }}
    return 'GMT' + sign + hh + mm + ' (' + tzLabel + ')';
  }};

  const dp = NativeDate.prototype;
  dp.getTimezoneOffset = function () {{
    const ms = nativeValueOf.call(this);
    if (!Number.isFinite(ms)) return NaN;
    return getOffsetMinutes(ms);
  }};
  dp.getFullYear = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCFullYear.call(s) : NaN; }};
  dp.getMonth = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCMonth.call(s) : NaN; }};
  dp.getDate = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCDate.call(s) : NaN; }};
  dp.getDay = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCDay.call(s) : NaN; }};
  dp.getHours = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCHours.call(s) : NaN; }};
  dp.getMinutes = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCMinutes.call(s) : NaN; }};
  dp.getSeconds = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCSeconds.call(s) : NaN; }};
  dp.getMilliseconds = function () {{ const s = shiftedUtcDate(this); return s ? nativeGetUTCMilliseconds.call(s) : NaN; }};

  const applyWallUpdate = (targetDate, y, m, d, h, mi, sec, msPart) => {{
    const guess = NativeDate.UTC(y, m, d, h, mi, sec, msPart);
    if (!Number.isFinite(guess)) return nativeSetTime.call(targetDate, NaN);
    const off1 = getOffsetMinutes(guess);
    const utc1 = guess + off1 * 60000;
    const off2 = getOffsetMinutes(utc1);
    return nativeSetTime.call(targetDate, guess + off2 * 60000);
  }};
  dp.setFullYear = function (y, m, d) {{
    const s = shiftedUtcDate(this);
    if (!s) return NaN;
    return applyWallUpdate(
      this,
      y,
      m === undefined ? nativeGetUTCMonth.call(s) : m,
      d === undefined ? nativeGetUTCDate.call(s) : d,
      nativeGetUTCHours.call(s),
      nativeGetUTCMinutes.call(s),
      nativeGetUTCSeconds.call(s),
      nativeGetUTCMilliseconds.call(s)
    );
  }};
  dp.setMonth = function (m, d) {{
    const s = shiftedUtcDate(this);
    if (!s) return NaN;
    return applyWallUpdate(
      this,
      nativeGetUTCFullYear.call(s),
      m,
      d === undefined ? nativeGetUTCDate.call(s) : d,
      nativeGetUTCHours.call(s),
      nativeGetUTCMinutes.call(s),
      nativeGetUTCSeconds.call(s),
      nativeGetUTCMilliseconds.call(s)
    );
  }};
  dp.setDate = function (d) {{
    const s = shiftedUtcDate(this);
    if (!s) return NaN;
    return applyWallUpdate(
      this,
      nativeGetUTCFullYear.call(s),
      nativeGetUTCMonth.call(s),
      d,
      nativeGetUTCHours.call(s),
      nativeGetUTCMinutes.call(s),
      nativeGetUTCSeconds.call(s),
      nativeGetUTCMilliseconds.call(s)
    );
  }};
  dp.setHours = function (h, mi, sec, msPart) {{
    const s = shiftedUtcDate(this);
    if (!s) return NaN;
    return applyWallUpdate(
      this,
      nativeGetUTCFullYear.call(s),
      nativeGetUTCMonth.call(s),
      nativeGetUTCDate.call(s),
      h,
      mi === undefined ? nativeGetUTCMinutes.call(s) : mi,
      sec === undefined ? nativeGetUTCSeconds.call(s) : sec,
      msPart === undefined ? nativeGetUTCMilliseconds.call(s) : msPart
    );
  }};
  dp.setMinutes = function (mi, sec, msPart) {{
    const s = shiftedUtcDate(this);
    if (!s) return NaN;
    return applyWallUpdate(
      this,
      nativeGetUTCFullYear.call(s),
      nativeGetUTCMonth.call(s),
      nativeGetUTCDate.call(s),
      nativeGetUTCHours.call(s),
      mi,
      sec === undefined ? nativeGetUTCSeconds.call(s) : sec,
      msPart === undefined ? nativeGetUTCMilliseconds.call(s) : msPart
    );
  }};

  dp.toDateString = function () {{
    const s = shiftedUtcDate(this);
    if (!s) return 'Invalid Date';
    return WEEKDAYS[nativeGetUTCDay.call(s)] + ' ' + MONTHS[nativeGetUTCMonth.call(s)] + ' ' + pad2(nativeGetUTCDate.call(s)) + ' ' + pad4(nativeGetUTCFullYear.call(s));
  }};
  dp.toTimeString = function () {{
    const ms = nativeValueOf.call(this);
    const s = shiftedUtcDate(this);
    if (!s || !Number.isFinite(ms)) return 'Invalid Date';
    return pad2(nativeGetUTCHours.call(s)) + ':' + pad2(nativeGetUTCMinutes.call(s)) + ':' + pad2(nativeGetUTCSeconds.call(s)) + ' ' + formatGmtSuffix(ms);
  }};
  dp.toString = function () {{
    const s = shiftedUtcDate(this);
    if (!s) return 'Invalid Date';
    return dp.toDateString.call(this) + ' ' + dp.toTimeString.call(this);
  }};
  dp.toLocaleString = function (locales, options) {{
    return nativeToLocaleString.call(this, locales, injectTzOpt(options));
  }};
  dp.toLocaleDateString = function (locales, options) {{
    return nativeToLocaleDateString.call(this, locales, injectTzOpt(options));
  }};
  dp.toLocaleTimeString = function (locales, options) {{
    return nativeToLocaleTimeString.call(this, locales, injectTzOpt(options));
  }};

  const _origResolved = nativeResolvedOptions;
  if (typeof _origResolved === 'function') {{
    NativeDTF.prototype.resolvedOptions = function () {{
      return _origResolved.call(this);
    }};
  }}
  void nativeFormat;
}})();"#
  )
}


fn unescape_template_braces(s: &str) -> String {
  s.replace("%7B", "{")
    .replace("%7b", "{")
    .replace("%7D", "}")
    .replace("%7d", "}")
}


#[cfg(windows)]
pub const WINDOWS_DEFAULT_ACCOUNT_BROWSER_ARGS: &str =
  "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
   --disable-background-timer-throttling \
   --disable-renderer-backgrounding \
   --disable-backgrounding-occluded-windows \
   --autoplay-policy=no-user-gesture-required \
   --disk-cache-size=33554432 --media-cache-size=16777216";


// Fungsi manager Windows di bawah dulu hilang dari sumber sehingga
// desktop tidak compile tanpa cherry-pick. Implementasi minimal
// jujur: flag render perangkat lunak, argumen browser, zoom kunci,
// pemulihan = tampil+muat ulang bila UI manager tidak mount.
#[cfg(windows)]
pub fn windows_manager_sw_flag_path(base_dir: &std::path::Path) -> std::path::PathBuf {
  base_dir.join("manager-sw-render.flag")
}

#[cfg(windows)]
pub fn windows_manager_should_use_sw_render(base_dir: &std::path::Path) -> bool {
  windows_manager_sw_flag_path(base_dir).exists()
}

#[cfg(windows)]
pub fn windows_manager_webview_args(sw_mode: bool) -> String {
  if sw_mode {
    format!("{WINDOWS_DEFAULT_ACCOUNT_BROWSER_ARGS} --disable-gpu --disable-gpu-compositing")
  } else {
    WINDOWS_DEFAULT_ACCOUNT_BROWSER_ARGS.to_string()
  }
}

#[cfg(windows)]
pub fn configure_windows_manager_webview_background(webview: &tauri::Webview) {
  let _ = webview.show();
}

#[cfg(windows)]
pub fn lock_windows_manager_webview_zoom(webview: &tauri::Webview, zoom: f64) {
  let _ = webview.set_zoom(zoom.clamp(0.5, 2.0));
}

#[cfg(windows)]
pub fn attach_windows_manager_recovery(
  webview: &tauri::Webview,
  _sw_flag_path: std::path::PathBuf,
  _on_recover: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
) {
  // Pemulihan nyata dijalankan watchdog di lib.rs (force show/reload
  // lalu buat ulang mode SW); di sini cukup pastikan webview tampil.
  let _ = webview.show();
}

#[cfg(windows)]
pub fn force_show_and_reload_windows_webview(webview: &tauri::Webview) {
  let _ = webview.show();
  if let Ok(url) = webview.url() {
    let _ = webview.navigate(url);
  }
}

#[cfg(windows)]
fn windows_browser_switch(arg: &str) -> Option<(&str, &str)> {
  let arg = arg.trim();
  let switch = arg.strip_prefix("--").or_else(|| arg.strip_prefix(['-', '/']))?;
  Some(switch.split_once('=').unwrap_or((switch, "")))
}


#[cfg(windows)]
pub fn windows_webview_options_in_use(error: &tauri::Error) -> bool {
  use windows::Win32::Foundation::ERROR_INVALID_STATE;

  let tauri::Error::Runtime(tauri_runtime::Error::CreateWebview(inner)) = error else {
    return false;
  };
  matches!(
    inner.downcast_ref::<wry::Error>(),
    Some(wry::Error::WebView2Error(webview2_com::Error::WindowsError(inner)))
      if inner.code() == ERROR_INVALID_STATE.to_hresult()
  )
}

#[cfg(windows)]
#[derive(Default)]
struct WindowsAccountWebView {
  create_lock: tokio::sync::Mutex<()>,
  browser_exit: std::sync::Mutex<Option<(u32, tokio::sync::watch::Receiver<bool>)>>,
}

#[cfg(windows)]
pub async fn create_windows_account_webview(
  window: &tauri::Window,
  profile_dir: &Path,
  position: tauri::LogicalPosition<f64>,
  size: tauri::LogicalSize<f64>,
  mut build: impl FnMut() -> Result<tauri::webview::WebviewBuilder<tauri::Wry>, String>,
) -> Result<tauri::Webview, String> {
  use std::collections::HashMap;
  use std::path::PathBuf;
  use std::sync::{Arc, Mutex, OnceLock};

  static PROFILES: OnceLock<Mutex<HashMap<PathBuf, Arc<WindowsAccountWebView>>>> = OnceLock::new();
  let profile = {
    let mut profiles = PROFILES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    profiles.retain(|_, profile| Arc::strong_count(profile) > 1
      || profile.browser_exit.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(_, receiver)| {
        !*receiver.borrow() && receiver.has_changed().is_ok()
      }));
    Arc::clone(profiles.entry(profile_dir.to_path_buf()).or_default())
  };
  let _guard = profile.create_lock.lock().await;
  let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(12);
  loop {
    match window.add_child(build()?, position, size) {
      Ok(webview) => {
        return Ok(webview);
      }
      Err(error) if windows_webview_options_in_use(&error) => {
        if tokio::time::Instant::now() >= deadline {
          return Err("MH-LOGIN-05 sesi WebView2 lama akun ini belum keluar, tunggu sebentar lalu coba lagi.".to_string());
        }
        let exit = profile.browser_exit.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
          .filter(|(_, receiver)| !*receiver.borrow() && receiver.has_changed().is_ok())
          .map(|(_, receiver)| receiver.clone());
        if let Some(mut exit) = exit {
          let _ = tokio::time::timeout_at(
            deadline.min(tokio::time::Instant::now() + std::time::Duration::from_millis(500)),
            exit.changed(),
          ).await;
        } else {
          tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
      }
      Err(error) => return Err(format!("MH-LOGIN-02 gagal membuat jendela login Muse: {error}")),
    }
  }
}

#[cfg(windows)]
async fn register_windows_browser_exit(
  webview: &tauri::Webview,
  profile: std::sync::Arc<WindowsAccountWebView>,
) {
  use std::sync::atomic::{AtomicI64, Ordering};
  use std::sync::Arc;
  use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment5;
  use webview2_com::BrowserProcessExitedEventHandler;
  use windows::core::Interface;

  let _ = webview.with_webview(move |view| unsafe {
    let register = || -> windows::core::Result<()> {
      let mut pid = 0;
      view.controller().CoreWebView2()?.BrowserProcessId(&mut pid)?;
      let mut tracked = profile.browser_exit.lock().unwrap_or_else(|e| e.into_inner());
      if tracked.as_ref().is_some_and(|(previous_pid, receiver)| {
        *previous_pid == pid && !*receiver.borrow() && receiver.has_changed().is_ok()
      }) {
        return Ok(());
      }
      let environment = view.environment().cast::<ICoreWebView2Environment5>()?;
      let (exited, receiver) = tokio::sync::watch::channel(false);
      let token = Arc::new(AtomicI64::new(0));
      let handler_token = Arc::clone(&token);
      let handler_environment = environment.clone();
      let handler = BrowserProcessExitedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()); };
        let mut exited_pid = 0;
        args.BrowserProcessId(&mut exited_pid)?;
        if exited_pid == pid {
          exited.send_replace(true);
          let _ = handler_environment.remove_BrowserProcessExited(handler_token.load(Ordering::Relaxed));
        }
        Ok(())
      }));
      let mut event_token = 0;
      environment.add_BrowserProcessExited(&handler, &mut event_token)?;
      token.store(event_token, Ordering::Relaxed);
      *tracked = Some((pid, receiver));
      Ok(())
    };
    let _ = register();
  });
}

#[cfg(windows)]
pub async fn on_windows_navigation_completed(
  webview: &tauri::Webview,
  on_completed: impl Fn(Result<url::Url, ()>) + Send + 'static,
) -> Result<(), String> {
  use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2NavigationCompletedEventArgs2, COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED, COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN};
  use webview2_com::{take_pwstr, NavigationCompletedEventHandler};
  use windows::core::{Interface, BOOL, PWSTR};

  let (sender, receiver) = tokio::sync::oneshot::channel();
  webview
    .with_webview(move |platform_view| unsafe {
      let result = platform_view.controller().CoreWebView2().and_then(|core| {
        let handler = NavigationCompletedEventHandler::create(Box::new(move |view, args| {
          let (Some(view), Some(args)) = (view, args) else {
            return Ok(()); };
          let mut success = BOOL::default();
          args.IsSuccess(&mut success)?;
          let mut status = Default::default();
          args.WebErrorStatus(&mut status)?;
          let mut http_status = 0;
          if !success.as_bool() {
            let _ = args
              .cast::<ICoreWebView2NavigationCompletedEventArgs2>()
              .and_then(|args| args.HttpStatusCode(&mut http_status));
          }
          if http_status == 407
          {
            on_completed(Err(()));
          } else if success.as_bool() || http_status != 0 {
            let mut source = PWSTR::null();
            view.Source(&mut source)?;
            if let Ok(url) = url::Url::parse(&take_pwstr(source)) {
              if url.as_str() != "about:blank" {
                on_completed(Ok(url));
              }
            }
          } else if !matches!(
            status,
            COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN | COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
          ) {
            on_completed(Err(()));
          }
          Ok(())
        }));
        core.add_NavigationCompleted(&handler, &mut 0)
      });
      let _ = sender.send(result);
    })
    .map_err(|err| format!("访问 Windows WebView2 失败: {err}"))?;
  receiver
    .await
    .map_err(|_| "注册 Windows WebView2 导航事件中断".to_string())?
    .map_err(|err| format!("注册 Windows WebView2 导航事件失败: {err}"))
}


#[cfg(target_os = "macos")]
fn should_fail_macos_navigation(domain: &str, code: isize) -> bool {
  !((domain == "NSURLErrorDomain" && code == -999)
    || (domain == "WebKitErrorDomain" && code == 102))
}

#[cfg(target_os = "macos")]
mod macos_nav_delegate {
  use super::should_fail_macos_navigation;
  use objc2::rc::{Retained, Weak};
  use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, Sel};
  use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
  use objc2_foundation::{NSError, NSString};
  use objc2_web_kit::WKWebView;
  use std::panic::{catch_unwind, AssertUnwindSafe};


  define_class!(


  );


  pub(super) unsafe fn attach_macos_nav_delegate(
    view: &WKWebView,
    on_failed: Option<Box<dyn Fn() + Send + 'static>>,
  ) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or_else(|| "当前不在 macOS 主线程".to_string())?;
    let view_ptr = (view as *const WKWebView) as *mut AnyObject;
    let assoc_ptr = objc2::ffi::objc_getAssociatedObject(
      view_ptr,
    );
    let prev: Option<Retained<AnyObject>> = msg_send![view, navigationDelegate];
    let inner = if let Some(prev_obj) = prev.as_deref() {
      let prev_raw = (prev_obj as *const AnyObject) as *mut AnyObject;
      if !assoc_ptr.is_null() && std::ptr::eq(prev_raw, assoc_ptr) {
      } else {
        Some(Weak::new(prev_obj))
      }
    } else {
      None
    };
    let set = allocated.set_ivars(MuseHubNavigationDelegateIvars {
      inner,
      on_fail: on_failed.map(|f| f as Box<dyn Fn()>),
    });
    objc2::ffi::objc_setAssociatedObject(
      view_ptr,
      objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
    );
    Ok(())
  }

  pub(super) unsafe fn detach_macos_nav_delegate(view: &WKWebView) {
    if MainThreadMarker::new().is_none() {
      return;
    }
    let view_ptr = (view as *const WKWebView) as *mut AnyObject;
    let assoc_ptr = objc2::ffi::objc_getAssociatedObject(
      view_ptr,
    );
    let cur: Option<Retained<AnyObject>> = msg_send![view, navigationDelegate];
    if let Some(cur_obj) = cur.as_deref() {
      let cur_raw = (cur_obj as *const AnyObject) as *mut AnyObject;
      if !assoc_ptr.is_null() && std::ptr::eq(cur_raw, assoc_ptr) {
        let _: () = msg_send![view, setNavigationDelegate: std::ptr::null_mut::<AnyObject>()];
      }
    }
    objc2::ffi::objc_setAssociatedObject(
      view_ptr,
      std::ptr::null_mut(),
      objc2::ffi::OBJC_ASSOCIATION_ASSIGN,
    );
  }
}

#[cfg(target_os = "macos")]
pub fn detach_macos_navigation_delegate(webview: &tauri::Webview) {
  use objc2_web_kit::WKWebView;
  let _ = webview.with_webview(|platform_view| unsafe {
    let raw = platform_view.inner();
    if raw.is_null() {
      return;
    }
    let view: &WKWebView = &*raw.cast();
    macos_nav_delegate::detach_macos_nav_delegate(view);
  });
}

#[cfg(target_os = "macos")]
pub fn detach_macos_popup_navigation_delegate(window: &tauri::WebviewWindow) {
  use objc2_web_kit::WKWebView;
  let _ = window.with_webview(|platform_view| unsafe {
    let raw = platform_view.inner();
    if raw.is_null() {
      return;
    }
    let view: &WKWebView = &*raw.cast();
    macos_nav_delegate::detach_macos_nav_delegate(view);
  });
}

#[cfg(target_os = "macos")]
pub fn raise_macos_webview_to_front(webview: &tauri::Webview) {
  let _ = webview.with_webview(|platform_wv| unsafe {
    let raw = platform_wv.inner();
    if raw.is_null() {
      return;
    }
    let ns_view: &objc2_app_kit::NSView = &*raw.cast();
    if let Some(superview) = ns_view.superview() {
      let subviews: *mut objc2::runtime::AnyObject = objc2::msg_send![&*superview, subviews];
      if !subviews.is_null() {
        let last: *mut objc2::runtime::AnyObject = objc2::msg_send![subviews, lastObject];
        if std::ptr::eq(last, (ns_view as *const objc2_app_kit::NSView).cast()) {
          return;
        }
      }
      superview.addSubview(ns_view);
    }
  });
}

#[cfg(target_os = "macos")]
pub fn apply_macos_webview_bottom_corners(webview: &tauri::Webview, radius: f64) {
  let _ = webview.with_webview(move |platform_wv| unsafe {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    let ns_view: *mut AnyObject = platform_wv.inner().cast();
    if ns_view.is_null() {
      return;
    }
    let _: () = msg_send![ns_view, setWantsLayer: Bool::YES];
    let layer: *mut AnyObject = msg_send![ns_view, layer];
    if layer.is_null() {
      return;
    }
    let flipped: Bool = msg_send![layer, isGeometryFlipped];
    let mask: usize = if flipped.as_bool() { 12usize } else { 3usize };
    let _: () = msg_send![layer, setCornerRadius: radius];
    let _: () = msg_send![layer, setMasksToBounds: Bool::YES];
    let _: () = msg_send![layer, setMaskedCorners: mask];
  });
}

#[cfg(target_os = "macos")]
mod macos_traffic_lights {
  use objc2::rc::{Retained, Weak};
  use objc2::runtime::AnyObject;
  use objc2::{class, msg_send, MainThreadMarker};
  use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
  use std::cell::{Cell, RefCell};
  use std::collections::HashMap;
  use std::panic::{catch_unwind, AssertUnwindSafe};

  struct WindowTrafficLightState {
    window: Weak<AnyObject>,
    x: f64,
    center_y: f64,
    installed: bool,
    in_fullscreen: bool,
    pending_async: bool,
    observers: Vec<usize>,
    close_observer: Option<usize>,
  }

  thread_local! {
    static IN_REPOSITION: Cell<bool> = const { Cell::new(false) };
    static STATES: RefCell<HashMap<usize, WindowTrafficLightState>> = RefCell::new(HashMap::new());
  }

  unsafe fn apply_layout(ns_window: *mut AnyObject, x: f64, center_y: f64) {
    if ns_window.is_null() || MainThreadMarker::new().is_none() {
      return;
    }
    let already_running = IN_REPOSITION.with(|flag| {
      if flag.get() {
        true
      } else {
        flag.set(true);
        false
      }
    });
    if already_running {
      return;
    }

    struct ResetGuard;
    impl Drop for ResetGuard {
      fn drop(&mut self) {
        IN_REPOSITION.with(|flag| flag.set(false));
      }
    }
    let _guard = ResetGuard;

    const NS_WINDOW_STYLE_MASK_FULL_SCREEN: usize = 1 << 14;
    let style_mask: usize = msg_send![ns_window, styleMask];
    if (style_mask & NS_WINDOW_STYLE_MASK_FULL_SCREEN) != 0 {
      return;
    }

    let close: *mut AnyObject = msg_send![ns_window, standardWindowButton: 0usize];
    let mini: *mut AnyObject = msg_send![ns_window, standardWindowButton: 1usize];
    let zoom: *mut AnyObject = msg_send![ns_window, standardWindowButton: 2usize];
    if close.is_null() || mini.is_null() || zoom.is_null() {
      return;
    }
    let titlebar_view: *mut AnyObject = msg_send![close, superview];
    if titlebar_view.is_null() {
      return;
    }
    let titlebar_container: *mut AnyObject = msg_send![titlebar_view, superview];
    let win_frame: NSRect = msg_send![ns_window, frame];
    let container_h = (center_y + 25.0).max(52.0);
    let rect_differs = |a: NSRect, b: NSRect| {
      (a.origin.x - b.origin.x).abs() > 0.25
        || (a.origin.y - b.origin.y).abs() > 0.25
        || (a.size.width - b.size.width).abs() > 0.25
        || (a.size.height - b.size.height).abs() > 0.25
    };
    if !titlebar_container.is_null() && win_frame.size.width > 0.0 {
      let theme_frame: *mut AnyObject = msg_send![titlebar_container, superview];
      let container_y = if !theme_frame.is_null() {
        let theme_flipped: objc2::runtime::Bool = msg_send![theme_frame, isFlipped];
        if theme_flipped.as_bool() {
          0.0
        } else {
          (win_frame.size.height - container_h).max(0.0)
        }
      } else {
        (win_frame.size.height - container_h).max(0.0)
      };
      let new_container = NSRect::new(
        NSPoint::new(0.0, container_y),
        NSSize::new(win_frame.size.width, container_h),
      );
      let cur_container: NSRect = msg_send![titlebar_container, frame];
      if rect_differs(cur_container, new_container) {
        let _: () = msg_send![titlebar_container, setFrame: new_container];
      }
      let new_tb_frame = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(win_frame.size.width, container_h),
      );
      let cur_tb_frame: NSRect = msg_send![titlebar_view, frame];
      if rect_differs(cur_tb_frame, new_tb_frame) {
        let _: () = msg_send![titlebar_view, setFrame: new_tb_frame];
      }
    }
    let tb_frame: NSRect = msg_send![titlebar_view, frame];
    let tb_h = if tb_frame.size.height > 0.0 {
      tb_frame.size.height
    } else {
      container_h
    };
    let flipped: objc2::runtime::Bool = msg_send![titlebar_view, isFlipped];
    let space = 20.0_f64;

    for (idx, btn) in [close, mini, zoom].into_iter().enumerate() {
      let btn_frame: NSRect = msg_send![btn, frame];
      let btn_h = if btn_frame.size.height > 0.0 {
        btn_frame.size.height
      } else {
        12.0
      };
      let target_x = x + (idx as f64) * space;
      let target_y = if flipped.as_bool() {
        (center_y - btn_h * 0.5).max(0.0)
      } else {
        (tb_h - center_y - btn_h * 0.5).max(0.0)
      };
      if (btn_frame.origin.x - target_x).abs() > 0.25 || (btn_frame.origin.y - target_y).abs() > 0.25
      {
        let _: () = msg_send![btn, setFrameOrigin: NSPoint::new(target_x, target_y)];
      }
    }
  }

  unsafe fn schedule_async_apply(win_key: usize) {
    if MainThreadMarker::new().is_none() || IN_REPOSITION.with(|f| f.get()) {
      return;
    }
    let should_schedule = STATES.with(|cell| {
      let Ok(mut map) = cell.try_borrow_mut() else {
        return false;
      };
      let Some(state) = map.get_mut(&win_key) else {
        return false;
      };
      if state.in_fullscreen || state.pending_async {
        return false;
      }
      state.pending_async = true;
      true
    });
    if !should_schedule {
      return;
    }
    let run_loop: *mut AnyObject = msg_send![class!(NSRunLoop), mainRunLoop];
    if run_loop.is_null() {
      STATES.with(|cell| {
        if let Ok(mut map) = cell.try_borrow_mut() {
          if let Some(state) = map.get_mut(&win_key) {
            state.pending_async = false;
          }
        }
      });
      return;
    }
    let common_mode = NSString::from_str("kCFRunLoopCommonModes");
    let modes: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: &*common_mode];
    let block = block2::RcBlock::new(move || {
      let _ = catch_unwind(AssertUnwindSafe(|| {
        if MainThreadMarker::new().is_none() {
          return;
        }
        let action: Option<(Retained<AnyObject>, f64, f64)> = STATES.with(|cell| {
          let Ok(mut map) = cell.try_borrow_mut() else {
            return None;
          };
          let state = map.get_mut(&win_key)?;
          state.pending_async = false;
          if state.in_fullscreen {
            return None;
          }
          let win = state.window.load()?;
          Some((win, state.x, state.center_y))
        });
        if let Some((win, tx, ty)) = action {
          unsafe { apply_layout(Retained::as_ptr(&win) as *mut AnyObject, tx, ty) };
        }
      }));
    });
    let _: () = msg_send![run_loop, performInModes: modes, block: &*block];
  }

  unsafe fn register_frame_observer(
    center: *mut AnyObject,
    view: *mut AnyObject,
    win_key: usize,
  ) -> Option<usize> {
    if view.is_null() {
      return None;
    }
    let _: () = msg_send![view, setPostsFrameChangedNotifications: objc2::runtime::Bool::YES];
    let ns_name = NSString::from_str("NSViewFrameDidChangeNotification");
    let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
      let _ = catch_unwind(AssertUnwindSafe(|| {
        unsafe { schedule_async_apply(win_key) };
      }));
    });
    let null_queue: *mut AnyObject = std::ptr::null_mut();
    let token: *mut AnyObject = msg_send![
      center,
      addObserverForName: &*ns_name,
      object: view,
      queue: null_queue,
      usingBlock: &*block
    ];
    if token.is_null() {
      None
    } else {
      let _: *mut AnyObject = msg_send![token, retain];
      Some(token as usize)
    }
  }

  unsafe fn register_window_observer(
    center: *mut AnyObject,
    main_queue: *mut AnyObject,
    name: &str,
    target: *mut AnyObject,
    win_key: usize,
    mode: &'static str,
  ) -> Option<usize> {
    if target.is_null() {
      return None;
    }
    let ns_name = NSString::from_str(name);
    let block = block2::RcBlock::new(move |_note: *mut AnyObject| {
      let _ = catch_unwind(AssertUnwindSafe(|| {
        if MainThreadMarker::new().is_none() {
          return;
        }
        let action: Option<(Retained<AnyObject>, f64, f64)> = STATES.with(|cell| {
          let Ok(mut map) = cell.try_borrow_mut() else {
            return None;
          };
          let state = map.get_mut(&win_key)?;
          if mode == "enter_fs" {
            state.in_fullscreen = true;
            return None;
          }
          if mode == "exit_fs" {
            state.in_fullscreen = false;
          }
          if state.in_fullscreen {
            return None;
          }
          let win = state.window.load()?;
          Some((win, state.x, state.center_y))
        });
        if let Some((win, tx, ty)) = action {
          unsafe {
            apply_layout(Retained::as_ptr(&win) as *mut AnyObject, tx, ty);
            schedule_async_apply(win_key);
          }
        }
      }));
    });
    let token: *mut AnyObject = msg_send![
      center,
      addObserverForName: &*ns_name,
      object: target,
      queue: main_queue,
      usingBlock: &*block
    ];
    if token.is_null() {
      None
    } else {
      let _: *mut AnyObject = msg_send![token, retain];
      Some(token as usize)
    }
  }

  pub unsafe fn position_and_observe(ns_window: *mut AnyObject, x: f64, center_y: f64) {
    if ns_window.is_null() || MainThreadMarker::new().is_none() {
      return;
    }
    let win_key = ns_window as usize;
    let weak_win = Weak::new(&*ns_window);
    let should_install = STATES.with(|cell| {
      let Ok(mut map) = cell.try_borrow_mut() else {
        return false;
      };
      let entry = map.entry(win_key).or_insert_with(|| WindowTrafficLightState {
        window: weak_win.clone(),
        x,
        center_y,
        installed: false,
        in_fullscreen: false,
        pending_async: false,
        observers: Vec::new(),
        close_observer: None,
      });
      entry.window = weak_win;
      entry.x = x;
      entry.center_y = center_y;
      if !entry.installed {
        entry.installed = true;
        true
      } else {
        false
      }
    });

    if should_install {
      let center: *mut AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
      let main_queue: *mut AnyObject = msg_send![class!(NSOperationQueue), mainQueue];
      if !center.is_null() {
        let mut tokens = Vec::new();
        for (notif, mode) in [
          ("NSWindowDidResizeNotification", "layout"),
          ("NSWindowDidEndLiveResizeNotification", "layout"),
          ("NSWindowDidBecomeKeyNotification", "layout"),
          ("NSWindowDidResignKeyNotification", "layout"),
          ("NSWindowWillEnterFullScreenNotification", "enter_fs"),
          ("NSWindowDidExitFullScreenNotification", "exit_fs"),
          ("NSWindowDidDeminiaturizeNotification", "layout"),
          ("NSWindowDidChangeScreenNotification", "layout"),
        ] {
        }
        let close: *mut AnyObject = msg_send![ns_window, standardWindowButton: 0usize];
        if !close.is_null() {
          let titlebar_view: *mut AnyObject = msg_send![close, superview];
          if !titlebar_view.is_null() {
            let titlebar_container: *mut AnyObject = msg_send![titlebar_view, superview];
          }
        }

        let close_name = NSString::from_str("NSWindowWillCloseNotification");
        let close_block = block2::RcBlock::new(move |_note: *mut AnyObject| {
          let _ = catch_unwind(AssertUnwindSafe(|| {
            let removed = STATES.with(|cell| cell.try_borrow_mut().ok().and_then(|mut map| map.remove(&win_key)));
            if let Some(state) = removed {
              let nc: *mut AnyObject = unsafe { msg_send![class!(NSNotificationCenter), defaultCenter] };
              for tok in state.observers {
                let obj = tok as *mut AnyObject;
                if !nc.is_null() {
                  let _: () = unsafe { msg_send![nc, removeObserver: obj] };
                }
                let _: () = unsafe { msg_send![obj, release] };
              }
              if let Some(close_tok) = state.close_observer {
                let close_obj = close_tok as *mut AnyObject;
                if !nc.is_null() {
                  let _: () = unsafe { msg_send![nc, removeObserver: close_obj] };
                }
                let _: *mut AnyObject = unsafe { msg_send![close_obj, autorelease] };
              }
            }
          }));
        });
        let close_tok: *mut AnyObject = msg_send![
          center,
          addObserverForName: &*close_name,
          object: ns_window,
          queue: main_queue,
          usingBlock: &*close_block
        ];
        let close_opt = if close_tok.is_null() {
          None
        } else {
          let _: *mut AnyObject = msg_send![close_tok, retain];
          Some(close_tok as usize)
        };

        STATES.with(|cell| {
          if let Ok(mut map) = cell.try_borrow_mut() {
            if let Some(entry) = map.get_mut(&win_key) {
              entry.observers = tokens;
              entry.close_observer = close_opt;
            }
          }
        });
      }
    }

    let in_fs = STATES.with(|cell| {
      cell
        .try_borrow()
        .ok()
        .and_then(|map| map.get(&win_key).map(|s| s.in_fullscreen))
        .unwrap_or(false)
    });
    if !in_fs {
      apply_layout(ns_window, x, center_y);
      schedule_async_apply(win_key);
    }
  }
}

#[cfg(target_os = "macos")]
pub fn position_macos_traffic_lights(window: &tauri::Window, x: f64, center_y: f64) {
  let win_clone = window.clone();
  let _ = window.run_on_main_thread(move || unsafe {
    let Ok(raw_win) = win_clone.ns_window() else {
      return;
    };
    macos_traffic_lights::position_and_observe(raw_win.cast(), x, center_y);
  });
}

#[cfg(windows)]
pub fn raise_windows_webview_to_front(webview: &tauri::Webview) {
  let _ = webview.with_webview(|platform_wv| unsafe {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE};

    let mut hwnd = HWND::default();
    if platform_wv.controller().ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
      let _ = SetWindowPos(
        hwnd,
        Some(HWND_TOP),
        0,
        0,
        0,
        0,
        SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
      );
    }
  });
}

#[cfg(windows)]
pub fn focus_windows_webview(webview: &tauri::Webview) {
  let _ = webview.with_webview(|platform_wv| unsafe {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GetGUIThreadInfo, IsChild, GA_ROOT, GUITHREADINFO};

    let controller = platform_wv.controller();
    let mut hwnd = HWND::default();
    if controller.ParentWindow(&mut hwnd).is_err() || hwnd.is_invalid() {
      return;
    }
    let root = GetAncestor(hwnd, GA_ROOT);
    if root.is_invalid() || GetForegroundWindow() != root {
      return;
    }
    let mut gui = GUITHREADINFO {
      cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
      ..Default::default()
    };
    if GetGUIThreadInfo(0, &mut gui).is_err() || gui.hwndActive != root {
      return;
    }
    let cur = gui.hwndFocus;
    if cur == hwnd || (!cur.is_invalid() && IsChild(hwnd, cur).as_bool()) {
      return;
    }
    let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
  });
}

#[cfg(desktop)]
pub fn focus_desktop_webview(webview: &tauri::Webview) {
  #[cfg(windows)]
  focus_windows_webview(webview);
  #[cfg(target_os = "macos")]
  {
    let _ = webview.set_focus();
  }
  #[cfg(not(any(target_os = "macos", windows)))]
  let _ = webview;
}

#[cfg(desktop)]
pub fn raise_desktop_webview_to_front(webview: &tauri::Webview) {
  #[cfg(target_os = "macos")]
  raise_macos_webview_to_front(webview);
  #[cfg(windows)]
  raise_windows_webview_to_front(webview);
  #[cfg(not(any(target_os = "macos", windows)))]
  let _ = webview;
}

/// 0.9.44: paksa visibilitas visual child webview di level native,
/// bukan hanya state Tauri. Bug Windows nyata 0.9.43: klik Tutup
/// mengubah state/toast tetapi webview login tetap terlihat
/// menutupi UI. wv.hide() tunggal yang digerbangi cache layout
/// (should_hide_webview) tidak cukup: satu panggilan yang hilang/
/// gagal/ditimpa re-raise tidak pernah diulang. Jalur hide kini
/// memanggil ini TANPA gerbang cache setiap layout: WebView2
/// controller SetIsVisible(false) + ShowWindow(SW_HIDE) pada HWND
/// container anak (bukan jendela utama: hanya bila HWND punya
/// parent dan bukan root). Jalur show eksplisit memanggil
/// visible=true (SW_SHOWNOACTIVATE + IsVisible(true)) sebelum
/// set_bounds/show/raise, jadi hide native tidak mengunci login
/// berikutnya. Sesi/profile/cookie tidak disentuh.
#[cfg(windows)]
pub fn set_windows_webview_visual_visible(webview: &tauri::Webview, visible: bool) {
  let _ = webview.with_webview(move |pwv| unsafe {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
      GetAncestor, GetParent, ShowWindow, GA_ROOT, SW_HIDE, SW_SHOWNOACTIVATE,
    };
    let controller = pwv.controller();
    let _ = controller.SetIsVisible(visible);
    let mut hwnd = HWND::default();
    if controller.ParentWindow(&mut hwnd).is_ok() && !hwnd.is_invalid() {
      let root = GetAncestor(hwnd, GA_ROOT);
      let parent = GetParent(hwnd).unwrap_or_default();
      // Hanya container anak webview; jangan pernah menyembunyikan
      // jendela utama bila ParentWindow ternyata root itu sendiri.
      if hwnd != root && !parent.is_invalid() {
        let _ = ShowWindow(
          hwnd,
          if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
        );
      }
    }
    // IsVisible sesudah ShowWindow juga: urutan sebaliknya bisa
    // dibatalkan WebView2 saat container ditampilkan ulang.
    let _ = controller.SetIsVisible(visible);
  });
}

#[cfg(target_os = "macos")]
pub fn set_macos_webview_visual_visible(webview: &tauri::Webview, visible: bool) {
  let _ = webview.with_webview(move |platform_wv| unsafe {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    let ns_view: *mut AnyObject = platform_wv.inner().cast();
    if ns_view.is_null() {
      return;
    }
    let _: () = msg_send![ns_view, setHidden: Bool::from(!visible)];
  });
}

#[cfg(desktop)]
pub fn set_desktop_webview_visual_visible(webview: &tauri::Webview, visible: bool) {
  #[cfg(windows)]
  set_windows_webview_visual_visible(webview, visible);
  #[cfg(target_os = "macos")]
  set_macos_webview_visual_visible(webview, visible);
  #[cfg(not(any(target_os = "macos", windows)))]
  let _ = (webview, visible);
}

#[cfg(target_os = "macos")]
pub async fn is_macos_webview_loading(webview: &tauri::Webview) -> bool {
  let (tx, rx) = tokio::sync::oneshot::channel();
  if webview
    .with_webview(move |platform_wv| unsafe {
      let raw = platform_wv.inner();
      if raw.is_null() {
        let _ = tx.send(false);
        return;
      }
      let wk: &objc2_web_kit::WKWebView = &*raw.cast();
      let _ = tx.send(wk.isLoading());
    })
    .is_err()
  {
    return false;
  }
  match tokio::time::timeout(std::time::Duration::from_millis(300), rx).await {
    Ok(Ok(loading)) => loading,
    _ => false,
  }
}

#[cfg(target_os = "macos")]
pub async fn configure_macos_navigation_delegate(
  webview: &tauri::Webview,
  on_failed: Option<Box<dyn Fn() + Send + 'static>>,
) -> Result<(), String> {
  use objc2_web_kit::WKWebView;

  let (sender, receiver) = tokio::sync::oneshot::channel();
  webview
    .with_webview(move |platform_view| unsafe {
      let raw = platform_view.inner();
      if raw.is_null() {
        let _ = sender.send(Err("macOS WebView 已释放".to_string()));
        return;
      }
      let view: &WKWebView = &*raw.cast();
      let result = macos_nav_delegate::attach_macos_nav_delegate(view, on_failed);
      let _ = sender.send(result);
    })
    .map_err(|err| format!("访问 macOS WebView 失败: {err}"))?;
  receiver
    .await
    .map_err(|_| "注册 macOS WebView 导航代理中断".to_string())?
}

#[cfg(target_os = "macos")]
pub fn attach_macos_popup_navigation_delegate(window: &tauri::WebviewWindow) {
  use objc2_web_kit::WKWebView;

  let _ = window.with_webview(|platform_view| unsafe {
    let raw = platform_view.inner();
    if raw.is_null() {
      return;
    }
    let view: &WKWebView = &*raw.cast();
    let _ = macos_nav_delegate::attach_macos_nav_delegate(view, None);
  });
}


#[cfg(target_os = "macos")]
pub fn macos_supports_persistent_data_stores() -> bool {
  static SUPPORTS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
  *SUPPORTS.get_or_init(|| {
    use objc2::runtime::Bool;
    let cls = objc2::class!(WKWebsiteDataStore);
    let responds: Bool = unsafe {
      objc2::msg_send![cls, respondsToSelector: objc2::sel!(dataStoreForIdentifier:)]
    };
    responds.as_bool()
  })
}

#[cfg(target_os = "macos")]
mod macos13_store_registry {
  use objc2::rc::Retained;
  use objc2_web_kit::WKWebsiteDataStore;
  use std::cell::RefCell;
  use std::collections::HashMap;
  use uuid::Uuid;

  thread_local! {
    static STORES: RefCell<HashMap<Uuid, Retained<WKWebsiteDataStore>>> = RefCell::new(HashMap::new());
  }

  pub fn register_store(uuid: Uuid, store: Retained<WKWebsiteDataStore>) {
    STORES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.insert(uuid, store);
      }
    });
  }

  pub fn get_store(uuid: Uuid) -> Option<Retained<WKWebsiteDataStore>> {
    STORES.with(|m| {
      let guard = m.try_borrow().ok()?;
      guard.get(&uuid).cloned()
    })
  }

  pub fn remove_store(uuid: Uuid) {
    STORES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.remove(&uuid);
      }
    });
  }
}

#[cfg(target_os = "macos")]
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredMacos13Cookie {
  spec: ImportedCookieSpec,
  expires_at_ms: Option<u64>,
}

#[cfg(target_os = "macos")]
fn macos13_cookie_file_path(app_data_dir: &Path, uuid: Uuid) -> std::path::PathBuf {
  app_data_dir
    .join("macos13_cookies")
    .join(format!("{}.json", uuid.hyphenated()))
}

#[cfg(target_os = "macos")]
fn load_macos13_disk_cookies(app_data_dir: &Path, uuid: Uuid) -> Vec<StoredMacos13Cookie> {
  let path = macos13_cookie_file_path(app_data_dir, uuid);
  let now_ms = crate::storage::now_ms();
  let Ok(raw) = std::fs::read_to_string(&path) else {
    return Vec::new();
  };
  // Format sekarang terenkripsi (secure::encrypt_text). Plaintext lama
  // diterima sekali untuk migrasi lalu langsung ditulis ulang terenkripsi.
  let (json, legacy_plaintext) = if crate::secure::is_encrypted(raw.trim()) {
    let Ok(key) = crate::secure::load_or_create_key_file(app_data_dir) else {
      return Vec::new();
    };
    let Ok(plain) = crate::secure::decrypt_text_aad(&key, &format!("macos13-cookies:{}", uuid.hyphenated()), raw.trim()) else {
      return Vec::new();
    };
    (plain, false)
  } else {
    (raw, true)
  };
  let Ok(list) = serde_json::from_str::<Vec<StoredMacos13Cookie>>(&json) else {
    return Vec::new();
  };
  if legacy_plaintext && !list.is_empty() {
    save_macos13_disk_cookies(app_data_dir, uuid, &list);
  }
  list
    .into_iter()
    .filter(|c| c.expires_at_ms.is_none_or(|exp| exp > now_ms))
    .collect()
}

#[cfg(target_os = "macos")]
fn save_macos13_disk_cookies(app_data_dir: &Path, uuid: Uuid, cookies: &[StoredMacos13Cookie]) {
  let path = macos13_cookie_file_path(app_data_dir, uuid);
  // Snapshot kosong (logout) menghapus vault, bukan membiarkan sesi lama.
  if cookies.is_empty() {
    let _ = std::fs::remove_file(&path);
    return;
  }
  if let Some(parent) = path.parent() {
    let _ = std::fs::create_dir_all(parent);
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
  }
  let Ok(json) = serde_json::to_string(cookies) else {
    return;
  };
  let Ok(key) = crate::secure::load_or_create_key_file(app_data_dir) else {
    return;
  };
  let Ok(stored) = crate::secure::encrypt_text_aad(&key, &format!("macos13-cookies:{}", uuid.hyphenated()), &json) else {
    return;
  };
  let tmp = path.with_extension("json.tmp");
  if std::fs::write(&tmp, stored).is_ok() {
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    let _ = std::fs::rename(&tmp, &path);
  }
}

#[cfg(target_os = "macos")]
fn merge_macos13_disk_cookies(
  app_data_dir: &Path,
  uuid: Uuid,
  incoming: &[ImportedCookieSpec],
  clear_hosts: &[String],
) {
  let now_ms = crate::storage::now_ms();
  let clear_clean: Vec<String> = clear_hosts
    .iter()
    .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
    .filter(|h| !h.is_empty())
    .collect();
  let mut list = load_macos13_disk_cookies(app_data_dir, uuid);
  if !clear_clean.is_empty() {
    list.retain(|entry| {
      let dom = entry.spec.domain.trim_start_matches('.').to_ascii_lowercase();
      !clear_clean
        .iter()
        .any(|h| crate::providers::host_matches(&dom, h))
    });
  }
  for spec in incoming {
    let dom_lower = spec.domain.to_ascii_lowercase();
    let opposite = match dom_lower.strip_prefix('.') {
      Some(bare) => bare.to_string(),
      None => format!(".{dom_lower}"),
    };
    list.retain(|entry| {
      !(entry.spec.name == spec.name
        && entry.spec.path == spec.path
        && (entry.spec.domain.eq_ignore_ascii_case(&dom_lower)
          || entry.spec.domain.eq_ignore_ascii_case(&opposite)))
    });
    let expires_at_ms = spec.max_age_secs.map(|secs| {
      now_ms.saturating_add((secs.clamp(1, 365 * 86_400) as u64).saturating_mul(1000))
    });
    list.push(StoredMacos13Cookie {
      spec: spec.clone(),
      expires_at_ms,
    });
  }
  save_macos13_disk_cookies(app_data_dir, uuid, &list);
}

#[cfg(target_os = "macos")]
fn snapshot_ns_cookies_to_macos13_disk(
  app_data_dir: &Path,
  uuid: Uuid,
  ns_cookies: &[objc2::rc::Retained<objc2_foundation::NSHTTPCookie>],
) {
  let now_ms = crate::storage::now_ms();
  let mut out = Vec::new();
  for cookie in ns_cookies {
    let expires_at_ms = cookie
      .expiresDate()
      .and_then(|date| unix_secs_f64_to_ms(date.timeIntervalSince1970()));
    let expired = expires_at_ms.is_some_and(|exp| exp <= now_ms)
      || cookie.expiresDate().is_some_and(|date| date.timeIntervalSinceNow() <= 0.0);
    if expired {
      continue;
    }
    let name = cookie.name().to_string();
    let raw_domain = cookie.domain().to_string();
    if name.is_empty() || raw_domain.trim().is_empty() {
      continue;
    }
    let value = cookie.value().to_string();
    let path = cookie.path().to_string();
    let max_age_secs = expires_at_ms
      .map(|exp| ((exp.saturating_sub(now_ms)) / 1000).clamp(1, 365 * 86_400) as i64);
    let same_site = normalize_same_site(
      cookie
        .sameSitePolicy()
        .as_ref()
        .map(ToString::to_string)
        .as_deref(),
    );
    out.push(StoredMacos13Cookie {
      spec: ImportedCookieSpec {
        name,
        value,
        domain: raw_domain,
        path,
        secure: cookie.isSecure(),
        http_only: cookie.isHTTPOnly(),
        same_site,
        max_age_secs,
      },
      expires_at_ms,
    });
  }
  // Kosong pun menimpa: cookie yang sudah logout tidak hidup lagi.
  save_macos13_disk_cookies(app_data_dir, uuid, &out);
}

#[cfg(target_os = "macos")]
fn build_url_cookies_from_macos13_disk(
  app_data_dir: &Path,
  uuid: Uuid,
  host: &str,
  path: &str,
) -> (String, CookieExpirySummary) {
  let now_ms = crate::storage::now_ms();
  let list = load_macos13_disk_cookies(app_data_dir, uuid);
  let mut pairs = Vec::new();
  let mut metas = Vec::new();
  for entry in list {
    let domain = entry.spec.domain.to_ascii_lowercase();
    let domain_matches = match domain.strip_prefix('.') {
      Some(d) => {
        host == d || host.strip_suffix(d).is_some_and(|prefix| prefix.ends_with('.'))
      }
      None => host == domain,
    };
    let cookie_path = &entry.spec.path;
    let path_matches = path == cookie_path
      || path
        .strip_prefix(cookie_path.as_str())
        .is_some_and(|suffix| cookie_path.ends_with('/') || suffix.starts_with('/'));
    if domain_matches && path_matches {
      metas.push(CookieMeta {
        name: entry.spec.name.clone(),
        http_only: entry.spec.http_only,
        session_only: entry.expires_at_ms.is_none(),
        expires_at_ms: entry.expires_at_ms,
      });
      pairs.push((cookie_path.len(), format!("{}={}", entry.spec.name, entry.spec.value)));
    }
  }
  pairs.sort_by_key(|(path_len, _)| std::cmp::Reverse(*path_len));
  let header = pairs
    .into_iter()
    .map(|(_, pair)| pair)
    .collect::<Vec<_>>()
    .join("; ");
  let summary = summarize_cookie_expiry(&metas, now_ms);
  (header, summary)
}

#[cfg(target_os = "macos")]
fn build_host_specs_from_macos13_disk(
  app_data_dir: &Path,
  uuid: Uuid,
  allowed_hosts: &[String],
) -> Vec<ImportedCookieSpec> {
  let now_ms = crate::storage::now_ms();
  load_macos13_disk_cookies(app_data_dir, uuid)
    .into_iter()
    .filter_map(|entry| {
      let domain_norm = entry
        .spec
        .domain
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
      if domain_norm.is_empty()
        || !allowed_hosts
          .iter()
          .any(|allowed| crate::providers::host_matches(&domain_norm, allowed))
      {
        return None;
      }
      let mut spec = entry.spec;
      if let Some(exp) = entry.expires_at_ms {
        spec.max_age_secs = Some(((exp.saturating_sub(now_ms)) / 1000).clamp(1, 365 * 86_400) as i64);
      }
      Some(spec)
    })
    .collect()
}

#[cfg(target_os = "macos")]
pub fn unregister_macos13_webview_store(uuid: Uuid) {
  macos13_store_registry::remove_store(uuid);
}

#[cfg(target_os = "macos")]
pub async fn hydrate_macos13_webview_cookies(
  app: &tauri::AppHandle,
  webview: &tauri::Webview,
  uuid: Uuid,
  _allow_persistent_store: bool,
) {
  use objc2::runtime::AnyObject;
  use objc2_foundation::{ns_string, NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName, NSHTTPCookiePath, NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteStrict, NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSString};
  use std::panic::{catch_unwind, AssertUnwindSafe};
  use std::sync::atomic::{AtomicUsize, Ordering};
  use std::sync::{Arc, Mutex};
  use tauri::Manager as _;
  if macos_supports_persistent_data_stores() {
    return;
  }
  let specs: Vec<ImportedCookieSpec> = app
    .path()
    .app_data_dir()
    .ok()
    .map(|app_data_dir| {
      let now_ms = crate::storage::now_ms();
      load_macos13_disk_cookies(&app_data_dir, uuid)
        .into_iter()
        .filter(|entry| {
          is_valid_macos_cookie_field(&entry.spec.name, false)
            && is_valid_macos_cookie_field(&entry.spec.domain, false)
            && is_valid_macos_cookie_field(&entry.spec.value, true)
            && is_valid_macos_cookie_field(&entry.spec.path, true)
        })
        .map(|entry| {
          let mut spec = entry.spec;
          if let Some(exp) = entry.expires_at_ms {
            spec.max_age_secs =
              Some(((exp.saturating_sub(now_ms)) / 1000).clamp(1, 365 * 86_400) as i64);
          }
          spec
        })
        .collect()
    })
    .unwrap_or_default();

  let (tx, rx) = tokio::sync::oneshot::channel::<()>();
  let tx_slot = Arc::new(Mutex::new(Some(tx)));
  let tx_slot_main = Arc::clone(&tx_slot);
  let _ = webview.with_webview(move |platform_wv| unsafe {
    let raw = platform_wv.inner();
    if raw.is_null() {
      if let Some(sender) = tx_slot_main.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(());
      }
      return;
    }
    let wk: &objc2_web_kit::WKWebView = &*raw.cast();
    let store = wk.configuration().websiteDataStore();
    if specs.is_empty() {
      if let Some(sender) = tx_slot_main.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(());
      }
      return;
    }
    let cookie_store = store.httpCookieStore();
    let mut ns_cookies = Vec::with_capacity(specs.len());
    for spec in &specs {
      let name = NSString::from_str(&spec.name);
      let value = NSString::from_str(&spec.value);
      let path = NSString::from_str(&spec.path);
      let domain = NSString::from_str(&spec.domain);
      let props: objc2::rc::Retained<NSMutableDictionary<NSHTTPCookiePropertyKey, AnyObject>> =
        NSMutableDictionary::from_slices(
          &[
            NSHTTPCookieName,
            NSHTTPCookieValue,
            NSHTTPCookiePath,
            NSHTTPCookieDomain,
          ],
          &[&*name, &*value, &*path, &*domain],
        );
      let ttl = spec
        .max_age_secs
        .unwrap_or(SESSION_COOKIE_FALLBACK_MAX_AGE_SECS)
        .clamp(60, 365 * 86_400);
      let expires_date = NSDate::dateWithTimeIntervalSinceNow(ttl as f64);
      props.insert(NSHTTPCookieExpires, &*expires_date);
      if spec.secure {
        props.insert(NSHTTPCookieSecure, ns_string!("TRUE"));
      }
      if spec.http_only {
        props.insert(ns_string!("HttpOnly"), ns_string!("TRUE"));
      }
      if let Some(ss) = spec.same_site.as_deref() {
        match ss {
          "lax" => props.insert(NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteLax),
          "strict" => props.insert(NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteStrict),
          _ => {}
        }
      }
      if let Some(ck) = catch_unwind(AssertUnwindSafe(|| NSHTTPCookie::cookieWithProperties(&props)))
        .ok()
        .flatten()
      {
        ns_cookies.push(ck);
      }
    }
    let total = ns_cookies.len();
    if total == 0 {
      if let Some(sender) = tx_slot_main.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(());
      }
      return;
    }
    let remaining = Arc::new(AtomicUsize::new(total));
    for ck in &ns_cookies {
      let rem = Arc::clone(&remaining);
      let snd = Arc::clone(&tx_slot_main);
      let cb = block2::RcBlock::new(move || {
        let _ = catch_unwind(AssertUnwindSafe(|| {
          if rem.fetch_sub(1, Ordering::AcqRel) == 1 {
            if let Some(sender) = snd.lock().unwrap_or_else(|e| e.into_inner()).take() {
              let _ = sender.send(());
            }
          }
        }));
      });
      cookie_store.setCookie_completionHandler(ck, Some(&cb));
    }
  });
  let _ = rx.await;
}

#[cfg(desktop)]
pub fn verify_desktop_profile_binding(
  webview: &tauri::Webview,
  expected_uuid: Uuid,
  expected_dir: &Path,
) -> impl std::future::Future<Output = Result<(), String>> + Send {
  #[cfg(target_os = "macos")]
  {
    let _ = expected_dir;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let res = webview
      .with_webview(move |platform_wv| unsafe {
        let raw = platform_wv.inner();
        if raw.is_null() {
          let _ = tx.send(Err("macOS WebView 已释放".to_string()));
          return;
        }
        let wk: &objc2_web_kit::WKWebView = &*raw.cast();
        let store = wk.configuration().websiteDataStore();
        let check = if macos_supports_persistent_data_stores() {
          match store.identifier() {
            Some(ns_uuid) => {
              let actual = ns_uuid.UUIDString().to_string();
              let expected = expected_uuid.hyphenated().to_string();
              if actual.eq_ignore_ascii_case(&expected) {
                Ok(())
              } else {
                Err(format!(
                  "WKWebsiteDataStore 标识不匹配（期望 {expected}，实际 {actual}）"
                ))
              }
            }
            None => Err("WKWebsiteDataStore 未绑定独立 UUID（落入默认资料），已阻止加载".to_string()),
          }
        } else {
          let is_persistent: objc2::runtime::Bool = objc2::msg_send![&*store, isPersistent];
          if is_persistent.as_bool() {
            Err("macOS 13 资料隔离校验失败：落入持久化默认存储，已阻止加载".to_string())
          } else {
            Ok(())
          }
        };
        let _ = tx.send(check);
      });

    async move {
      res.map_err(|e| format!("访问 macOS WebView 失败: {e}"))?;
      rx
        .await
        .map_err(|_| "核对 macOS WKWebsiteDataStore 超时或中断".to_string())?
    }
  }

  #[cfg(windows)]
  {
    let _ = expected_uuid;
    let expected_owned = expected_dir.to_path_buf();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let res = webview
      .with_webview(move |platform_wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Controller4, ICoreWebView2Environment7, ICoreWebView2_2};
        use windows::core::Interface;

        let check = (|| -> Result<(), String> {
          let controller = platform_wv.controller();
          if let Ok(controller4) = controller.cast::<ICoreWebView2Controller4>() {
            let _ = controller4.SetAllowExternalDrop(true);
          }
          let core = controller
            .CoreWebView2()
            .map_err(|e| format!("获取 CoreWebView2 失败: {e}"))?;
          let core2: ICoreWebView2_2 = core
            .cast()
            .map_err(|e| format!("转换 ICoreWebView2_2 失败: {e}"))?;
          let env = core2
            .Environment()
            .map_err(|e| format!("获取 WebView2 Environment 失败: {e}"))?;
          let env7: ICoreWebView2Environment7 = env
            .cast()
            .map_err(|e| format!("转换 ICoreWebView2Environment7 失败: {e}"))?;
          let mut raw_folder = windows::core::PWSTR::null();
          env7
            .UserDataFolder(&mut raw_folder)
            .map_err(|e| format!("读取 WebView2 UserDataFolder 失败: {e}"))?;
          let actual_str = raw_folder
            .to_string()
            .map_err(|e| format!("解析 UserDataFolder 失败: {e}"))?;
          windows::Win32::System::Com::CoTaskMemFree(Some(raw_folder.0 as *const _));

          let actual_norm = normalize_win_path(Path::new(&actual_str));
          let expected_norm = normalize_win_path(&expected_owned);
          if actual_norm == expected_norm {
            Ok(())
          } else {
            Err(format!(
              "Windows WebView2 实际数据目录被系统配置覆盖（实际: {actual_str}），已阻止打开以防串号"
            ))
          }
        })();
        let _ = tx.send(check);
      });

    async move {
      res.map_err(|e| format!("访问 Windows WebView2 失败: {e}"))?;
      rx
        .await
        .map_err(|_| "核对 Windows WebView2 数据目录中断".to_string())?
    }
  }

  #[cfg(all(not(target_os = "macos"), not(windows)))]
  {
    let _ = (webview, expected_uuid, expected_dir);
    async move { Ok(()) }
  }
}

#[cfg(windows)]
pub async fn configure_windows_timezone(
  webview: &tauri::Webview,
  timezone: Option<&str>,
) -> Result<(), String> {
  let Some(tz) = timezone.map(str::trim).filter(|s| !s.is_empty()) else {
    return Ok(());
  };
  let params_json = serde_json::json!({ "timezoneId": tz }).to_string();
  let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
  let tx_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));

  webview
    .with_webview(move |platform_wv| unsafe {
      use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
      use windows::core::{HSTRING, PCWSTR};

      let core = match platform_wv.controller().CoreWebView2() {
        Ok(core) => core,
        Err(e) => {
          if let Some(sender) = tx_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(Err(format!("获取 CoreWebView2 失败: {e}")));
          }
          return;
        }
      };

      let method_w = HSTRING::from("Emulation.setTimezoneOverride");
      let params_w = HSTRING::from(params_json);
      let tx_cb = std::sync::Arc::clone(&tx_slot);
      let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |err_code, _res_json| {
          let outcome = if err_code.is_ok() {
            Ok(())
          } else {
            Err(format!("设置 WebView2 时区失败: {err_code:?}"))
          };
          if let Some(sender) = tx_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(outcome);
          }
          Ok(())
        }));

      let method_ptr = PCWSTR(method_w.as_ptr());
      let params_ptr = PCWSTR(params_w.as_ptr());
      if let Err(e) = core.CallDevToolsProtocolMethod(method_ptr, params_ptr, &handler) {
        if let Some(sender) = tx_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = sender.send(Err(format!("调用 WebView2 时区接口失败: {e}")));
        }
      }
    })
    .map_err(|e| format!("访问 Windows WebView2 失败: {e}"))?;

  match tokio::time::timeout(std::time::Duration::from_secs(3), rx).await {
    Ok(Ok(res)) => res,
    Ok(Err(_)) => Err("Windows WebView2 时区设置回调中断".to_string()),
    Err(_) => Err("Windows WebView2 时区设置超时".to_string()),
  }
}

#[cfg(windows)]
fn normalize_win_path(path: &Path) -> String {
  let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
  resolved
    .to_string_lossy()
    .trim_start_matches(r"\\?\")
    .trim_end_matches(['\\', '/'])
    .to_ascii_lowercase()
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieMeta {
  pub name: String,
  pub http_only: bool,
  pub session_only: bool,
  pub expires_at_ms: Option<u64>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CookieExpirySummary {
  pub expires_at_ms: Option<u64>,
  pub session_only: bool,
}

#[allow(dead_code)]
pub fn unix_secs_f64_to_ms(secs: f64) -> Option<u64> {
  if !secs.is_finite() || secs <= 0.0 {
    return None;
  }
  let ms = secs * 1000.0;
  if ms >= (u64::MAX as f64) {
    Some(u64::MAX)
  } else {
    Some(ms as u64)
  }
}

#[allow(dead_code)]
pub fn unix_secs_i64_to_ms(secs: i64) -> Option<u64> {
  if secs <= 0 {
    return None;
  }
  Some((secs as u64).saturating_mul(1000))
}

#[allow(dead_code)]
fn is_noise_cookie_name(name: &str) -> bool {
  let lower = name.trim().to_ascii_lowercase();
  if lower.is_empty() {
    return true;
  }
  const EXACT: &[&str] = &[
    "_ga",
    "_gid",
    "_gat",
    "_fbp",
    "_fbc",
    "_ttclid",
    "_uetsid",
    "_uetvid",
    "_clck",
    "_clsk",
    "__cf_bm",
    "cf_clearance",
    "__cfduid",
    "_cfuvid",
    "__cflb",
    "ak_bmsc",
    "bm_sz",
    "bm_sv",
    "_abck",
    "aws-waf-token",
    "hubspotutk",
    "_rdt_uuid",
    "_pin_unauth",
    "muc_ads",
    "locale",
    "lang",
    "theme",
    "color_scheme",
    "tz",
    "timezone",
    "dpr",
    "wd",
    "viewport",
    "datr",
    "sb",
    "fr",
    "oai-did",
    "device_id",
    "did",
    "client_id",
    "guest_id",
    "anon_id",
  ];
  if EXACT.contains(&lower.as_str()) {
    return true;
  }
  const PREFIXES: &[&str] = &[
    "_ga_",
    "_gid_",
    "_gat_",
    "_gcl_",
    "_hj",
    "_pk_",
    "_ym_",
    "_dd_s",
    "ajs_",
    "amplitude_",
    "mp_",
    "ph_",
    "intercom-",
    "__hs",
    "__cf",
    "cf_",
    "incap_ses_",
    "visid_incap_",
  ];
  if PREFIXES.iter().any(|prefix| lower.starts_with(prefix)) {
    return true;
  }
  const SUBSTRINGS: &[&str] = &[
    "csrf",
    "xsrf",
    "analytics",
    "sentry",
    "datadog",
    "intercom",
  ];
  SUBSTRINGS.iter().any(|part| lower.contains(part))
}

#[allow(dead_code)]
fn is_auth_cookie_name(name: &str) -> bool {
  let lower = name.trim().to_ascii_lowercase();
  const KEYWORDS: &[&str] = &[
    "session",
    "sess",
    "token",
    "auth",
    "jwt",
    "refresh",
    "oauth",
    "oidc",
    "sso",
    "login",
    "credential",
    "bearer",
  ];
  if KEYWORDS.iter().any(|kw| lower.contains(kw)) {
    return true;
  }
  matches!(lower.as_str(), "sid" | "c_user" | "xs")
    || lower.ends_with(".sid")
    || lower.ends_with("_sid")
    || lower.ends_with("-sid")
    || lower.starts_with("__secure-")
    || lower.starts_with("__host-")
}

#[allow(dead_code)]
pub fn summarize_cookie_expiry(cookies: &[CookieMeta], now_ms: u64) -> CookieExpirySummary {
  let valid: Vec<(bool, bool, Option<u64>)> = cookies
    .iter()
    .filter_map(|cookie| {
      let expires_at_ms = if cookie.session_only {
        None
      } else {
        cookie.expires_at_ms
      };
      if expires_at_ms.is_some_and(|exp| exp <= now_ms) {
        return None;
      }
      if is_noise_cookie_name(&cookie.name) {
        return None;
      }
      Some((cookie.http_only, is_auth_cookie_name(&cookie.name), expires_at_ms))
    })
    .collect();

  if valid.is_empty() {
    return CookieExpirySummary::default();
  }

  let pick_tier = |predicate: &dyn Fn(bool, bool) -> bool| -> Option<CookieExpirySummary> {
    let mut matched = false;
    let mut max_exp: Option<u64> = None;
    for &(http_only, auth, expires_at_ms) in &valid {
      if predicate(http_only, auth) {
        matched = true;
        if let Some(exp) = expires_at_ms {
          max_exp = Some(max_exp.map_or(exp, |prev| prev.max(exp)));
        }
      }
    }
    if !matched {
      return None;
    }
    Some(CookieExpirySummary {
      expires_at_ms: max_exp,
      session_only: max_exp.is_none(),
    })
  };

  pick_tier(&|http_only, auth| http_only && auth)
    .or_else(|| pick_tier(&|_, auth| auth))
    .or_else(|| pick_tier(&|http_only, _| http_only))
    .or_else(|| pick_tier(&|_, _| true))
    .unwrap_or_default()
}

#[cfg(any(target_os = "macos", test))]
fn is_valid_macos_cookie_field(val: &str, allow_empty: bool) -> bool {
  if !allow_empty && val.is_empty() {
    return false;
  }
  !val.bytes().any(|b| b == 0 || b == b'\r' || b == b'\n')
}

#[cfg(target_os = "macos")]
fn macos_cookie_op_lock() -> &'static tokio::sync::Mutex<()> {
  static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
  LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(target_os = "macos")]
mod macos_store_pins {
  use objc2::rc::Retained;
  use objc2_foundation::NSHTTPCookie;
  use objc2_web_kit::{WKHTTPCookieStore, WKWebsiteDataStore};
  use std::cell::RefCell;
  use std::collections::HashMap;
  use std::sync::atomic::{AtomicU64, Ordering};

  pub struct WriteBatch {
    pub _store: Retained<WKWebsiteDataStore>,
    pub cookie_store: Retained<WKHTTPCookieStore>,
    pub cookies: Vec<Retained<NSHTTPCookie>>,
  }

  static NEXT_ID: AtomicU64 = AtomicU64::new(1);

  thread_local! {
    static READ_STORES: RefCell<HashMap<u64, Retained<WKWebsiteDataStore>>> = RefCell::new(HashMap::new());
    static WRITE_BATCHES: RefCell<HashMap<u64, WriteBatch>> = RefCell::new(HashMap::new());
  }

  pub fn pin_read_store(store: Retained<WKWebsiteDataStore>) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    READ_STORES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.insert(id, store);
      }
    });
    id
  }

  pub fn unpin_read_store(id: u64) {
    READ_STORES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.remove(&id);
      }
    });
  }

  pub fn pin_write_batch(
    store: Retained<WKWebsiteDataStore>,
    cookie_store: Retained<WKHTTPCookieStore>,
    cookies: Vec<Retained<NSHTTPCookie>>,
  ) -> u64 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    WRITE_BATCHES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.insert(
          id,
          WriteBatch {
            _store: store,
            cookie_store,
            cookies,
          },
        );
      }
    });
    id
  }

  pub fn with_write_batch<R>(id: u64, f: impl FnOnce(&WriteBatch) -> R) -> Option<R> {
    WRITE_BATCHES.with(|m| {
      let guard = m.try_borrow().ok()?;
      guard.get(&id).map(f)
    })
  }

  pub fn unpin_write_batch(id: u64) {
    WRITE_BATCHES.with(|m| {
      if let Ok(mut guard) = m.try_borrow_mut() {
        guard.remove(&id);
      }
    });
  }
}

#[cfg(target_os = "macos")]
pub async fn read_macos_cookies_for_url(
  app: &tauri::AppHandle,
  uuid: Uuid,
  url: url::Url,
) -> Result<(String, CookieExpirySummary), String> {
  use objc2::{AnyThread, MainThreadMarker};
  use objc2_foundation::{NSArray, NSHTTPCookie, NSString, NSUUID};
  use objc2_web_kit::WKWebsiteDataStore;
  use std::panic::{catch_unwind, AssertUnwindSafe};
  use std::ptr::NonNull;
  use std::sync::atomic::{AtomicU64, Ordering};
  use std::sync::{Arc, Mutex};
  use tauri::Manager as _;

  let _cookie_guard = macos_cookie_op_lock().lock().await;
  let host = url.host_str().ok_or_else(|| "服务域名无效".to_string())?.to_owned();
  let path = url.path().to_owned();
  let app_data_dir_opt = app.path().app_data_dir().ok();
  let app_data_dir_cb = app_data_dir_opt.clone();
  let (sender, receiver) = tokio::sync::oneshot::channel();
  let sender_slot = Arc::new(Mutex::new(Some(sender)));
  let pin_id = Arc::new(AtomicU64::new(0));
  let pin_id_cb = Arc::clone(&pin_id);
  let pin_id_main = Arc::clone(&pin_id);
  let app_cb = app.clone();
  let app_cleanup = app.clone();

  app
    .run_on_main_thread(move || {
      let Some(main_thread) = MainThreadMarker::new() else {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Err("读取账号 Cookie 失败".to_string()));
        }
        return;
      };
      let store = if macos_supports_persistent_data_stores() {
        let identifier = NSString::from_str(&uuid.to_string());
        let Some(identifier) = NSUUID::initWithUUIDString(NSUUID::alloc(), &identifier) else {
          if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Err("账号资料标识无效".to_string()));
          }
          return;
        };
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&identifier, main_thread) }
        live_store
      } else {
        let res = match app_data_dir_cb.as_deref() {
          Some(dir) => build_url_cookies_from_macos13_disk(dir, uuid, &host, &path),
          None => (String::new(), CookieExpirySummary::default()),
        };
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Ok(res));
        }
        return;
      };
      let cookie_store = unsafe { store.httpCookieStore() };
      let store_pin = macos_store_pins::pin_read_store(store);
      pin_id_main.store(store_pin, Ordering::SeqCst);

      let sender_cb = Arc::clone(&sender_slot);
      let callback = block2::RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
          let now_ms = crate::storage::now_ms();
          let all_cookies = unsafe { cookies.as_ref() }.to_vec();
          if !macos_supports_persistent_data_stores() {
            if let Some(dir) = app_data_dir_cb.as_deref() {
              snapshot_ns_cookies_to_macos13_disk(dir, uuid, &all_cookies);
            }
          }
          let mut pairs = Vec::new();
          let mut metas = Vec::new();
          for cookie in all_cookies {
            let domain = cookie.domain().to_string().to_ascii_lowercase();
            let domain_matches = match domain.strip_prefix('.') {
              Some(domain) => host == domain
                || host.strip_suffix(domain).is_some_and(|prefix| prefix.ends_with('.')),
              None => host == domain,
            };
            let cookie_path = cookie.path().to_string();
            let path_matches = path == cookie_path
              || path.strip_prefix(&cookie_path).is_some_and(|suffix| {
                cookie_path.ends_with('/') || suffix.starts_with('/')
              });
            let expires_at_ms = cookie
              .expiresDate()
              .and_then(|date| unix_secs_f64_to_ms(date.timeIntervalSince1970()));
            let expired = expires_at_ms.is_some_and(|exp| exp <= now_ms)
              || cookie.expiresDate().is_some_and(|date| date.timeIntervalSinceNow() <= 0.0);
            if domain_matches && path_matches && !expired {
              let name = cookie.name().to_string();
              let value = cookie.value().to_string();
              metas.push(CookieMeta {
                name: name.clone(),
                http_only: cookie.isHTTPOnly(),
                session_only: cookie.isSessionOnly(),
                expires_at_ms,
              });
              pairs.push((cookie_path.len(), format!("{name}={value}")));
            }
          }
          pairs.sort_by_key(|(path_len, _)| std::cmp::Reverse(*path_len));
          let header = pairs.into_iter().map(|(_, pair)| pair).collect::<Vec<_>>().join("; ");
          let summary = summarize_cookie_expiry(&metas, now_ms);
          (header, summary)
        }));
        let id = pin_id_cb.swap(0, Ordering::SeqCst);
        if id != 0 {
          let _ = app_cb.run_on_main_thread(move || macos_store_pins::unpin_read_store(id));
        }
        if let Some(tx) = sender_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
          match outcome {
            Ok(res) => {
              let _ = tx.send(Ok(res));
            }
            Err(_) => {
              let _ = tx.send(Err("读取账号 Cookie 异常".to_string()));
            }
          }
        }
      });
      unsafe { cookie_store.getAllCookies(&callback) };
    })
    .map_err(|_| "读取账号 Cookie 失败".to_string())?;
  let res = tokio::time::timeout(std::time::Duration::from_secs(15), receiver)
    .await
    .map_err(|_| "读取账号 Cookie 超时".to_string())
    .and_then(|r| r.map_err(|_| "读取账号 Cookie 中断".to_string()));
  let leftover = pin_id.swap(0, Ordering::SeqCst);
  if leftover != 0 {
    let _ = app_cleanup.run_on_main_thread(move || macos_store_pins::unpin_read_store(leftover));
  }
  res?
}

#[cfg(target_os = "macos")]
pub async fn write_macos_cookies_to_store(
  app: &tauri::AppHandle,
  uuid: Uuid,
  specs: &[ImportedCookieSpec],
  clear_hosts: &[String],
) -> Result<(), String> {
  use objc2::runtime::AnyObject;
  use objc2::{AnyThread, MainThreadMarker};
  use objc2_foundation::{ns_string, NSArray, NSDate, NSHTTPCookie, NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName, NSHTTPCookiePath, NSHTTPCookiePropertyKey, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteStrict, NSHTTPCookieSecure, NSHTTPCookieValue, NSMutableDictionary, NSString, NSUUID};
  use objc2_web_kit::WKWebsiteDataStore;
  use std::panic::{catch_unwind, AssertUnwindSafe};
  use std::ptr::NonNull;
  use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
  use std::sync::{Arc, Mutex};
  use tauri::Manager as _;

  if specs.is_empty() {
    return Ok(());
  }
  let _cookie_guard = macos_cookie_op_lock().lock().await;
  let specs_owned: Vec<ImportedCookieSpec> = specs
    .iter()
    .filter(|s| {
      is_valid_macos_cookie_field(&s.name, false)
        && is_valid_macos_cookie_field(&s.domain, false)
        && is_valid_macos_cookie_field(&s.value, true)
        && is_valid_macos_cookie_field(&s.path, true)
    })
    .cloned()
    .collect();
  if specs_owned.is_empty() {
    return Err("未能构造有效的 macOS Cookie，请检查粘贴格式".to_string());
  }
  let clear_hosts_owned: Vec<String> = clear_hosts
    .iter()
    .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
    .filter(|h| !h.is_empty())
    .collect();
  if !macos_supports_persistent_data_stores() {
    if let Ok(app_data_dir) = app.path().app_data_dir() {
      merge_macos13_disk_cookies(&app_data_dir, uuid, &specs_owned, &clear_hosts_owned);
    }
  }
  let (sender, receiver) = tokio::sync::oneshot::channel();
  let sender_slot = Arc::new(Mutex::new(Some(sender)));
  let batch_pin_id = Arc::new(AtomicU64::new(0));
  let batch_pin_main = Arc::clone(&batch_pin_id);
  let app_for_write = app.clone();
  let app_cleanup = app.clone();

  fn dispatch_write_all_on_main(
    batch_id: u64,
    sender_slot: &Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<(), String>>>>>,
    app: &tauri::AppHandle,
  ) {
    let dispatched = macos_store_pins::with_write_batch(batch_id, |batch| {
      let total = batch.cookies.len();
      if total == 0 {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Ok(()));
        }
        macos_store_pins::unpin_write_batch(batch_id);
        return;
      }
      let remaining = Arc::new(AtomicUsize::new(total));
      for ck in &batch.cookies {
        let rem = Arc::clone(&remaining);
        let snd = Arc::clone(sender_slot);
        let app_done = app.clone();
        let cb = block2::RcBlock::new(move || {
          let _ = catch_unwind(AssertUnwindSafe(|| {
            if rem.fetch_sub(1, Ordering::AcqRel) == 1 {
              let _ = app_done.run_on_main_thread(move || macos_store_pins::unpin_write_batch(batch_id));
              if let Some(tx) = snd.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = tx.send(Ok(()));
              }
            }
          }));
        });
        unsafe { batch.cookie_store.setCookie_completionHandler(ck, Some(&cb)) };
      }
    });
    if dispatched.is_none() {
      if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = tx.send(Err("写入账号 Cookie 已取消或超时".to_string()));
      }
    }
  }

  app
    .run_on_main_thread(move || {
      let Some(main_thread) = MainThreadMarker::new() else {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Err("写入账号 Cookie 失败".to_string()));
        }
        return;
      };
      let store = if macos_supports_persistent_data_stores() {
        let identifier = NSString::from_str(&uuid.to_string());
        let Some(identifier) = NSUUID::initWithUUIDString(NSUUID::alloc(), &identifier) else {
          if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Err("账号资料标识无效".to_string()));
          }
          return;
        };
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&identifier, main_thread) }
        live_store
      } else {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Ok(()));
        }
        return;
      };
      let cookie_store = unsafe { store.httpCookieStore() };

      let mut ns_cookies = Vec::with_capacity(specs_owned.len());
      let mut replace_conflicts = Vec::new();
      for spec in &specs_owned {
        let name = NSString::from_str(&spec.name);
        let value = NSString::from_str(&spec.value);
        let path = NSString::from_str(&spec.path);
        let domain = NSString::from_str(&spec.domain);
        let domain_lower = spec.domain.to_ascii_lowercase();
        let opposite_domain = match domain_lower.strip_prefix('.') {
          Some(bare) => bare.to_string(),
          None => format!(".{domain_lower}"),
        };
        if !specs_owned.iter().any(|candidate| {
          candidate.name == spec.name
            && candidate.domain.eq_ignore_ascii_case(&opposite_domain)
            && candidate.path == spec.path
        }) {
          replace_conflicts.push((spec.name.clone(), opposite_domain, spec.path.clone()));
        }

        let props: objc2::rc::Retained<NSMutableDictionary<NSHTTPCookiePropertyKey, AnyObject>> =
          unsafe {
            NSMutableDictionary::from_slices(
              &[
                NSHTTPCookieName,
                NSHTTPCookieValue,
                NSHTTPCookiePath,
                NSHTTPCookieDomain,
              ],
              &[&*name, &*value, &*path, &*domain],
            )
          };
        let ttl = spec
          .max_age_secs
          .unwrap_or(SESSION_COOKIE_FALLBACK_MAX_AGE_SECS)
          .clamp(60, 365 * 86_400);
        let expires_date = NSDate::dateWithTimeIntervalSinceNow(ttl as f64);
        unsafe {
          props.insert(NSHTTPCookieExpires, &*expires_date);
          if spec.secure {
            props.insert(NSHTTPCookieSecure, ns_string!("TRUE"));
          }
          if spec.http_only {
            props.insert(ns_string!("HttpOnly"), ns_string!("TRUE"));
          }
          if let Some(ss) = spec.same_site.as_deref() {
            match ss {
              "lax" => props.insert(NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteLax),
              "strict" => props.insert(NSHTTPCookieSameSitePolicy, NSHTTPCookieSameSiteStrict),
              _ => {}
            }
          }
        }
        let ck_res = catch_unwind(AssertUnwindSafe(|| unsafe {
          NSHTTPCookie::cookieWithProperties(&props)
        }));
        let Some(ck) = ck_res.ok().flatten() else {
          eprintln!("[cookie-import] macOS cookieWithProperties skipped: {} ({})", spec.name, spec.domain);
          continue;
        };
        ns_cookies.push(ck);
      }

      if ns_cookies.is_empty() {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Err("未能构造有效的 macOS Cookie，请检查粘贴格式".to_string()));
        }
        return;
      }

      let batch_id = macos_store_pins::pin_write_batch(store, cookie_store.clone(), ns_cookies);
      batch_pin_main.store(batch_id, Ordering::SeqCst);

      let sender_cb = Arc::clone(&sender_slot);
      let app_cb = app_for_write.clone();
      let set_all_cb = block2::RcBlock::new(move |existing: NonNull<NSArray<NSHTTPCookie>>| {
        let cb_res = catch_unwind(AssertUnwindSafe(|| {
          let mut to_delete = Vec::new();
          for old in unsafe { existing.as_ref() }.to_vec() {
            let old_name = old.name().to_string();
            let old_dom = old.domain().to_string().to_ascii_lowercase();
            let old_dom_clean = old_dom.trim_start_matches('.');
            let old_path = old.path().to_string();
            let clear_by_host = clear_hosts_owned
              .iter()
              .any(|h| crate::providers::host_matches(old_dom_clean, h));
            if clear_by_host
              || replace_conflicts
                .iter()
                .any(|(name, domain, path)| name == &old_name && domain == &old_dom && path == &old_path)
            {
              to_delete.push(old);
            }
          }
          if to_delete.is_empty() {
            if MainThreadMarker::new().is_some() {
              dispatch_write_all_on_main(batch_id, &sender_cb, &app_cb);
            } else {
              let snd = Arc::clone(&sender_cb);
              let app_w = app_cb.clone();
              let _ = app_cb.run_on_main_thread(move || dispatch_write_all_on_main(batch_id, &snd, &app_w));
            }
            return;
          }
          let del_remaining = Arc::new(AtomicUsize::new(to_delete.len()));
          let del_dispatched = macos_store_pins::with_write_batch(batch_id, |batch| {
            for old in &to_delete {
              let del_rem = Arc::clone(&del_remaining);
              let snd = Arc::clone(&sender_cb);
              let app_del = app_cb.clone();
              let del_cb = block2::RcBlock::new(move || {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                  if del_rem.fetch_sub(1, Ordering::AcqRel) == 1 {
                    let app_w = app_del.clone();
                    let snd_w = Arc::clone(&snd);
                    let _ = app_del.run_on_main_thread(move || {
                      dispatch_write_all_on_main(batch_id, &snd_w, &app_w);
                    });
                  }
                }));
              });
              unsafe { batch.cookie_store.deleteCookie_completionHandler(old, Some(&del_cb)) };
            }
          });
          if del_dispatched.is_none() {
            if let Some(tx) = sender_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
              let _ = tx.send(Err("写入账号 Cookie 已取消或超时".to_string()));
            }
          }
        }));
        if cb_res.is_err() {
          let _ = app_cb.run_on_main_thread(move || macos_store_pins::unpin_write_batch(batch_id));
          if let Some(tx) = sender_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Err("写入账号 Cookie 回调异常".to_string()));
          }
        }
      });
      unsafe { cookie_store.getAllCookies(&set_all_cb) };
    })
    .map_err(|_| "写入账号 Cookie 失败".to_string())?;
  let res = tokio::time::timeout(std::time::Duration::from_secs(15), receiver)
    .await
    .map_err(|_| "写入账号 Cookie 超时".to_string())
    .and_then(|r| r.map_err(|_| "写入账号 Cookie 中断".to_string()));
  if res.is_err() {
    let leftover = batch_pin_id.swap(0, Ordering::SeqCst);
    if leftover != 0 {
      let _ = app_cleanup.run_on_main_thread(move || macos_store_pins::unpin_write_batch(leftover));
    }
  }
  res?
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
pub async fn read_macos_cookie_header(
  app: &tauri::AppHandle,
  uuid: Uuid,
  url: url::Url,
) -> Result<String, String> {
  read_macos_cookies_for_url(app, uuid, url)
    .await
    .map(|(header, _)| header)
}

#[cfg(target_os = "macos")]
pub async fn read_macos_cookie_specs_for_hosts(
  app: &tauri::AppHandle,
  uuid: Uuid,
  allowed_hosts: Vec<String>,
) -> Result<Vec<ImportedCookieSpec>, String> {
  use objc2::{AnyThread, MainThreadMarker};
  use objc2_foundation::{NSArray, NSHTTPCookie, NSString, NSUUID};
  use objc2_web_kit::WKWebsiteDataStore;
  use std::panic::{catch_unwind, AssertUnwindSafe};
  use std::ptr::NonNull;
  use std::sync::atomic::{AtomicU64, Ordering};
  use std::sync::{Arc, Mutex};
  use tauri::Manager as _;

  let _cookie_guard = macos_cookie_op_lock().lock().await;
  let app_data_dir_cb = app.path().app_data_dir().ok();
  let (sender, receiver) = tokio::sync::oneshot::channel();
  let sender_slot = Arc::new(Mutex::new(Some(sender)));
  let pin_id = Arc::new(AtomicU64::new(0));
  let pin_id_cb = Arc::clone(&pin_id);
  let pin_id_main = Arc::clone(&pin_id);
  let app_cb = app.clone();
  let app_cleanup = app.clone();

  app
    .run_on_main_thread(move || {
      let Some(main_thread) = MainThreadMarker::new() else {
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Err("读取账号 Cookie 失败".to_string()));
        }
        return;
      };
      let store = if macos_supports_persistent_data_stores() {
        let identifier = NSString::from_str(&uuid.to_string());
        let Some(identifier) = NSUUID::initWithUUIDString(NSUUID::alloc(), &identifier) else {
          if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(Err("账号资料标识无效".to_string()));
          }
          return;
        };
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&identifier, main_thread) }
        live_store
      } else {
        let out = match app_data_dir_cb.as_deref() {
          Some(dir) => build_host_specs_from_macos13_disk(dir, uuid, &allowed_hosts),
          None => Vec::new(),
        };
        if let Some(tx) = sender_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = tx.send(Ok(out));
        }
        return;
      };
      let cookie_store = unsafe { store.httpCookieStore() };
      let store_pin = macos_store_pins::pin_read_store(store);
      pin_id_main.store(store_pin, Ordering::SeqCst);

      let sender_cb = Arc::clone(&sender_slot);
      let callback = block2::RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
          let now_ms = crate::storage::now_ms();
          let all_cookies = unsafe { cookies.as_ref() }.to_vec();
          if !macos_supports_persistent_data_stores() {
            if let Some(dir) = app_data_dir_cb.as_deref() {
              snapshot_ns_cookies_to_macos13_disk(dir, uuid, &all_cookies);
            }
          }
          let mut out = Vec::new();
          for cookie in all_cookies {
            let raw_domain = cookie.domain().to_string();
            let domain_norm = raw_domain.trim().trim_start_matches('.').to_ascii_lowercase();
            if domain_norm.is_empty()
              || !allowed_hosts
                .iter()
                .any(|allowed| crate::providers::host_matches(&domain_norm, allowed))
            {
              continue;
            }
            let expires_at_ms = cookie
              .expiresDate()
              .and_then(|date| unix_secs_f64_to_ms(date.timeIntervalSince1970()));
            let expired = expires_at_ms.is_some_and(|exp| exp <= now_ms)
              || cookie.expiresDate().is_some_and(|date| date.timeIntervalSinceNow() <= 0.0);
            if expired {
              continue;
            }
            let name = cookie.name().to_string();
            if name.is_empty() {
              continue;
            }
            let value = cookie.value().to_string();
            let path = cookie.path().to_string();
            let max_age_secs = expires_at_ms
              .map(|exp| ((exp.saturating_sub(now_ms)) / 1000).clamp(1, 365 * 86_400) as i64);
            let same_site = normalize_same_site(cookie.sameSitePolicy().as_ref().map(ToString::to_string).as_deref());
            out.push(ImportedCookieSpec {
              name,
              value,
              domain: if raw_domain.starts_with('.') {
                raw_domain.to_ascii_lowercase()
              } else {
                domain_norm
              },
              path: if path.is_empty() { "/".to_string() } else { path },
              secure: cookie.isSecure(),
              http_only: cookie.isHTTPOnly(),
              same_site,
              max_age_secs,
            });
          }
          out
        }));
        let id = pin_id_cb.swap(0, Ordering::SeqCst);
        if id != 0 {
          let _ = app_cb.run_on_main_thread(move || macos_store_pins::unpin_read_store(id));
        }
        if let Some(tx) = sender_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
          match outcome {
            Ok(out) => {
              let _ = tx.send(Ok(out));
            }
            Err(_) => {
              let _ = tx.send(Err("读取账号 Cookie 异常".to_string()));
            }
          }
        }
      });
      unsafe { cookie_store.getAllCookies(&callback) };
    })
    .map_err(|_| "读取账号 Cookie 失败".to_string())?;
  let res = tokio::time::timeout(std::time::Duration::from_secs(15), receiver)
    .await
    .map_err(|_| "读取账号 Cookie 超时".to_string())
    .and_then(|r| r.map_err(|_| "读取账号 Cookie 中断".to_string()));
  let leftover = pin_id.swap(0, Ordering::SeqCst);
  if leftover != 0 {
    let _ = app_cleanup.run_on_main_thread(move || macos_store_pins::unpin_read_store(leftover));
  }
  res?
}

#[cfg(desktop)]
pub async fn write_cookie_clipboard(app: &tauri::AppHandle, header: String) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  use arboard::SetExtApple;
  #[cfg(windows)]
  use arboard::SetExtWindows;

  if header.is_empty() {
    return Err("该账号暂无可复制的 Cookie，请先登录".to_string());
  }
  let (sender, receiver) = tokio::sync::oneshot::channel();
  app
    .run_on_main_thread(move || {
      let result = arboard::Clipboard::new().and_then(|mut clipboard| {
        let text = clipboard.set();
        #[cfg(any(target_os = "macos", windows))]
        let text = text.exclude_from_history();
        #[cfg(windows)]
        let text = text.exclude_from_cloud().exclude_from_monitoring();
        text.text(header)
      });
      let _ = sender.send(result.map_err(|_| "无法写入系统剪贴板，请重试".to_string()));
    })
    .map_err(|_| "无法写入系统剪贴板，请重试".to_string())?;
  receiver.await.map_err(|_| "写入系统剪贴板中断".to_string())?
}

const SESSION_COOKIE_FALLBACK_MAX_AGE_SECS: i64 = 7 * 86_400;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedCookieSpec {
  pub name: String,
  pub value: String,
  pub domain: String,
  pub path: String,
  pub secure: bool,
  pub http_only: bool,
  pub same_site: Option<String>,
  pub max_age_secs: Option<i64>,
}

fn normalize_same_site(raw: Option<&str>) -> Option<String> {
  let s = raw?.trim().to_ascii_lowercase();
  match s.as_str() {
    "lax" => Some("lax".to_string()),
    "strict" => Some("strict".to_string()),
    "none" | "no_restriction" => Some("none".to_string()),
    _ => None,
  }
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
  let y = y - i64::from(m <= 2);
  let era = if y >= 0 { y } else { y - 399 } / 400;
  let yoe = y - era * 400;
  let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
  let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
  era * 146_097 + doe - 719_468
}

fn parse_iso8601_utc_secs(raw: &str) -> Option<i64> {
  let s = raw.trim();
  let (date_part, rest) = s.split_once('T')?;
  let mut dp = date_part.split('-');
  let y = dp.next()?.parse::<i64>().ok()?;
  let m = dp.next()?.parse::<i64>().ok()?;
  let d = dp.next()?.parse::<i64>().ok()?;
  if dp.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
    return None;
  }
  let time_core = rest.trim_end_matches('Z').split(['+', '-', '.']).next()?;
  let mut tp = time_core.split(':');
  let hh = tp.next()?.parse::<i64>().ok()?;
  let mm = tp.next()?.parse::<i64>().ok()?;
  let ss = tp.next().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
  if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=60).contains(&ss) {
    return None;
  }
  Some(days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss)
}

fn parse_http_month(mon: &str) -> Option<i64> {
  match mon.trim().get(..3)?.to_ascii_lowercase().as_str() {
    "jan" => Some(1),
    "feb" => Some(2),
    "mar" => Some(3),
    "apr" => Some(4),
    "may" => Some(5),
    "jun" => Some(6),
    "jul" => Some(7),
    "aug" => Some(8),
    "sep" => Some(9),
    "oct" => Some(10),
    "nov" => Some(11),
    "dec" => Some(12),
    _ => None,
  }
}

fn parse_hms_utc(raw: &str) -> Option<(i64, i64, i64)> {
  let mut tp = raw.trim().split(':');
  let hh = tp.next()?.parse::<i64>().ok()?;
  let mm = tp.next()?.parse::<i64>().ok()?;
  let ss = tp.next()?.parse::<i64>().ok()?;
  if tp.next().is_some() || !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=60).contains(&ss) {
    return None;
  }
  Some((hh, mm, ss))
}

fn parse_http_cookie_expires_utc_secs(raw: &str) -> Option<i64> {
  if let Some(ts) = parse_iso8601_utc_secs(raw) {
    return Some(ts);
  }
  let trimmed = raw.trim();
  let without_wkday = match trimmed.split_once(',') {
    Some((_, rest)) => rest.trim(),
    None => trimmed,
  };
  let tokens: Vec<&str> = without_wkday.split_whitespace().collect();
  // RFC 1123: 01 Jan 1970 00:00:00 GMT
  if tokens.len() >= 5 {
    if let (Ok(d), Some(m), Ok(mut y), Some((hh, mm, ss))) = (
      tokens[0].parse::<i64>(),
      parse_http_month(tokens[1]),
      tokens[2].parse::<i64>(),
      parse_hms_utc(tokens[3]),
    ) {
      if (0..=69).contains(&y) {
        y += 2000;
      } else if (70..=99).contains(&y) {
        y += 1900;
      }
      if (1..=31).contains(&d) && (1601..=9999).contains(&y) {
        return Some(days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss);
      }
    }
  }
  // RFC 850: 01-Jan-70 00:00:00 GMT
  if tokens.len() >= 3 && tokens[0].contains('-') {
    let mut dp = tokens[0].split('-');
    if let (Some(d_s), Some(m_s), Some(y_s)) = (dp.next(), dp.next(), dp.next()) {
      if dp.next().is_none() {
        if let (Ok(d), Some(m), Ok(mut y), Some((hh, mm, ss))) = (
          d_s.parse::<i64>(),
          parse_http_month(m_s),
          y_s.parse::<i64>(),
          parse_hms_utc(tokens[1]),
        ) {
          if (0..=69).contains(&y) {
            y += 2000;
          } else if (70..=99).contains(&y) {
            y += 1900;
          }
          if (1..=31).contains(&d) && (1601..=9999).contains(&y) {
            return Some(days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss);
          }
        }
      }
    }
  }
  // ANSI C asctime(): [Sun] Nov  6 08:49:37 1994
  let asc = if tokens.len() >= 5 && parse_http_month(tokens[0]).is_none() {
    &tokens[1..]
  } else {
    &tokens[..]
  };
  if asc.len() >= 4 {
    if let (Some(m), Ok(d), Some((hh, mm, ss)), Ok(y)) = (
      parse_http_month(asc[0]),
      asc[1].parse::<i64>(),
      parse_hms_utc(asc[2]),
      asc[3].parse::<i64>(),
    ) {
      if (1..=31).contains(&d) && (1601..=9999).contains(&y) {
        return Some(days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss);
      }
    }
  }
  None
}

fn parse_cookie_expiry_secs(val: &serde_json::Value) -> Option<i64> {
  if let Some(raw_exp) = val.as_f64().filter(|n| n.is_finite() && *n > 0.0) {
    return Some(if raw_exp > 1_000_000_000_000.0 {
      (raw_exp / 1000.0) as i64
    } else {
      raw_exp as i64
    });
  }
  if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
    if let Ok(raw_exp) = s.parse::<f64>() {
      if raw_exp.is_finite() && raw_exp > 0.0 {
        return Some(if raw_exp > 1_000_000_000_000.0 {
          (raw_exp / 1000.0) as i64
        } else {
          raw_exp as i64
        });
      }
    }
    return parse_iso8601_utc_secs(s);
  }
  None
}

fn is_valid_identity_email_str(s: &str) -> bool {
  let Some((local, domain)) = s.split_once('@') else {
    return false;
  };
  if local.is_empty() || domain.len() < 4 || !domain.contains('.') {
    return false;
  }
  if !local
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || b"._%+-".contains(&b))
  {
    return false;
  }
  let mut parts = domain.split('.');
  let Some(last) = parts.clone().last() else {
    return false;
  };
  if last.len() < 2 || !last.bytes().all(|b| b.is_ascii_alphabetic()) {
    return false;
  }
  parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

fn is_bad_identity_email(email: &str) -> bool {
  let lower = email.to_ascii_lowercase();
  let prefix_bad = [
    "support@",
    "privacy@",
    "help@",
    "legal@",
    "press@",
    "noreply@",
    "no-reply@",
    "info@",
    "security@",
    "contact@",
    "abuse@",
    "feedback@",
    "sales@",
    "terms@",
    "hello@",
    "team@",
    "admin@",
    "postmaster@",
    "notifications@",
  ];
  if prefix_bad.iter().any(|p| lower.starts_with(p)) {
    return true;
  }
  lower.ends_with("@example.com")
    || lower.ends_with("@sentry.io")
    || lower.ends_with("@wixpress.com")
}

fn is_provider_identity_email(email: &str) -> bool {
  let lower = email.to_ascii_lowercase();
  lower.ends_with("@muse.ai")
    || lower.ends_with("@mail.muse.ai")
    || lower.ends_with("@meta.com")
    || lower.ends_with("@facebook.com")
}

fn push_email_candidates_from_text(text: &str, out: &mut Vec<String>) {
  let bytes = text.as_bytes();
  for (idx, &b) in bytes.iter().enumerate() {
    if b != b'@' {
      continue;
    }
    let mut start = idx;
    while start > 0 {
      let c = bytes[start - 1];
      if c.is_ascii_alphanumeric() || b"._%+-".contains(&c) {
        start -= 1;
      } else {
        break;
      }
    }
    let mut end = idx + 1;
    while end < bytes.len() {
      let c = bytes[end];
      if c.is_ascii_alphanumeric() || b".-".contains(&c) {
        end += 1;
      } else {
        break;
      }
    }
    let candidate = text[start..end].trim_matches('.').to_ascii_lowercase();
    if is_valid_identity_email_str(&candidate) && !is_bad_identity_email(&candidate) {
      out.push(candidate);
    }
  }
}

fn percent_decode_lossy(input: &str) -> String {
  let bytes = input.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' && i + 2 < bytes.len() {
      let h1 = (bytes[i + 1] as char).to_digit(16);
      let h2 = (bytes[i + 2] as char).to_digit(16);
      if let (Some(a), Some(b)) = (h1, h2) {
        out.push(((a << 4) | b) as u8);
        i += 3;
        continue;
      }
    }
    out.push(bytes[i]);
    i += 1;
  }
  String::from_utf8_lossy(&out).into_owned()
}

fn decode_base64_url_loose(input: &str) -> Option<Vec<u8>> {
  let clean = input.trim().trim_end_matches('=');
  if clean.len() < 4 {
    return None;
  }
  let mut out = Vec::with_capacity((clean.len() * 3) / 4);
  let mut buf: u32 = 0;
  let mut bits: u8 = 0;
  for b in clean.bytes() {
    let val = match b {
      b'A'..=b'Z' => b - b'A',
      b'a'..=b'z' => b - b'a' + 26,
      b'0'..=b'9' => b - b'0' + 52,
      b'-' | b'+' => 62,
      b'_' | b'/' => 63,
      _ => return None,
    };
    buf = (buf << 6) | (val as u32);
    bits += 6;
    if bits >= 8 {
      bits -= 8;
      out.push(((buf >> bits) & 0xff) as u8);
    }
  }
  Some(out)
}

fn extract_emails_from_json_value(val: &serde_json::Value, depth: u8, out: &mut Vec<String>) {
  if depth > 6 {
    return;
  }
  const EMAIL_KEYS: &[&str] = &[
    "email",
    "user_email",
    "userEmail",
    "contact_email",
    "contactEmail",
    "primary_email",
    "primaryEmail",
    "email_address",
    "emailAddress",
    "billing_email",
    "billingEmail",
    "customer_email",
    "customerEmail",
    "login_email",
    "loginEmail",
    "account_email",
    "accountEmail",
    "verified_email",
    "verifiedEmail",
    "display_label",
    "displayLabel",
    "contact_point",
    "contactPoint",
    "sub",
    "preferred_username",
    "upn",
  ];
  match val {
    serde_json::Value::Object(map) => {
      for k in EMAIL_KEYS {
        if let Some(s) = map.get(*k).and_then(|v| v.as_str()) {
          push_email_candidates_from_text(s, out);
        }
      }
      for v in map.values() {
        if v.is_object() || v.is_array() {
          extract_emails_from_json_value(v, depth + 1, out);
        }
      }
    }
    serde_json::Value::Array(arr) => {
      for item in arr.iter().take(20) {
        extract_emails_from_json_value(item, depth + 1, out);
      }
    }
    _ => {}
  }
}

pub fn extract_identity_hint_from_cookies(specs: &[ImportedCookieSpec]) -> Option<String> {
  let mut candidates = Vec::new();
  for spec in specs {
    let decoded = percent_decode_lossy(&spec.value);
    push_email_candidates_from_text(&spec.value, &mut candidates);
    if decoded != spec.value {
      push_email_candidates_from_text(&decoded, &mut candidates);
    }

    let mut b64_segments: Vec<&str> = Vec::new();
    let trimmed = decoded.trim();
    if trimmed.matches('.').count() >= 2 {
      for seg in trimmed.split('.').skip(1).take(2) {
        b64_segments.push(seg);
      }
    } else if !trimmed.contains('.') {
      b64_segments.push(trimmed);
    }

    for seg in b64_segments {
      if let Some(bytes) = decode_base64_url_loose(seg) {
        if let Ok(text) = std::str::from_utf8(&bytes) {
          if let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
            extract_emails_from_json_value(&json, 0, &mut candidates);
          } else if text.contains('@') {
            push_email_candidates_from_text(text, &mut candidates);
          }
        }
      }
    }
  }

  candidates
    .iter()
    .find(|e| !is_provider_identity_email(e))
    .cloned()
    .or_else(|| candidates.into_iter().next())
}

#[cfg(all(desktop, any(test, not(any(windows, target_os = "macos")))))]
pub fn imported_cookie_to_tauri(
  spec: &ImportedCookieSpec,
) -> Result<tauri::webview::Cookie<'static>, String> {
  let max_age = spec
    .max_age_secs
    .unwrap_or(SESSION_COOKIE_FALLBACK_MAX_AGE_SECS)
    .clamp(60, 365 * 86_400);
  let mut template = format!("k=v; Domain={}; Path={}; Max-Age={max_age}", spec.domain, spec.path);
  if spec.secure {
    template.push_str("; Secure");
  }
  if spec.http_only {
    template.push_str("; HttpOnly");
  }
  if let Some(ss) = spec.same_site.as_deref() {
    match ss {
      "lax" => template.push_str("; SameSite=Lax"),
      "strict" => template.push_str("; SameSite=Strict"),
      "none" => template.push_str("; SameSite=None"),
      _ => {}
    }
  }
  let mut cookie =
    tauri::webview::Cookie::parse(template).map_err(|_| "Cookie 属性无效".to_string())?;
  cookie.set_name(spec.name.clone());
  cookie.set_value(spec.value.clone());
  Ok(cookie)
}

#[cfg(target_os = "linux")]
pub async fn read_linux_cookie_specs(
  webview: &tauri::Webview,
  allowed_hosts: Vec<String>,
) -> Result<Vec<ImportedCookieSpec>, String> {
  let wv = webview.clone();
  let task = tauri::async_runtime::spawn_blocking(move || {
    let cookies = wv
      .cookies()
      .map_err(|_| "读取 Linux WebView Cookie 失败".to_string())?;
    let now = crate::storage::now_ms();
    let mut specs = Vec::with_capacity(cookies.len());
    for cookie in cookies {
      let name = cookie.name().trim().to_string();
      if name.is_empty() {
        continue;
      }
      let domain = cookie
        .domain()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
      let host = domain.trim_start_matches('.');
      if host.is_empty()
        || !allowed_hosts
          .iter()
          .any(|allowed| crate::providers::host_matches(host, allowed))
      {
        continue;
      }
      let max_age_secs = match cookie.expires_datetime() {
        None => None,
        Some(dt) => match unix_secs_i64_to_ms(dt.unix_timestamp()) {
          Some(exp_ms) if exp_ms > now => {
            Some(((exp_ms - now) / 1000).clamp(1, 365 * 24 * 3600) as i64)
          }
          _ => continue,
        },
      };
      let same_site = cookie.same_site().and_then(|ss| match ss {
        tauri::webview::cookie::SameSite::Lax => Some("lax".to_string()),
        tauri::webview::cookie::SameSite::Strict => Some("strict".to_string()),
        tauri::webview::cookie::SameSite::None => Some("none".to_string()),
      });
      specs.push(ImportedCookieSpec {
        name,
        value: cookie.value().to_string(),
        domain,
        path: cookie.path().unwrap_or("/").to_string(),
        secure: cookie.secure().unwrap_or(false),
        http_only: cookie.http_only().unwrap_or(false),
        same_site,
        max_age_secs,
      });
    }
    Ok(specs)
  });
  tokio::time::timeout(std::time::Duration::from_secs(12), task)
    .await
    .map_err(|_| "读取 Linux WebView Cookie 超时".to_string())?
    .map_err(|_| "读取 Linux WebView Cookie 中断".to_string())?
}

#[cfg(target_os = "linux")]
pub async fn write_linux_cookie_specs(
  webview: &tauri::Webview,
  specs: &[ImportedCookieSpec],
  clear_hosts: &[String],
) -> Result<(), String> {
  let tauri_cookies = specs
    .iter()
    .map(imported_cookie_to_tauri)
    .collect::<Result<Vec<_>, _>>()?;
  if !clear_hosts.is_empty() {
    if let Ok(existing_cookies) = webview.cookies() {
      for old in existing_cookies {
        if let Some(dom) = old.domain() {
          let clean_dom = dom.trim_start_matches('.').to_ascii_lowercase();
          let matched = clear_hosts.iter().any(|h| {
            let ch = h.trim().trim_start_matches('.').to_ascii_lowercase();
            !ch.is_empty() && (clean_dom == ch || clean_dom.ends_with(&format!(".{ch}")))
          });
          if matched {
            let _ = webview.delete_cookie(old);
          }
        }
      }
    }
  }
  for cookie in tauri_cookies {
    webview
      .set_cookie(cookie)
      .map_err(|err| format!("写入 Cookie 失败: {err}"))?;
  }
  Ok(())
}

#[cfg(windows)]
pub async fn write_windows_cookie_specs(
  webview: &tauri::Webview,
  specs: &[ImportedCookieSpec],
  clear_hosts: &[String],
) -> Result<(), String> {
  use std::collections::HashSet;
  use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_2, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT};
  use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
  use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};

  let replace_conflicts: HashSet<(String, String, String)> = specs
    .iter()
    .filter_map(|spec| {
      let domain = spec.domain.to_ascii_lowercase();
      let opposite = domain
        .strip_prefix('.')
        .map(ToString::to_string)
        .unwrap_or_else(|| format!(".{domain}"));
      let has_opposite = specs.iter().any(|other| {
        other.name == spec.name
          && other.domain.eq_ignore_ascii_case(&opposite)
          && other.path == spec.path
      });
      (!has_opposite).then(|| (spec.name.clone(), opposite, spec.path.clone()))
    })
    .collect();
  let clear_hosts_owned: Vec<String> = clear_hosts
    .iter()
    .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
    .filter(|h| !h.is_empty())
    .collect();

  let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
  let pending_specs = specs.to_vec();
  webview
    .with_webview(move |view| unsafe {
      let result = (|| {
        let core = view.controller().CoreWebView2()?.cast::<ICoreWebView2_2>()?;
        let manager = core.CookieManager()?;
        let apply_all = move |mgr: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2CookieManager,
                              items: Vec<ImportedCookieSpec>|
              -> Result<(), windows::core::Error> {
          let now = (crate::storage::now_ms() / 1000) as i64;
          let mut cookies = Vec::with_capacity(items.len());
          for spec in items {
            let cookie = mgr.CreateCookie(
              &HSTRING::from(&spec.name),
              &HSTRING::from(&spec.value),
              &HSTRING::from(&spec.domain),
              &HSTRING::from(&spec.path),
            )?;
            let max_age = spec
              .max_age_secs
              .unwrap_or(SESSION_COOKIE_FALLBACK_MAX_AGE_SECS)
              .clamp(60, 365 * 86_400);
            cookie.SetExpires((now + max_age) as f64)?;
            cookie.SetIsSecure(spec.secure)?;
            cookie.SetIsHttpOnly(spec.http_only)?;
            let same_site = match spec.same_site.as_deref() {
              Some("lax") => Some(COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX),
              Some("strict") => Some(COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT),
              Some("none") => Some(COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE),
              _ => None,
            };
            if let Some(same_site) = same_site {
              cookie.SetSameSite(same_site)?;
            }
            cookies.push(cookie);
          }
          for cookie in cookies {
            mgr.AddOrUpdateCookie(&cookie)?;
          }
          Ok(())
        };

        if replace_conflicts.is_empty() && clear_hosts_owned.is_empty() {
          apply_all(&manager, pending_specs)?;
          let _ = sender.send(Ok(()));
          return Ok::<(), windows::core::Error>(());
        }

        let mgr_cb = manager.clone();
        let completed = sender.clone();
        manager.GetCookies(
          PCWSTR::null(),
          &GetCookiesCompletedHandler::create(Box::new(move |status, existing_list| {
            let step = (|| {
              status?;
              if let Some(list) = existing_list {
                let mut count = 0;
                list.Count(&mut count)?;
                for index in 0..count {
                  let old = list.GetValueAtIndex(index)?;
                  let mut raw = PWSTR::null();
                  old.Name(&mut raw)?;
                  let name = take_pwstr(raw);
                  old.Domain(&mut raw)?;
                  let domain = take_pwstr(raw).to_ascii_lowercase();
                  let dom_clean = domain.trim_start_matches('.');
                  old.Path(&mut raw)?;
                  let path = take_pwstr(raw);
                  let clear_by_host = clear_hosts_owned
                    .iter()
                    .any(|h| crate::providers::host_matches(dom_clean, h));
                  if clear_by_host || replace_conflicts.contains(&(name, domain, path)) {
                    let _ = mgr_cb.DeleteCookie(&old);
                  }
                }
              }
              apply_all(&mgr_cb, pending_specs.clone())
            })();
            let _ = completed.send(step.map_err(|error| format!("写入 Cookie 失败: {error}")));
            Ok(())
          })),
        )
      })();
      if let Err(error) = result {
        let _ = sender.send(Err(format!("写入 Cookie 失败: {error}")));
      }
    })
    .map_err(|error| format!("访问 Windows WebView2 失败: {error}"))?;
  tokio::time::timeout(std::time::Duration::from_secs(6), receiver.recv())
    .await
    .map_err(|_| "写入账号 Cookie 超时".to_string())?
    .ok_or_else(|| "写入账号 Cookie 中断".to_string())??;

  let written = read_windows_cookie_specs(webview, Vec::new()).await?;
  let written_by_scope: std::collections::HashMap<_, _> = written
    .iter()
    .map(|cookie| {
      let path = if cookie.path.is_empty() { "/" } else { cookie.path.as_str() };
      ((cookie.name.as_str(), cookie.domain.as_str(), path), cookie)
    })
    .collect();
  let mut expected_by_scope = std::collections::HashMap::new();
  for spec in specs {
    let path = if spec.path.is_empty() { "/" } else { spec.path.as_str() };
    expected_by_scope.insert(
      (spec.name.as_str(), spec.domain.to_ascii_lowercase(), path),
      spec,
    );
  }
  if expected_by_scope.iter().any(|((name, domain, path), spec)| {
    written_by_scope
      .get(&(*name, domain.as_str(), *path))
      .is_none_or(|cookie| {
        cookie.value != spec.value
          || cookie.secure != spec.secure
          || cookie.http_only != spec.http_only
          || spec
            .same_site
            .as_ref()
            .is_some_and(|same_site| cookie.same_site.as_ref() != Some(same_site))
      })
  }) {
    return Err("部分 Cookie 未写入 Windows 隔离资料".to_string());
  }
  Ok(())
}

#[cfg(windows)]
pub async fn read_windows_cookie_specs(
  webview: &tauri::Webview,
  allowed_hosts: Vec<String>,
) -> Result<Vec<ImportedCookieSpec>, String> {
  use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2_2, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE, COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT};
  use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
  use windows::core::{Interface, BOOL, PCWSTR, PWSTR};

  let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
  webview
    .with_webview(move |view| unsafe {
      let result = (|| {
        let manager = view.controller().CoreWebView2()?.cast::<ICoreWebView2_2>()?.CookieManager()?;
        let completed = sender.clone();
        manager.GetCookies(
          PCWSTR::null(), &GetCookiesCompletedHandler::create(Box::new(move |status, cookies| {
            let result = (|| {
              status?;
              let mut specs = Vec::new();
              let Some(cookies) = cookies else { return Ok(specs); };
              let mut count = 0;
              cookies.Count(&mut count)?;
              let now = crate::storage::now_ms();
              for index in 0..count {
                let cookie = cookies.GetValueAtIndex(index)?;
                let mut raw_domain = PWSTR::null();
                cookie.Domain(&mut raw_domain)?;
                let domain = take_pwstr(raw_domain).to_ascii_lowercase();
                let host = domain.trim_start_matches('.');
                if host.is_empty()
                  || !allowed_hosts.iter().any(|allowed| crate::providers::host_matches(host, allowed))
                {
                  continue;
                }
                let mut expires = 0.0;
                let mut session = BOOL::default();
                cookie.Expires(&mut expires)?;
                cookie.IsSession(&mut session)?;
                let max_age_secs = if session.as_bool() {
                  None
                } else {
                  let Some(expiry) = unix_secs_f64_to_ms(expires).filter(|expiry| *expiry > now) else {
                    continue;
                  };
                  Some(((expiry - now) / 1000).clamp(1, 365 * 86_400) as i64)
                };
                let mut raw = PWSTR::null();
                cookie.Name(&mut raw)?;
                let name = take_pwstr(raw);
                cookie.Value(&mut raw)?;
                let value = take_pwstr(raw);
                cookie.Path(&mut raw)?;
                let path = take_pwstr(raw);
                let mut secure = BOOL::default();
                let mut http_only = BOOL::default();
                let mut same_site = COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX;
                cookie.IsSecure(&mut secure)?;
                cookie.IsHttpOnly(&mut http_only)?;
                cookie.SameSite(&mut same_site)?;
                specs.push(ImportedCookieSpec {
                  name,
                  value,
                  domain,
                  path,
                  secure: secure.as_bool(),
                  http_only: http_only.as_bool(),
                  same_site: match same_site {
                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX => Some("lax".to_string()),
                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT => Some("strict".to_string()),
                    COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE => Some("none".to_string()),
                    _ => None,
                  },
                  max_age_secs,
                });
              }
              Ok::<_, windows::core::Error>(specs)
            })();
            let _ = completed.send(result.map_err(|error| format!("读取账号 Cookie 失败: {error}")));
            Ok(())
          })),
        )
      })();
      if let Err(error) = result {
        let _ = sender.send(Err(format!("读取账号 Cookie 失败: {error}")));
      }
    })
    .map_err(|error| format!("访问 Windows WebView2 失败: {error}"))?;
  tokio::time::timeout(std::time::Duration::from_secs(6), receiver.recv())
    .await
    .map_err(|_| "读取账号 Cookie 超时".to_string())?
    .ok_or_else(|| "读取账号 Cookie 中断".to_string())?
}

#[cfg_attr(not(mobile), allow(dead_code))]
pub fn imported_cookie_to_set_cookie_header(spec: &ImportedCookieSpec) -> String {
  let max_age = spec
    .max_age_secs
    .unwrap_or(SESSION_COOKIE_FALLBACK_MAX_AGE_SECS)
    .clamp(60, 365 * 86_400);
  let mut header = format!("{}={}", spec.name, spec.value);
  if !spec.name.starts_with("__Host-") && spec.domain.starts_with('.') {
    header.push_str(&format!("; Domain={}", spec.domain));
  }
  header.push_str(&format!("; Path={}; Max-Age={max_age}", spec.path));
  if spec.secure {
    header.push_str("; Secure");
  }
  if spec.http_only {
    header.push_str("; HttpOnly");
  }
  if let Some(ss) = spec.same_site.as_deref() {
    match ss {
      "lax" => header.push_str("; SameSite=Lax"),
      "strict" => header.push_str("; SameSite=Strict"),
      "none" => header.push_str("; SameSite=None"),
      _ => {}
    }
  }
  header
}

/// Hapus folder profile dengan retry: sesudah webview ditutup,
/// proses browser WebView2 keluar asinkron dan file profile masih
/// terkunci sesaat di Windows. Sekali coba langsung gagal ->
/// pending_cleanup macet dan akun tidak bisa login lagi.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) async fn remove_dir_all_with_retry(path: &Path) -> Result<(), String> {
  let mut last_err = None;
  for attempt in 0..15 {
    match std::fs::remove_dir_all(path) {
      Ok(()) => return Ok(()),
      Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
      Err(err) => {
        last_err = Some(err);
        if attempt + 1 < 15 {
          tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
      }
    }
  }
  Err(format!(
    "清理资料目录被占用或失败: {}",
    last_err.map(|e| e.to_string()).unwrap_or_default()
  ))
}

#[cfg(desktop)]
pub async fn delete_desktop_profile(
  app: &tauri::AppHandle,
  app_data_dir: &Path,
  uuid_str: &str,
) -> Result<(), String> {
  let parsed = Uuid::parse_str(uuid_str).map_err(|e| format!("非法 UUID: {e}"))?;

  #[cfg(target_os = "macos")]
  {
    let macos13_cookie_file = macos13_cookie_file_path(app_data_dir, parsed);
    let _cookie_guard = macos_cookie_op_lock().lock().await;
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
    let uuid_formatted = parsed.hyphenated().to_string();
    let tx_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));

    app
      .run_on_main_thread(move || {
        use objc2::runtime::Bool;
        use objc2::AnyThread;
        use objc2_foundation::{NSError, NSString, NSUUID};
        use objc2_web_kit::WKWebsiteDataStore;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let cls = objc2::class!(WKWebsiteDataStore);
        let responds: Bool = unsafe {
          objc2::msg_send![cls, respondsToSelector: objc2::sel!(removeDataStoreForIdentifier:completionHandler:)]
        };
        if !responds.as_bool() {
          let _ = std::fs::remove_file(&macos13_cookie_file);
          if let Some(sender) = tx_cell.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(Ok(()));
          }
          return;
        }

        let ns_str = NSString::from_str(&uuid_formatted);
        let Some(ns_uuid) = NSUUID::initWithUUIDString(NSUUID::alloc(), &ns_str) else {
          if let Some(sender) = tx_cell.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(Err("构造 NSUUID 失败".to_string()));
          }
          return;
        };

        let Some(mtm) = objc2::MainThreadMarker::new() else {
          if let Some(sender) = tx_cell.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(Err("当前不在 macOS 主线程".to_string()));
          }
          return;
        };

        let tx_inner = tx_cell.clone();
        let block = block2::RcBlock::new(move |err: *mut NSError| {
          let outcome = catch_unwind(AssertUnwindSafe(|| {
            if err.is_null() {
              Ok(())
            } else {
              let msg = unsafe { (&*err).localizedDescription().to_string() };
              if msg.to_ascii_lowercase().contains("not exist")
                || msg.to_ascii_lowercase().contains("not found")
              {
                Ok(())
              } else {
                Err(format!("移除 WKWebsiteDataStore 失败: {msg}"))
              }
            }
          }))
          .unwrap_or_else(|_| Err("移除 WKWebsiteDataStore 回调异常".to_string()));
          if let Some(sender) = tx_inner.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = sender.send(outcome);
          }
        });

        unsafe {
          WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&ns_uuid, &block, mtm);
        }
      })
      .map_err(|e| format!("调度主线程清理 WKWebsiteDataStore 失败: {e}"))?;

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(15), rx)
      .await
      .map_err(|_| "等待 WKWebsiteDataStore 清理完成超时".to_string())?
      .map_err(|_| "等待 WKWebsiteDataStore 清理完成中断".to_string())?;
    let _ = std::fs::remove_file(macos13_cookie_file_path(app_data_dir, parsed));
    unregister_macos13_webview_store(parsed);
    outcome
  }

  #[cfg(not(target_os = "macos"))]
  {
    let _ = (app, parsed);
    let profile_dir = app_data_dir.join("profiles").join(uuid_str);
    remove_dir_all_with_retry(&profile_dir).await
  }
}


#[cfg(target_os = "macos")]
fn find_macos_app_bundle_for_current_exe() -> Option<std::path::PathBuf> {
  let exe = std::env::current_exe().ok()?;
  for ancestor in exe.ancestors() {
    if ancestor
      .extension()
      .and_then(|e| e.to_str())
      .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
      return Some(ancestor.to_path_buf());
    }
  }
  None
}

#[cfg(desktop)]
pub fn focus_main_window(app: &tauri::AppHandle) {
  use tauri::Manager;
  #[cfg(target_os = "macos")]
  {
    let app_handle = app.clone();
    std::thread::spawn(move || {
      let activate_once = |app_ref: &tauri::AppHandle| {
        if let Some(bundle) = find_macos_app_bundle_for_current_exe() {
          let _ = std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(&bundle)
            .output();
        }
        let pid = std::process::id();
        let script = format!(
          "tell application \"System Events\" to set frontmost of first application process whose unix id is {pid} to true"
        );
        let _ = std::process::Command::new("/usr/bin/osascript")
          .args(["-e", &script])
          .output();
        let app_ui = app_ref.clone();
        let _ = app_ref.run_on_main_thread(move || {
          unsafe {
            use objc2::msg_send;
            use objc2::runtime::{AnyClass, AnyObject, Bool};
            if let Some(cls) = AnyClass::get(c"NSRunningApplication") {
              let current: *mut AnyObject = msg_send![cls, currentApplication];
              if !current.is_null() {
                let _: Bool = msg_send![current, activateWithOptions: 3usize];
              }
            }
            if let Some(ns_app_cls) = AnyClass::get(c"NSApplication") {
              let shared: *mut AnyObject = msg_send![ns_app_cls, sharedApplication];
              if !shared.is_null() {
                let _: () = msg_send![shared, activateIgnoringOtherApps: Bool::YES];
              }
            }
          }
          if let Some(win) = app_ui.get_window("main") {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
          }
        });
      };
      activate_once(&app_handle);
      std::thread::sleep(std::time::Duration::from_millis(220));
      activate_once(&app_handle);
    });
  }
  #[cfg(not(target_os = "macos"))]
  {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
      if let Some(win) = app_handle.get_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
      }
    });
  }
}


pub fn default_rustls_crypto_provider() -> rustls::crypto::CryptoProvider {
  rustls::crypto::ring::default_provider()
}

pub fn new_reqwest_client_builder_with_alpn(alpn_http1_only: bool) -> reqwest::ClientBuilder {
  use std::sync::{Arc, OnceLock};
  static TLS_CFG_H1: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
  static TLS_CFG_H2: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
  let build_cfg = |http1_only: bool| -> Arc<rustls::ClientConfig> {
    let _ = default_rustls_crypto_provider().install_default();
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
      for cert in rustls_native_certs::load_native_certs().certs {
        let _ = root_store.add(cert);
      }
    }
    let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
      default_rustls_crypto_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("valid default TLS versions")
    .with_root_certificates(root_store)
    .with_no_client_auth();
    tls.alpn_protocols = if http1_only {
      vec![b"http/1.1".to_vec()]
    } else {
      vec![b"h2".to_vec(), b"http/1.1".to_vec()]
    };
    Arc::new(tls)
  };
  let cfg = if alpn_http1_only {
    TLS_CFG_H1.get_or_init(|| build_cfg(true))
  } else {
    TLS_CFG_H2.get_or_init(|| build_cfg(false))
  };
  reqwest::Client::builder().tls_backend_preconfigured((**cfg).clone())
}

pub fn new_reqwest_client_builder() -> reqwest::ClientBuilder {
  new_reqwest_client_builder_with_alpn(false)
}

pub fn reveal_path_in_file_manager(path: &Path) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    if path.exists() {
      std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开访达失败: {e}"))
    } else if let Some(parent) = path.parent().filter(|p| p.exists()) {
      std::process::Command::new("open").arg(parent).spawn().map(|_| ()).map_err(|e| format!("打开文件夹失败: {e}"))
    } else {
      Err("文件已被移动或删除".to_string())
    }
  }
  #[cfg(windows)]
  {
    use std::os::windows::process::CommandExt;

    if path.exists() {
      let raw = path.to_string_lossy();
      let clean = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
      std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{clean}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("打开资源管理器失败: {e}"))
    } else if let Some(parent) = path.parent().filter(|p| p.exists()) {
      std::process::Command::new("explorer.exe").arg(parent).spawn().map(|_| ()).map_err(|e| format!("打开文件夹失败: {e}"))
    } else {
      Err("文件已被移动或删除".to_string())
    }
  }
  #[cfg(all(not(target_os = "macos"), not(windows)))]
  {
    if let Some(target) = path.parent().filter(|p| p.exists()) {
      std::process::Command::new("xdg-open").arg(target).spawn().map(|_| ()).map_err(|e| format!("打开文件夹失败: {e}"))
    } else if path.exists() {
      std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ()).map_err(|e| format!("打开文件失败: {e}"))
    } else {
      Err("文件已被移动或删除".to_string())
    }
  }
}

#[cfg(windows)]
pub async fn try_suspend_windows_webview(webview: &tauri::Webview) -> bool {
  let (tx, rx) = tokio::sync::oneshot::channel::<bool>();
  let tx_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
  let tx_outer = std::sync::Arc::clone(&tx_slot);
  let scheduled = webview.with_webview(move |pwv| unsafe {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows::core::{Interface, BOOL};

    let controller = pwv.controller();
    let mut visible = BOOL::default();
    if controller.IsVisible(&mut visible).is_ok() && visible.as_bool() {
      if let Some(sender) = tx_outer.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(false);
      }
      return;
    }
    let core3 = match controller.CoreWebView2().and_then(|c| c.cast::<ICoreWebView2_3>()) {
      Ok(c) => c,
      Err(_) => {
        if let Some(sender) = tx_outer.lock().unwrap_or_else(|e| e.into_inner()).take() {
          let _ = sender.send(false);
        }
        return;
      }
    };
    let mut suspended = BOOL::default();
    if core3.IsSuspended(&mut suspended).is_ok() && suspended.as_bool() {
      if let Some(sender) = tx_outer.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(true);
      }
      return;
    }
    let tx_cb = std::sync::Arc::clone(&tx_outer);
    let handler = TrySuspendCompletedHandler::create(Box::new(move |err_code, is_ok| {
      if let Some(sender) = tx_cb.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(err_code.is_ok() && is_ok);
      }
      Ok(())
    }));
    if core3.TrySuspend(&handler).is_err() {
      if let Some(sender) = tx_outer.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = sender.send(false);
      }
    }
  });
  if scheduled.is_err() {
    return false;
  }
  tokio::time::timeout(std::time::Duration::from_millis(1500), rx)
    .await
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(false)
}

#[cfg(windows)]
pub fn resume_windows_webview(webview: &tauri::Webview) {
  let _ = webview.with_webview(|pwv| unsafe {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows::core::{Interface, BOOL};

    if let Ok(core) = pwv.controller().CoreWebView2() {
      if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
        let mut suspended = BOOL::default();
        if core3.IsSuspended(&mut suspended).is_ok() && suspended.as_bool() {
          let _ = core3.Resume();
        }
      }
    }
  });
}

#[cfg(mobile)]
pub use tauri_plugin_account_session as mobile;
