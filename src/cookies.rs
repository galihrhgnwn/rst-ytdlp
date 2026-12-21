//! Netscape cookie file support.
//!
//! YouTube gates some videos behind login or consent cookies. This module
//! parses a Netscape-format cookie file (the format exported by browser
//! extensions and curl's -c flag) and builds a reqwest cookie jar that the
//! API client carries on every request.

use anyhow::{anyhow, bail, Context, Result};
use reqwest::cookie::Jar;

/// A single cookie parsed from a Netscape cookie file.
#[derive(Debug, Clone)]
pub struct Cookie {
    /// Host or domain the cookie belongs to.
    domain: String,
    /// URL path the cookie applies to.
    path: String,
    /// Only send the cookie over HTTPS.
    secure: bool,
    /// Expiration as a Unix timestamp; zero means a session cookie.
    expires: i64,
    /// Cookie name.
    name: String,
    /// Cookie value.
    value: String,
}

impl Cookie {
    /// True when the cookie has already expired and should be dropped.
    fn is_expired(&self) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        self.expires > 0 && self.expires < now
    }

    /// Render the cookie as a Set-Cookie style string for reqwest.
    ///
    /// Expiration is omitted because expired cookies are filtered before
    /// the jar is built, and a missing expiration is exactly what a
    /// session cookie needs.
    fn to_cookie_str(&self) -> String {
        let mut s = format!(
            "{}={}; Domain={}; Path={}",
            self.name, self.value, self.domain, self.path
        );
        if self.secure {
            s.push_str("; Secure");
        }
        s
    }
}

/// Parse Netscape cookie file text into a list of cookies.
///
/// Comment lines start with '#'. The special `#HttpOnly_` prefix marks a
/// cookie that browsers treat as HttpOnly; the prefix is stripped and the
/// rest of the line is parsed normally, because HttpOnly only restricts
/// browser scripts and has no effect on outgoing HTTP requests. Lines with
/// too few fields are rejected so a truncated export fails loudly.
pub fn parse_netscape(content: &str) -> Result<Vec<Cookie>> {
    let mut cookies = Vec::new();
    for (idx, raw) in content.lines().enumerate() {
        let line_no = idx + 1;
        let mut line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            line = rest;
        } else if line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').map(str::trim).collect();
        let fields = if fields.len() >= 7 {
            fields
        } else {
            line.split_whitespace().collect()
        };
        if fields.len() < 7 {
            bail!(
                "cookie file line {line_no} has {} fields; expected 7",
                fields.len()
            );
        }
        cookies.push(Cookie {
            domain: fields[0].to_string(),
            path: fields[2].to_string(),
            secure: fields[3].eq_ignore_ascii_case("true"),
            expires: fields[4].parse().map_err(|_| {
                anyhow!("cookie file line {line_no} has a bad expiration timestamp")
            })?,
            name: fields[5].to_string(),
            value: fields[6].to_string(),
        });
    }
    Ok(cookies)
}

/// Read a Netscape cookie file and build a reqwest cookie jar from it.
///
/// Expired cookies are skipped. Each cookie is registered against its own
/// domain so host matching follows the file's intent.
pub fn load_cookies_file(path: &std::path::Path) -> Result<Jar> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read cookie file {}", path.display()))?;
    let parsed = parse_netscape(&text)?;
    let jar = Jar::default();
    for cookie in parsed {
        if cookie.is_expired() {
            continue;
        }
        let domain = cookie.domain.trim_start_matches('.');
        let url = reqwest::Url::parse(&format!("https://{domain}/"))
            .with_context(|| format!("invalid cookie domain: {domain}"))?;
        jar.add_cookie_str(&cookie.to_cookie_str(), &url);
    }
    Ok(jar)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Netscape HTTP Cookie File\n# This is a generated file. Do not edit.\n\n.youtube.com\tTRUE\t/\tFALSE\t0\tCONSENT\tYES+cb\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t4102444800\tSID\tabc123\n.youtube.com\tTRUE\t/\tFALSE\t1\tEXPIRED\tgone\n";

    #[test]
    fn parses_sample_file() {
        let cookies = parse_netscape(SAMPLE).unwrap();
        assert_eq!(cookies.len(), 3);
        assert_eq!(cookies[0].name, "CONSENT");
        assert!(!cookies[0].secure);
        assert_eq!(cookies[1].name, "SID");
        assert!(cookies[1].secure);
        assert!(!cookies[1].is_expired());
        assert!(cookies[2].is_expired());
    }

    #[test]
    fn ignores_blank_and_comment_lines() {
        let cookies = parse_netscape("# hello\n\n#x\n").unwrap();
        assert!(cookies.is_empty());
    }

    #[test]
    fn rejects_short_lines() {
        assert!(parse_netscape(".youtube.com\tTRUE\t/").is_err());
    }

    #[test]
    fn cookie_string_round_trips_fields() {
        let c = Cookie {
            domain: ".youtube.com".to_string(),
            path: "/".to_string(),
            secure: true,
            expires: 0,
            name: "SID".to_string(),
            value: "abc".to_string(),
        };
        let s = c.to_cookie_str();
        assert!(s.contains("SID=abc"));
        assert!(s.contains("Domain=.youtube.com"));
        assert!(s.contains("Path=/"));
        assert!(s.contains("Secure"));
    }

    #[test]
    fn loads_cookie_file_into_jar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cookies.txt");
        std::fs::write(&path, SAMPLE).unwrap();
        let jar = load_cookies_file(&path).unwrap();
        // The jar is opaque to us; the expired cookie must not cause a
        // failure, and an empty file must still load cleanly.
        let _ = jar;
        let empty = dir.path().join("empty.txt");
        std::fs::write(&empty, "# nothing").unwrap();
        let jar = load_cookies_file(&empty).unwrap();
        let _ = jar;
    }
}
