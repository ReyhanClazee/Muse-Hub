use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderId(String);

impl ProviderId {
  pub fn muse() -> Self {
    Self("muse".to_string())
  }

  pub fn as_str(&self) -> &str {
    &self.0
  }

  pub fn is_muse(&self) -> bool {
    self.0 == "muse"
  }

  pub fn parse(value: &str) -> Option<Self> {
    let clean = value.trim().to_ascii_lowercase();
    if clean == "muse" {
      Some(Self(clean))
    } else {
      None
    }
  }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
  pub id: ProviderId,
  pub name: String,
  pub short_name: String,
  pub enabled: bool,
  pub status_text: String,
  pub entry_url: String,
  pub homepage_url: String,
  pub callback_origins: Vec<String>,
  pub verified_methods: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderSpec {
  pub info: ProviderInfo,
  /// Host yang boleh dibuka WebView (navigasi login/SSO/embeds).
  pub allowed_hosts: Vec<String>,
  /// Host yang cookienya boleh dikirim ke protokol Muse. Sengaja jauh
  /// lebih sempit dari allowed_hosts: cookie facebook/instagram/
  /// whatsapp/youtube/apple tidak pernah ikut ke muse.ai.
  pub protocol_cookie_hosts: Vec<String>,
}

/// Selektor DOM situs Muse untuk jalur webview grup desktop.
/// Dulu hilang dari sumber (desktop tidak compile); selektor generik
/// textarea/contenteditable + aria-label, bukan provider lain.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteAdapterConfig {
  pub composer_selectors: Vec<String>,
  pub send_button_selectors: Vec<String>,
  pub stop_button_selectors: Vec<String>,
  pub new_chat_selectors: Vec<String>,
  pub message_list_selectors: Vec<String>,
  pub assistant_message_selectors: Vec<String>,
  pub transient_status_words: Vec<String>,
  pub chat_api_patterns: Vec<String>,
  pub thread_url_patterns: Vec<String>,
  pub prefer_enter_submit: bool,
  pub async_agent: bool,
}

pub fn muse_site_adapter() -> SiteAdapterConfig {
  let v = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
  SiteAdapterConfig {
    composer_selectors: v(&["textarea", "[contenteditable='true']", "[role='textbox']"]),
    send_button_selectors: v(&["button[aria-label*='Send' i]", "button[aria-label*='Kirim' i]", "button[type='submit']"]),
    stop_button_selectors: v(&["button[aria-label*='Stop' i]", "button[aria-label*='Berhenti' i]"]),
    new_chat_selectors: v(&["a[href='/']", "button[aria-label*='New chat' i]", "button[aria-label*='Obrolan baru' i]"]),
    message_list_selectors: v(&["main", "[role='log']"]),
    assistant_message_selectors: v(&["[data-message-author-role='assistant']", "article"]),
    transient_status_words: v(&["Thinking", "Preparing a reply", "Berpikir", "Menyiapkan balasan"]),
    chat_api_patterns: v(&["/api/"]),
    thread_url_patterns: Vec::new(),
    prefer_enter_submit: true,
    async_agent: false,
  }
}

impl ProviderSpec {
  pub fn cookie_hosts(&self) -> Vec<String> {
    self.protocol_cookie_hosts.clone()
  }
}

pub fn builtin_provider_specs() -> Vec<ProviderSpec> {
  vec![ProviderSpec {
    info: ProviderInfo {
      id: ProviderId::muse(),
      name: "Muse · Meta".to_string(),
      short_name: "Muse".to_string(),
      enabled: true,
      status_text: "已启用".to_string(),
      entry_url: "https://muse.ai/".to_string(),
      homepage_url: "https://muse.ai/".to_string(),
      callback_origins: vec![
        "https://muse.ai".to_string(),
        "https://www.muse.ai".to_string(),
      ],
      verified_methods: vec!["email".to_string(), "phone".to_string()],
    },
    allowed_hosts: [
      "muse.ai",
      "metaaivm.com",
      "hatch.ai",
      "meta.com",
      "meta.ai",
      "metaaiusercontent.com",
      "ecto1usercontent.com",
      "meta-agents-apps.workers.dev",
      "d2wd4rtwmj1kpu.cloudfront.net",
      "museai.com",
      "novnc.com",
      "livekit.cloud",
      "browserbase.com",
      "e2b.dev",
      "e2b.app",
      "daytona.io",
      "youtube.com",
      "youtube-nocookie.com",
      "facebook.com",
      "fbsbx.com",
      "fbcdn.net",
      "instagram.com",
      "cdninstagram.com",
      "fb.com",
      "oculus.com",
      "messenger.com",
      "whatsapp.com",
      "threads.net",
      "appleid.apple.com",
      "idmsa.apple.com",
    ]
    .iter()
    .map(ToString::to_string)
    .collect(),
    // muse.ai mencakup www.muse.ai lewat pencocokan subdomain.
    protocol_cookie_hosts: vec!["muse.ai".to_string()],
  }]
}

