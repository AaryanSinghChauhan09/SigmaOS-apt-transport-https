//! APT acquisition-method model — scheme→method selection, `Acquire::`
//! configuration, proxy resolution, and index-path layout.
//!
//! Mirrors how real apt picks a transport method per URI scheme and how
//! `apt.conf` `Acquire::<method>::*` options tune it. Mechanism only —
//! no network I/O.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

/// APT transport methods apt can select for a URI scheme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `http://` — plain HTTP.
    Http,
    /// `https://` — HTTP over TLS (this component).
    Https,
    /// `ftp://` — FTP.
    Ftp,
    /// `file://` — local filesystem.
    File,
    /// `copy://` — local copy (no URI semantics).
    Copy,
    /// `ssh://` / `rsh://` / `rsh` — remote shell methods.
    Ssh,
    /// `mirror+file://` — mirror method over file.
    MirrorFile,
    /// `tor+http(s)://` — Tor-hidden-service methods.
    Tor,
}

impl Method {
    /// Select the method for a URI scheme, honoring apt's `mirror+`/`tor+`
    /// prefixes. Returns `None` for unknown schemes.
    pub fn for_scheme(scheme: &str) -> Option<Self> {
        match scheme.to_ascii_lowercase().as_str() {
            "http" => Some(Self::Http),
            "https" => Some(Self::Https),
            "ftp" => Some(Self::Ftp),
            "file" => Some(Self::File),
            "copy" => Some(Self::Copy),
            "ssh" | "rsh" | "rsh+ssh" => Some(Self::Ssh),
            "mirror+file" => Some(Self::MirrorFile),
            "tor+http" | "tor+https" => Some(Self::Tor),
            _ => None,
        }
    }
    /// Extract the scheme portion of a URI (`foo://...` → `foo`).
    pub fn scheme_of(uri: &str) -> Option<&str> {
        uri.split("://").next().filter(|s| *s != uri)
    }
    /// Method for a full URI.
    pub fn for_uri(uri: &str) -> Option<Self> {
        Self::scheme_of(uri).and_then(Self::for_scheme)
    }
    /// Whether this method requires TLS.
    pub fn requires_tls(&self) -> bool {
        matches!(self, Self::Https)
    }
    /// Default port for the method's scheme.
    pub fn default_port(&self) -> Option<u16> {
        match self {
            Self::Http | Self::Tor => Some(80),
            Self::Https => Some(443),
            Self::Ftp => Some(21),
            _ => None,
        }
    }
}

/// Proxy configuration resolved from environment (`https_proxy`,
/// `http_proxy`, `all_proxy`, `no_proxy`), modeled after libcurl/apt
/// behavior.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyConfig {
    /// `http://` or `socks5://` proxy URL for HTTP(S) fetches.
    pub proxy_url: Option<String>,
    /// `no_proxy` host suffixes that bypass the proxy.
    pub no_proxy: Vec<String>,
}

impl ProxyConfig {
    /// Read proxy settings from an environment map (injectable for tests).
    pub fn from_env<'a, I>(env: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let map: BTreeMap<&str, &str> = env.into_iter().collect();
        let get = |k: &str| -> Option<String> {
            map.iter()
                .find(|(ek, _)| ek.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.to_string())
        };
        let proxy_url = get("https_proxy")
            .or_else(|| get("HTTPS_PROXY"))
            .or_else(|| get("http_proxy"))
            .or_else(|| get("HTTP_PROXY"))
            .or_else(|| get("all_proxy"))
            .or_else(|| get("ALL_PROXY"));
        let no_proxy = get("no_proxy")
            .or_else(|| get("NO_PROXY"))
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            proxy_url,
            no_proxy,
        }
    }

    /// Whether `host` bypasses the proxy per `no_proxy` rules
    /// (suffix match on domain or exact IP match).
    pub fn bypasses(&self, host: &str) -> bool {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        self.no_proxy.iter().any(|np| {
            let np = np.trim().trim_start_matches('.');
            if np == "*" {
                return true;
            }
            host == np || host.ends_with(&format!(".{np}"))
        })
    }

    /// Effective proxy for `host`: `None` when bypassed or unset.
    pub fn for_host(&self, host: &str) -> Option<&str> {
        match &self.proxy_url {
            Some(u) if !self.bypasses(host) => Some(u),
            _ => None,
        }
    }
}

