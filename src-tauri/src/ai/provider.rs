//! Default provider settings and pure helpers derived from a `ProviderConfig`
//! (endpoint URL, whether an API key is needed, provider-specific request quirks).

use reqwest::Url;

use crate::domain::{AiError, ProviderConfig};

/// DeepSeek OpenAI-compatible base URL.
/// Verified 2026-12-19 on https://api-docs.deepseek.com/ ("base_url (OpenAI)").
pub const DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com";
/// DeepSeek fast chat model.
/// Verified 2026-12-19 on https://api-docs.deepseek.com/ (model `deepseek-flash`).
pub const DEEPSEEK_MODEL: &str = "deepseek-flash";
/// Host name used to recognise DeepSeek and apply its request quirks.
const DEEPSEEK_HOST: &str = "api.deepseek.com";

/// Local Ollama OpenAI-compatible endpoint (no API key).
pub const OLLAMA_BASE_URL: &str = "http://localhost:11434/v1";
/// Placeholder Ollama model: the user must have pulled it locally (`ollama pull llama3.2`).
pub const OLLAMA_DEFAULT_MODEL: &str = "llama3.2";

/// Path appended to the base URL for chat completions.
const CHAT_COMPLETIONS_PATH: &str = "chat/completions";

/// Host names that designate a provider running on this machine.
const LOCAL_HOSTS: [&str; 4] = ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"];

/// Whether a provider needs an API key before any request is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeyRequirement {
    /// Remote provider: a missing key fails fast with `AiError::MissingKey`.
    Required,
    /// Local provider (e.g. Ollama): the key is optional and sent only when present.
    Optional,
}

/// Provider-specific tweaks added to the chat request body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderQuirks {
    /// DeepSeek enables "thinking" by default, which delays the first visible token.
    pub disable_thinking: bool,
}

/// Default provider of v1: DeepSeek.
pub fn deepseek_provider_config() -> ProviderConfig {
    ProviderConfig {
        base_url: DEEPSEEK_BASE_URL.to_string(),
        model: DEEPSEEK_MODEL.to_string(),
    }
}

/// Alternative provider: local Ollama, no API key needed.
pub fn ollama_provider_config() -> ProviderConfig {
    ProviderConfig {
        base_url: OLLAMA_BASE_URL.to_string(),
        model: OLLAMA_DEFAULT_MODEL.to_string(),
    }
}

/// Builds `{base_url}/chat/completions`, tolerating trailing slashes and a base
/// URL that already ends with the endpoint path. Invalid URLs map to `ProviderUnavailable`.
pub fn chat_completions_url(base_url: &str) -> Result<String, AiError> {
    // Normalise the base so we never produce `//chat/completions`.
    let trimmed_base = base_url.trim().trim_end_matches('/');
    let endpoint = if trimmed_base.ends_with(CHAT_COMPLETIONS_PATH) {
        trimmed_base.to_string()
    } else {
        format!("{trimmed_base}/{CHAT_COMPLETIONS_PATH}")
    };
    // Only absolute http(s) URLs with a host are usable.
    match parse_http_url(&endpoint) {
        Some(_) => Ok(endpoint),
        None => Err(AiError::ProviderUnavailable),
    }
}

/// Local providers do not need a key; every other provider does.
pub fn api_key_requirement_for(config: &ProviderConfig) -> ApiKeyRequirement {
    match provider_host(&config.base_url) {
        Some(host) if is_local_host(&host) => ApiKeyRequirement::Optional,
        _ => ApiKeyRequirement::Required,
    }
}

/// Request tweaks for known providers (unknown providers get none, to stay OpenAI-compatible).
pub fn provider_quirks_for(config: &ProviderConfig) -> ProviderQuirks {
    let is_deepseek = provider_host(&config.base_url).is_some_and(|host| host == DEEPSEEK_HOST);
    ProviderQuirks {
        disable_thinking: is_deepseek,
    }
}

/// Lower-cased host of an http(s) base URL, `None` when the URL is unusable.
fn provider_host(base_url: &str) -> Option<String> {
    let url = parse_http_url(base_url.trim())?;
    url.host_str().map(str::to_ascii_lowercase)
}

