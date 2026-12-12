//! Steam account linking with OpenID 2.0.
//!
//! The browser goes to Steam, the user signs in there (AchievementHub never sees the password),
//! and Steam sends the browser back with a signed assertion naming the account. The assertion is
//! accepted only if it answers our own request (same return URL and state), names a Steam
//! account, signs every field we rely on, and Steam itself confirms it with
//! `openid.mode=check_authentication`.

use std::collections::{BTreeMap, HashSet};

use ah_provider_sdk::ProviderError;
use ah_provider_sdk::model::LinkRequest;
use url::Url;

use crate::api::send;

/// Steam's OpenID 2.0 provider endpoint.
pub const STEAM_OPENID_ENDPOINT: &str = "https://steamcommunity.com/openid/login";

const OPENID_NS: &str = "http://specs.openid.net/auth/2.0";
const IDENTIFIER_SELECT: &str = "http://specs.openid.net/auth/2.0/identifier_select";
const CLAIMED_ID_PREFIX: &str = "https://steamcommunity.com/openid/id/";
/// Fields that must be covered by the signature, or an attacker could change them.
const REQUIRED_SIGNED: [&str; 6] = [
    "op_endpoint",
    "claimed_id",
    "identity",
    "return_to",
    "response_nonce",
    "assoc_handle",
];

fn rejected(reason: &str) -> ProviderError {
    tracing::warn!(reason, "Steam OpenID assertion rejected");
    ProviderError::Unauthorized
}

fn malformed(reason: &str) -> ProviderError {
    ProviderError::InvalidResponse {
        reason: format!("the Steam sign-in response is malformed: {reason}"),
    }
}

/// Where Steam sends the browser back: the callback URL with the request's state.
fn return_to(request: &LinkRequest) -> Url {
    let mut url = request.callback_url.clone();
    url.query_pairs_mut().append_pair("state", &request.state);
    url
}