/// `Acquire::<method>::*` configuration keys apt understands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AcquireOptions {
    /// `CaInfo` — PEM CA bundle path.
    pub ca_info: Option<String>,
    /// `Certificate` — client certificate path.
    pub certificate: Option<String>,
    /// `Verify-Peer` — verify the server certificate (default true).
    pub verify_peer: Option<bool>,
    /// `Verify-Host` — verify the hostname (default true).
    pub verify_host: Option<bool>,
    /// `Timeout` — connection timeout in seconds.
    pub timeout: Option<u32>,
    /// `Retries` — number of retries.
    pub retries: Option<u32>,
    /// `Pipeline-Depth` — HTTP pipelining depth.
    pub pipeline_depth: Option<u32>,
    /// `AllowInsecure` — permit http→https downgrade-ish fetches? (apt
    /// allows this only for allow-insecure hosts.)
    pub allow_insecure: bool,
    /// Unrecognized keys preserved.
    pub extra: BTreeMap<String, String>,
}

impl AcquireOptions {
    /// Parse `Acquire::https::*`-style config entries. Keys may be given
    /// with or without the `Acquire::<method>::` prefix.
    pub fn parse_entries<'a, I>(entries: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let mut o = AcquireOptions::default();
        for (k, v) in entries {
            let key = k
                .trim()
                .trim_start_matches("Acquire::")
                .trim_start_matches("Acquire::https::")
                .trim_start_matches("https::");
            match key {
                "CaInfo" | "ca-info" => o.ca_info = Some(v.to_string()),
                "Certificate" | "certificate" => o.certificate = Some(v.to_string()),
                "Verify-Peer" | "verify-peer" => o.verify_peer = parse_boolish(v),
                "Verify-Host" | "verify-host" => o.verify_host = parse_boolish(v),
                "Timeout" | "timeout" => o.timeout = v.parse().ok(),
                "Retries" | "retries" => o.retries = v.parse().ok(),
                "Pipeline-Depth" | "pipeline-depth" => o.pipeline_depth = v.parse().ok(),
                "AllowInsecure" | "allow-insecure" => o.allow_insecure = truthy(v),
                other => {
                    o.extra.insert(other.to_string(), v.to_string());
                }
            }
        }
        o
    }

    /// Whether peer verification is effectively on (default true).
    pub fn peer_verification(&self) -> bool {
        self.verify_peer.unwrap_or(true)
    }
    /// Whether hostname verification is effectively on (default true).
    pub fn host_verification(&self) -> bool {
        self.verify_host.unwrap_or(true)
    }
}

fn truthy(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "true" | "yes" | "on" | "1"
    )
}

fn parse_boolish(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Index paths apt requests from a `deb`/`deb-src` source line, relative
/// to the source URI. Mirrors `/var/lib/apt/lists` layout:
/// `dists/<suite>/InRelease`, `dists/<suite>/<component>/binary-<arch>/Packages.<ext>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    /// Source URI (already validated as https by caller if required).
    pub uri: String,
    /// Suite/codename, e.g. `stable`, `trixie`, `stable-updates`.
    pub suite: String,
    /// Components, e.g. `main`, `contrib`, `non-free-firmware`.
    pub components: Vec<String>,
    /// Whether this is a `deb-src` line.
    pub source: bool,
    /// Architectures for binary indices (`binary-amd64` etc.).
    pub archs: Vec<String>,
    /// Whether `[trusted=yes]` was set on the source line.
    pub trusted: bool,
}

impl SourceSpec {
    /// Parse a `deb`/`deb-src` line body (after comment stripping).
    /// Format: `deb [opts] <uri> <suite> [components...]`.
    pub fn parse_deb_line(line: &str) -> Result<Self, String> {
        let mut toks = line.split_whitespace().peekable();
        let kind = toks.next().ok_or("empty deb line")?;
        let source = match kind {
            "deb" => false,
            "deb-src" => true,
            other => return Err(format!("expected 'deb' or 'deb-src', got {other:?}")),
        };
        let mut trusted = false;
        // Optional [options] block.
        if toks.peek().map(|t| t.starts_with('[')).unwrap_or(false) {
            let opts = toks.next().unwrap();
            trusted = opts
                .trim_start_matches('[')
                .trim_end_matches(']')
                .split(',')
                .any(|o| {
                    let mut it = o.split('=');
                    it.next() == Some("trusted") && it.next() == Some("yes")
                });
        }
        let uri = toks.next().ok_or("deb line missing URI")?.to_string();
        let suite = toks.next().ok_or("deb line missing suite")?.to_string();
        let components: Vec<String> = toks.map(|t| t.to_string()).collect();
        Ok(Self {
            uri,
            suite,
            components,
            source,
            archs: vec!["amd64".to_string()],
            trusted,
        })
    }

