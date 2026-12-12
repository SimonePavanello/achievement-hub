//! The outbound HTTP client shared by provider adapters.

use std::time::Duration;

/// User agent of outbound requests, as provider terms usually ask: who is calling, and where to
/// find out more.
pub const USER_AGENT: &str = concat!(
    "AchievementHub/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/SimonePavanello/achievement-hub)"
);

/// A client for provider APIs: HTTPS only, no redirects, bounded connect and request times.
pub fn provider_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn refuses_plain_http() {
        let client = provider_client().unwrap();
        let error = client.get("http://127.0.0.1:9/").send().await.unwrap_err();
        assert!(!error.is_connect(), "rejected before connecting: {error}");
    }
}