/// The SteamID64 in a claimed identifier, such as `https://steamcommunity.com/openid/id/7656…`.
fn steam_id(claimed_id: &str) -> Option<&str> {
    let id = claimed_id.strip_prefix(CLAIMED_ID_PREFIX)?;
    (id.len() == 17 && id.starts_with("7656119") && id.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(id)
}

pub(crate) struct OpenId {
    endpoint: Url,
}

impl OpenId {
    pub(crate) fn new(endpoint: Url) -> Self {
        Self { endpoint }
    }

    /// The Steam sign-in page for this linking request.
    pub(crate) fn authorization_url(&self, request: &LinkRequest) -> Result<Url, ProviderError> {
        let callback = &request.callback_url;
        if !matches!(callback.scheme(), "http" | "https") || callback.host().is_none() {
            return Err(ProviderError::NotConfigured(
                "the linking callback URL must be an absolute http(s) URL".into(),
            ));
        }
        if request.state.is_empty() {
            return Err(ProviderError::NotConfigured(
                "a linking request needs a state value".into(),
            ));
        }
        let realm = format!("{}/", callback.origin().ascii_serialization());
        let mut url = self.endpoint.clone();
        url.query_pairs_mut()
            .append_pair("openid.ns", OPENID_NS)
            .append_pair("openid.mode", "checkid_setup")
            .append_pair("openid.return_to", return_to(request).as_str())
            .append_pair("openid.realm", &realm)
            .append_pair("openid.identity", IDENTIFIER_SELECT)
            .append_pair("openid.claimed_id", IDENTIFIER_SELECT);
        Ok(url)
    }

    /// Verifies Steam's answer to `request` and returns the SteamID64 it proves.
    pub(crate) async fn verify(
        &self,
        http: &reqwest::Client,
        request: &LinkRequest,
        query: &[(String, String)],
    ) -> Result<String, ProviderError> {
        let mut params = BTreeMap::new();
        for (key, value) in query {
            if params.insert(key.as_str(), value.as_str()).is_some() {
                return Err(malformed("a parameter appears twice"));
            }
        }
        let param = |key: &str| params.get(key).copied();

        match param("openid.mode") {
            Some("id_res") => {}
            Some("cancel") => return Err(rejected("the user cancelled the Steam sign-in")),
            _ => return Err(malformed("not a positive assertion")),
        }
        if param("openid.ns") != Some(OPENID_NS) {
            return Err(malformed("unexpected OpenID namespace"));
        }
        if param("openid.op_endpoint") != Some(self.endpoint.as_str()) {
            return Err(rejected("the assertion comes from another OpenID provider"));
        }

        // The assertion must answer this request: same return URL, same state.
        let expected = return_to(request);
        let returned = param("openid.return_to")
            .and_then(|value| Url::parse(value).ok())
            .ok_or_else(|| malformed("missing return URL"))?;
        if returned != expected {
            return Err(rejected("the assertion was made for another return URL"));
        }
        if param("state") != Some(request.state.as_str()) {
            return Err(rejected("the state does not match the linking request"));
        }

        let claimed_id =
            param("openid.claimed_id").ok_or_else(|| malformed("missing claimed ID"))?;
        if param("openid.identity") != Some(claimed_id) {
            return Err(rejected("the identity differs from the claimed ID"));
        }
        let steam_id = steam_id(claimed_id)
            .ok_or_else(|| rejected("the claimed ID is not a Steam account"))?;

        let signed: HashSet<&str> = param("openid.signed")
            .ok_or_else(|| malformed("missing signed field list"))?
            .split(',')
            .collect();
        if REQUIRED_SIGNED.iter().any(|field| !signed.contains(field)) {
            return Err(rejected(
                "the signature does not cover every required field",
            ));
        }
        if param("openid.sig").is_none_or(str::is_empty) {
            return Err(malformed("missing signature"));
        }

        // Steam checks the signature and the nonce (a replayed assertion is refused).
        let mut form: Vec<(&str, &str)> = params
            .iter()
            .filter(|(key, _)| key.starts_with("openid.") && **key != "openid.mode")
            .map(|(key, value)| (*key, *value))
            .collect();
        form.push(("openid.mode", "check_authentication"));
        let body = send(http.post(self.endpoint.clone()).form(&form))
            .await?
            .map_err(|failure| {
                if failure.status.is_server_error() || failure.status.as_u16() == 429 {
                    ProviderError::Unavailable {
                        reason: format!(
                            "Steam sign-in answered with HTTP {}",
                            failure.status.as_u16()
                        ),
                    }
                } else {
                    malformed("Steam refused the verification request")
                }
            })?;
        let valid = String::from_utf8_lossy(&body)
            .lines()
            .any(|line| line.trim() == "is_valid:true");
        if !valid {
            return Err(rejected("Steam did not confirm the assertion"));
        }
        Ok(steam_id.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> LinkRequest {
        LinkRequest {
            callback_url: Url::parse("https://hub.example.org/accounts/link/steam/callback")
                .unwrap(),
            state: "abc123".into(),
        }
    }

    #[test]
    fn builds_the_steam_sign_in_url() {
        let openid = OpenId::new(Url::parse(STEAM_OPENID_ENDPOINT).unwrap());
        let url = openid.authorization_url(&request()).unwrap();
        let params: BTreeMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(url.host_str(), Some("steamcommunity.com"));
        assert_eq!(params["openid.mode"], "checkid_setup");
        assert_eq!(
            params["openid.return_to"],
            "https://hub.example.org/accounts/link/steam/callback?state=abc123"
        );
        assert_eq!(params["openid.realm"], "https://hub.example.org/");
        assert_eq!(params["openid.claimed_id"], IDENTIFIER_SELECT);
    }

    #[test]
    fn accepts_only_steam_claimed_ids() {
        assert_eq!(
            steam_id("https://steamcommunity.com/openid/id/76561198000000042"),
            Some("76561198000000042")
        );
        assert_eq!(steam_id("https://steamcommunity.com/openid/id/123"), None);
        assert_eq!(
            steam_id("https://evil.example/openid/id/76561198000000042"),
            None
        );
        assert_eq!(
            steam_id("https://steamcommunity.com/openid/id/7656119800000004x"),
            None
        );
    }

    #[test]
    fn refuses_requests_without_state_or_absolute_callback() {
        let openid = OpenId::new(Url::parse(STEAM_OPENID_ENDPOINT).unwrap());
        let mut without_state = request();
        without_state.state.clear();
        assert!(openid.authorization_url(&without_state).is_err());
    }
}