    /// Paths apt fetches for this source (relative to `uri`).
    pub fn index_paths(&self) -> Vec<String> {
        let mut v = vec![format!("dists/{}/InRelease", self.suite)];
        if self.source {
            for c in &self.components {
                v.push(format!("dists/{}/{}/source/Sources", self.suite, c));
            }
        } else {
            for arch in &self.archs {
                for c in &self.components {
                    v.push(format!(
                        "dists/{}/{}/binary-{}/Packages",
                        self.suite, c, arch
                    ));
                    v.push(format!(
                        "dists/{}/{}/binary-{}/Packages.gz",
                        self.suite, c, arch
                    ));
                    v.push(format!(
                        "dists/{}/{}/binary-{}/Packages.xz",
                        self.suite, c, arch
                    ));
                    v.push(format!(
                        "dists/{}/{}/binary-{}/Packages.bz2",
                        self.suite, c, arch
                    ));
                    v.push(format!(
                        "dists/{}/{}/binary-{}/Packages.lz4",
                        self.suite, c, arch
                    ));
                }
            }
        }
        v
    }

    /// Absolute URLs for index paths (uri assumed to end without slash
    /// handling — joined with single `/`).
    pub fn index_urls(&self) -> Vec<String> {
        let base = self.uri.trim_end_matches('/');
        self.index_paths()
            .iter()
            .map(|p| format!("{base}/{p}"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_selection() {
        assert_eq!(Method::for_uri("https://x/y"), Some(Method::Https));
        assert_eq!(Method::for_uri("http://x/y"), Some(Method::Http));
        assert_eq!(Method::for_uri("ftp://x/y"), Some(Method::Ftp));
        assert_eq!(Method::for_uri("file:///srv/repo"), Some(Method::File));
        assert_eq!(
            Method::for_uri("mirror+file:///x"),
            Some(Method::MirrorFile)
        );
        assert_eq!(Method::for_uri("tor+https://x.onion/y"), Some(Method::Tor));
        assert_eq!(Method::for_uri("gopher://x"), None);
    }

    #[test]
    fn proxy_env_resolution() {
        let env = [
            ("https_proxy", "http://proxy.local:3128"),
            ("no_proxy", "localhost, .internal"),
        ];
        let p = ProxyConfig::from_env(env);
        assert_eq!(p.proxy_url.as_deref(), Some("http://proxy.local:3128"));
        assert!(p.bypasses("localhost"));
        assert!(p.bypasses("host.internal"));
        assert!(!p.bypasses("deb.debian.org"));
        assert_eq!(
            p.for_host("deb.debian.org"),
            Some("http://proxy.local:3128")
        );
        assert_eq!(p.for_host("localhost"), None);
    }

    #[test]
    fn proxy_https_precedence() {
        let env = [("http_proxy", "http://h:1"), ("https_proxy", "http://s:2")];
        let p = ProxyConfig::from_env(env);
        assert_eq!(p.proxy_url.as_deref(), Some("http://s:2"));
    }

    #[test]
    fn acquire_options_parse() {
        let o = AcquireOptions::parse_entries([
            ("Acquire::https::CaInfo", "/etc/ssl/custom.pem"),
            ("Acquire::https::Verify-Peer", "false"),
            ("Acquire::https::Timeout", "30"),
            ("Acquire::https::UnknownKey", "x"),
        ]);
        assert_eq!(o.ca_info.as_deref(), Some("/etc/ssl/custom.pem"));
        assert_eq!(o.verify_peer, Some(false));
        assert_eq!(o.timeout, Some(30));
        assert!(!o.peer_verification());
        assert!(o.host_verification());
        assert!(o.extra.contains_key("UnknownKey"));
    }

    #[test]
    fn deb_line_parse() {
        let s = SourceSpec::parse_deb_line(
            "deb [trusted=yes] https://deb.debian.org/debian stable main contrib non-free-firmware",
        )
        .unwrap();
        assert!(s.trusted);
        assert_eq!(s.suite, "stable");
        assert_eq!(s.components, vec!["main", "contrib", "non-free-firmware"]);
        assert!(!s.source);
        let src = SourceSpec::parse_deb_line("deb-src https://x/d suite main").unwrap();
        assert!(src.source);
    }

    #[test]
    fn index_paths_layout() {
        let s = SourceSpec::parse_deb_line("deb https://deb.debian.org/debian trixie main contrib")
            .unwrap();
        let urls = s.index_urls();
        assert!(urls[0].ends_with("/dists/trixie/InRelease"));
        assert!(urls.iter().any(|u| u.contains("binary-amd64/Packages.xz")));
        assert!(urls
            .iter()
            .any(|u| u.contains("contrib/binary-amd64/Packages")));
    }

    #[test]
    fn deb_src_paths() {
        let s = SourceSpec::parse_deb_line("deb-src https://x/d sid main").unwrap();
        let paths = s.index_paths();
        assert!(paths.iter().any(|p| p.contains("source/Sources")));
        assert!(!paths.iter().any(|p| p.contains("binary-")));
    }
}