/// Parses an absolute URL and keeps it only for http/https with a host.
fn parse_http_url(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    let has_web_scheme = matches!(url.scheme(), "http" | "https");
    (has_web_scheme && url.host_str().is_some()).then_some(url)
}

/// True for loopback / this-machine host names.
fn is_local_host(host: &str) -> bool {
    LOCAL_HOSTS.contains(&host)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shorthand to build a config with a given base URL.
    fn config_with_base(base_url: &str) -> ProviderConfig {
        ProviderConfig {
            base_url: base_url.to_string(),
            model: "m".to_string(),
        }
    }

    #[test]
    fn deepseek_defaults_use_verified_constants() {
        let config = deepseek_provider_config();
        assert_eq!(config.base_url, "https://api.deepseek.com");
        assert_eq!(config.model, "deepseek-flash");
    }

    #[test]
    fn ollama_defaults_point_to_local_v1_endpoint() {
        let config = ollama_provider_config();
        assert_eq!(config.base_url, "http://localhost:11434/v1");
        assert!(!config.model.is_empty());
    }

    #[test]
    fn chat_url_appends_endpoint_path() {
        assert_eq!(
            chat_completions_url("https://api.deepseek.com"),
            Ok("https://api.deepseek.com/chat/completions".to_string())
        );
        assert_eq!(
            chat_completions_url("http://localhost:11434/v1"),
            Ok("http://localhost:11434/v1/chat/completions".to_string())
        );
    }

    #[test]
    fn chat_url_tolerates_trailing_slashes_and_spaces() {
        assert_eq!(
            chat_completions_url("  https://api.deepseek.com///  "),
            Ok("https://api.deepseek.com/chat/completions".to_string())
        );
    }

    #[test]
    fn chat_url_does_not_duplicate_endpoint_path() {
        assert_eq!(
            chat_completions_url("https://example.com/v1/chat/completions/"),
            Ok("https://example.com/v1/chat/completions".to_string())
        );
    }

    #[test]
    fn chat_url_rejects_unusable_base_urls() {
        for bad in ["", "   ", "api.deepseek.com", "ftp://example.com", "not a url", "file:///tmp"] {
            assert_eq!(chat_completions_url(bad), Err(AiError::ProviderUnavailable), "{bad:?}");
        }
    }

    #[test]
    fn remote_providers_require_a_key() {
        for base in ["https://api.deepseek.com", "https://api.openai.com/v1", "garbage"] {
            assert_eq!(api_key_requirement_for(&config_with_base(base)), ApiKeyRequirement::Required, "{base}");
        }
    }

    #[test]
    fn local_providers_do_not_require_a_key() {
        for base in [
            "http://localhost:11434/v1",
            "http://LOCALHOST:11434/v1",
            "http://127.0.0.1:11434/v1",
            "http://[::1]:11434/v1",
            "http://0.0.0.0:8080",
        ] {
            assert_eq!(api_key_requirement_for(&config_with_base(base)), ApiKeyRequirement::Optional, "{base}");
        }
    }

    #[test]
    fn lookalike_hosts_are_not_treated_as_local() {
        let config = config_with_base("https://localhost.evil.example/v1");
        assert_eq!(api_key_requirement_for(&config), ApiKeyRequirement::Required);
    }

    #[test]
    fn deepseek_gets_thinking_disabled() {
        let quirks = provider_quirks_for(&deepseek_provider_config());
        assert!(quirks.disable_thinking);
    }

    #[test]
    fn other_providers_get_no_quirks() {
        assert_eq!(provider_quirks_for(&ollama_provider_config()), ProviderQuirks::default());
        let openai = config_with_base("https://api.openai.com/v1");
        assert_eq!(provider_quirks_for(&openai), ProviderQuirks::default());
        let lookalike = config_with_base("https://api.deepseek.com.evil.example");
        assert_eq!(provider_quirks_for(&lookalike), ProviderQuirks::default());
    }
}