pub fn resolve_provider(id: &ProviderId) -> Option<ProviderSpec> {
  builtin_provider_specs().into_iter().find(|p| &p.info.id == id)
}

pub fn all_provider_infos() -> Vec<ProviderInfo> {
  builtin_provider_specs().into_iter().map(|p| p.info).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
  AllowBlank,
  AllowHttps,
  ExternalGoogleOAuth,
  Deny,
}

pub fn host_matches(host: &str, domain: &str) -> bool {
  let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
  let domain = domain.trim().trim_start_matches('.').trim_end_matches('.').to_ascii_lowercase();
  if host.is_empty() || domain.is_empty() {
    return false;
  }
  host == domain || host.ends_with(&format!(".{domain}"))
}

pub(crate) const EMBEDDED_WIDGET_HOSTS: &[&str] = &[
  "challenges.cloudflare.com",
  "hcaptcha.com",
  "recaptcha.net",
  "recaptcha.google.com",
  "gstatic.com",
  "fbsbx.com",
  "arkoselabs.com",
  "funcaptcha.com",
  "friendlycaptcha.com",
  "geetest.com",
  "captcha-delivery.com",
  "firebaseapp.com",
  "stripe.com",
  "stripecdn.com",
];

fn is_embedded_widget_url(url: &Url, host: &str) -> bool {
  if EMBEDDED_WIDGET_HOSTS.iter().any(|allowed| host_matches(host, allowed)) {
    return true;
  }
  (host.eq_ignore_ascii_case("www.google.com") || host.eq_ignore_ascii_case("google.com"))
    && url.path().starts_with("/recaptcha")
}

pub fn classify_top_level_url(spec: &ProviderSpec, url: &Url, allow_blank: bool) -> NavigationDecision {
  let raw = url.as_str();
  if raw == "about:srcdoc"
    || raw.starts_with("blob:https://")
    || raw.starts_with("blob:null/")
  {
    return NavigationDecision::AllowBlank;
  }
  if allow_blank && raw == "about:blank" {
    return NavigationDecision::AllowBlank;
  }
  if url.scheme() != "https" {
    return NavigationDecision::Deny;
  }
  let Some(host) = url.host_str() else {
    return NavigationDecision::Deny;
  };
  if host_matches(host, "accounts.google.com") {
    return NavigationDecision::ExternalGoogleOAuth;
  }
  if spec
    .allowed_hosts
    .iter()
    .any(|allowed| allowed == "*" || host_matches(host, allowed))
    || is_embedded_widget_url(url, host)
  {
    NavigationDecision::AllowHttps
  } else {
    NavigationDecision::Deny
  }
}

pub fn is_verified_callback_origin(spec: &ProviderSpec, url: &Url) -> bool {
  if url.scheme() != "https" {
    return false;
  }
  let origin = url.origin().ascii_serialization();
  spec
    .info
    .callback_origins
    .iter()
    .any(|allowed| allowed.eq_ignore_ascii_case(&origin))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn protocol_cookie_hosts_only_muse_navigation_stays_wide() {
    let spec = resolve_provider(&ProviderId::muse()).unwrap();
    assert_eq!(spec.cookie_hosts(), vec!["muse.ai".to_string()]);
    assert!(!host_matches("", ""));
    assert!(!host_matches("muse.ai", ""));
    assert!(host_matches("www.muse.ai.", "muse.ai"));
    for other in ["facebook.com", "instagram.com", "whatsapp.com", "youtube.com",
                  "appleid.apple.com", "meta.com", "meta.ai"] {
      assert!(!spec.cookie_hosts().iter().any(|h| host_matches(other, h)), "{other}");
      // Navigasi WebView tetap boleh membuka host login/SSO tersebut.
      assert!(spec.allowed_hosts.iter().any(|h| h == other), "{other}");
    }
  }
}
