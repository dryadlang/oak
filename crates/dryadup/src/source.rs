//! Where releases come from.

use std::io::Read;
use std::time::Duration;

use crate::release::{parse_releases, Release};
use crate::{Component, Error};

/// The GitHub API. Another server that answers the same questions (the
/// releases of a repository, and the files they list) can stand in for it by
/// setting `DRYADUP_API`, so moving off GitHub changes a variable, not Oak.
pub const DEFAULT_API: &str = "https://api.github.com";

/// Something that knows which releases exist and can fetch their files.
pub trait Source {
    /// The releases of `component`, newest first.
    fn releases(&self, component: Component) -> Result<Vec<Release>, Error>;

    /// Downloads `url`, calling `progress` with the bytes received so far.
    /// Fails if the file is larger than `limit`.
    fn download(
        &self,
        url: &str,
        limit: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, Error>;
}

/// Releases published on GitHub, or on anything that speaks its API.
pub struct GitHub {
    api: String,
    agent: ureq::Agent,
}

impl GitHub {
    /// A source that asks `api` (no trailing slash needed).
    pub fn new(api: impl Into<String>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent(concat!("dryadup/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self {
            api: api.into().trim_end_matches('/').to_owned(),
            agent,
        }
    }

    /// The source `DRYADUP_API` names, else GitHub.
    pub fn from_env() -> Self {
        let api = std::env::var("DRYADUP_API")
            .ok()
            .filter(|api| !api.is_empty());
        Self::new(api.unwrap_or_else(|| DEFAULT_API.to_owned()))
    }

    /// Files are fetched over https, or over http only from a server reached
    /// over http in the first place (a local mirror, a test).
    fn allowed(&self, url: &str) -> bool {
        url.starts_with("https://")
            || (self.api.starts_with("http://") && url.starts_with("http://"))
    }
}

fn network(what: impl Into<String>, error: impl std::fmt::Display) -> Error {
    Error::Network {
        what: what.into(),
        reason: error.to_string(),
    }
}

impl Source for GitHub {
    fn releases(&self, component: Component) -> Result<Vec<Release>, Error> {
        let url = format!(
            "{}/repos/{}/releases?per_page=100",
            self.api,
            component.spec().repository
        );
        let what = format!("cannot list the releases of {component}");
        let mut response = self
            .agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| network(&what, e))?;
        let body = response
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_to_string()
            .map_err(|e| network(&what, e))?;
        parse_releases(&body).map_err(|error| Error::BadReleaseList {
            component,
            reason: error.to_string(),
        })
    }

    fn download(
        &self,
        url: &str,
        limit: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, Error> {
        let what = format!("cannot download {url}");
        if !self.allowed(url) {
            return Err(network(what, "only https downloads are accepted"));
        }
        let response = self.agent.get(url).call().map_err(|e| network(&what, e))?;
        let mut reader = response.into_body().into_reader().take(limit + 1);
        let mut data = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            let read = reader.read(&mut chunk).map_err(|e| network(&what, e))?;
            if read == 0 {
                break;
            }
            data.extend_from_slice(&chunk[..read]);
            progress(data.len() as u64);
            if data.len() as u64 > limit {
                return Err(network(what, format!("larger than {limit} bytes")));
            }
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_only_accepted_from_a_server_reached_over_http() {
        let github = GitHub::new("https://api.github.com/");
        assert!(github.allowed("https://github.com/x"));
        assert!(!github.allowed("http://github.com/x"));
        assert!(!github.allowed("file:///etc/passwd"));
        assert!(!github.allowed("ftp://x"));
        let local = GitHub::new("http://127.0.0.1:1234");
        assert!(local.allowed("http://127.0.0.1:1234/a"));
        assert!(local.allowed("https://x/y"));
        assert!(!local.allowed("file:///x"));
    }

    #[test]
    fn the_api_has_no_trailing_slash() {
        assert_eq!(GitHub::new("https://x.test///").api, "https://x.test");
    }

    #[test]
    fn a_refused_url_fails_before_any_request() {
        let github = GitHub::new(DEFAULT_API);
        let error = github
            .download("http://example.test/a", 10, &mut |_| {})
            .unwrap_err();
        assert!(error.to_string().contains("only https"), "{error}");
    }
}
