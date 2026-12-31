//! Talking to uppybase.

use std::fmt;
use std::fs;
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use ureq::http::{Response, Uri};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, Timeout};

use crate::args::Connection;
use crate::console;
use crate::failure::{CONFLICT, ERROR, Failure, UNREACHABLE};

const URL: &str = "UPPYBASE_URL";
pub const KEY: &str = "UPPYBASE_API_KEY";
const LARGEST_ANSWER: u64 = 64 * 1024 * 1024;

pub struct Server {
    agent: Agent,
    base: String,
    key: Option<String>,
}

/// Why a request did not do what was asked.
#[derive(Debug)]
pub enum Fault {
    /// No answer. It may still have been carried out when the request was sent.
    Unreachable {
        base: String,
        reason: String,
        was_sent: bool,
    },
    /// The key is not sent along, so what is there never got the request.
    Redirected { base: String, to: String },
    /// An answer, but not one uppybase gives.
    Unexpected { base: String, status: u16 },
    Refused {
        status: u16,
        body: Value,
        retry_after: Option<Duration>,
    },
}

impl Fault {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Unreachable { .. } => UNREACHABLE,
            _ => match self.status() {
                Some(409) => CONFLICT,
                Some(502..=504) => UNREACHABLE,
                _ => ERROR,
            },
        }
    }

    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Unexpected { status, .. } | Self::Refused { status, .. } => Some(*status),
            Self::Unreachable { .. } | Self::Redirected { .. } => None,
        }
    }

    /// The fault of the server or the way to it, so that asking again later may help.
    pub fn is_temporary(&self) -> bool {
        match self.status() {
            Some(status) => status == 429 || status >= 500,
            None => matches!(self, Self::Unreachable { .. }),
        }
    }

    /// Whether the server, or a proxy in front of it, stopped waiting while the work may go on.
    pub fn lost_the_answer(&self) -> bool {
        matches!(self.exit_code(), UNREACHABLE)
    }

    /// Whether the request may have been carried out although it failed.
    pub fn is_unsettled(&self) -> bool {
        match self {
            Self::Unreachable { was_sent, .. } => *was_sent,
            _ => self.status().is_some_and(|status| status >= 500),
        }
    }

    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Refused { body, .. } => body["code"].as_str(),
            _ => None,
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { base, reason, .. } => write!(f, "cannot reach {base}: {reason}"),
            Self::Redirected { base, to } => write!(
                f,
                "{base} redirects to {to}. The API key is not sent there; set {URL} to the address it should go to"
            ),
            Self::Unexpected { base, status } => write!(
                f,
                "{base} answered with status {status}, but not the way uppybase does. Check {URL}"
            ),
            Self::Refused { status, body, .. } => {
                let message = body["message"].as_str().unwrap_or("no reason given");
                write!(f, "{message}")?;

                for (field, messages) in body["errors"].as_object().into_iter().flatten() {
                    for reason in messages.as_array().into_iter().flatten().filter_map(Value::as_str) {
                        if reason != message {
                            write!(f, "\n  {field}: {reason}")?;
                        }
                    }
                }
                match status {
                    401 => write!(f, " (status 401; check {KEY})"),
                    403 => write!(f, " (status 403; the access of the API key may not allow this)"),
                    status => write!(f, " (status {status})"),
                }
            }
        }
    }
}

impl Server {
    pub fn connect(connection: &Connection) -> Result<Self, Failure> {
        let mut server =
            Self::without_key(connection)?.ok_or_else(|| format!("no server to talk to: set {URL} or give --url"))?;
        server.key = Some(api_key(connection)?);

        Ok(server)
    }

    /// To ask what anyone may know, or `None` when there is no address.
    pub fn without_key(connection: &Connection) -> Result<Option<Self>, Failure> {
        let url = connection.url.clone().or_else(|| std::env::var(URL).ok());
        let Some(url) = url.filter(|url| !url.trim().is_empty()) else {
            return Ok(None);
        };
        let (base, host) = address(url.trim())?;
        let is_local = is_local(&host);

        if base.starts_with("http://") && !is_local {
            console::warn(&format!(
                "{base} is not encrypted, so anyone on the way can read the API key. Use https://"
            ));
        }

        let mut config = Agent::config_builder()
            .user_agent(concat!("uppy/", env!("CARGO_PKG_VERSION")))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(10)));

        if is_local {
            config = config.proxy(None);
        }

        Ok(Some(Self {
            agent: config.build().new_agent(),
            base,
            key: None,
        }))
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn get(&self, path: &str, query: &[(&str, &str)], timeout: Duration) -> Result<Value, Fault> {
        let request = self
            .agent
            .get(format!("{}/api{path}", self.base))
            .query_pairs(query.iter().copied())
            .config()
            .timeout_global(Some(timeout))
            .build();
        let request = match &self.key {
            Some(key) => request.header("Authorization", format!("Bearer {key}")),
            None => request,
        };

        self.read(request.header("Accept", "application/json").call())
    }

    pub fn send(&self, method: Method, path: &str, body: &Value, timeout: Duration) -> Result<Value, Fault> {
        let url = format!("{}/api{path}", self.base);
        let request = match method {
            Method::Post => self.agent.post(url),
            Method::Put => self.agent.put(url),
        };
        let request = request.config().timeout_global(Some(timeout)).build();
        let request = match &self.key {
            Some(key) => request.header("Authorization", format!("Bearer {key}")),
            None => request,
        };

        self.read(
            request
                .header("Accept", "application/json")
                .header("Content-Type", "application/json")
                .send(body.to_string()),
        )
    }

    fn read(&self, answer: Result<Response<Body>, ureq::Error>) -> Result<Value, Fault> {
        let mut answer = answer.map_err(|error| self.unreachable(&error))?;
        let status = answer.status().as_u16();
        let header = |name| answer.headers().get(name).and_then(|value| value.to_str().ok());

        if (300..400).contains(&status) {
            return Err(Fault::Redirected {
                base: self.base.clone(),
                to: header("Location").unwrap_or("an unknown address").to_owned(),
            });
        }

        let retry_after = header("Retry-After")
            .and_then(|seconds| seconds.parse().ok())
            .map(Duration::from_secs);
        let text = answer
            .body_mut()
            .with_config()
            .limit(LARGEST_ANSWER)
            .read_to_string()
            .map_err(|error| self.unreachable(&error))?;
        let body: Value = serde_json::from_str(&text).unwrap_or_default();
        let is_refusal = status >= 400 && body["message"].is_string();

        match status {
            200..300 if body.is_object() => Ok(body),
            _ if is_refusal => Err(Fault::Refused {
                status,
                body,
                retry_after,
            }),
            _ => Err(Fault::Unexpected {
                base: self.base.clone(),
                status,
            }),
        }
    }

    fn unreachable(&self, error: &ureq::Error) -> Fault {
        let reason = match error {
            ureq::Error::Timeout(_) => "it takes too long to answer".to_owned(),
            ureq::Error::HostNotFound => "there is no such host".to_owned(),
            ureq::Error::Io(error) => error.to_string(),
            error => error.to_string(),
        };

        Fault::Unreachable {
            base: self.base.clone(),
            reason,
            was_sent: !never_left(error),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Method {
    Post,
    Put,
}

/// Whether the request certainly did not reach the server.
fn never_left(error: &ureq::Error) -> bool {
    use std::io::ErrorKind;

    match error {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
            true
        }
        ureq::Error::Timeout(timeout) => matches!(timeout, Timeout::Resolve | Timeout::Connect),
        ureq::Error::Io(error) => matches!(
            error.kind(),
            ErrorKind::ConnectionRefused | ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable
        ),
        _ => false,
    }
}

/// The address without a slash at the end, and its host.
fn address(url: &str) -> Result<(String, String), Failure> {
    let wrong = |why: &str| {
        Failure::from(format!(
            "the address of the server {why}, such as https://uptime.example.com"
        ))
    };
    let uri: Uri = url.parse().map_err(|_| wrong("has to be a URL"))?;

    // Not shown: what is wrong with it may be that it holds a password.
    if uri
        .authority()
        .is_some_and(|authority| authority.as_str().contains('@'))
    {
        return Err(wrong("cannot hold a user name or password"));
    }
    if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.host().is_none() {
        return Err(wrong("has to start with https:// or http://"));
    }
    if uri.query().is_some() || url.contains('#') {
        return Err(wrong("cannot hold a ? or #"));
    }

    Ok((
        url.trim_end_matches('/').to_owned(),
        uri.host().unwrap_or_default().to_owned(),
    ))
}

fn is_local(host: &str) -> bool {
    let host = host.trim_matches(['[', ']']);

    match host.parse::<IpAddr>() {
        Ok(address) => address.is_loopback(),
        Err(_) => host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost"),
    }
}

fn api_key(connection: &Connection) -> Result<String, Failure> {
    let (key, from) = match &connection.api_key_file {
        Some(path) => (read_key(path)?, path.display().to_string()),
        None => (std::env::var(KEY).unwrap_or_default(), KEY.to_owned()),
    };
    let key = key.trim();

    if key.is_empty() {
        return Err(format!("no API key: set {KEY} or give --api-key-file").into());
    }
    if !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(format!("the API key in {from} holds characters that no key has").into());
    }
    console::hide(key);

    Ok(key.to_owned())
}

fn read_key(path: &Path) -> Result<String, Failure> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()).into())
}

/// A key or name of the user as one segment of a path.
pub fn segment(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_machine_itself_is_local() {
        for host in ["localhost", "app.localhost", "127.0.0.1", "127.1.2.3", "[::1]"] {
            assert!(is_local(host), "{host}");
        }
        for host in [
            "uptime.example.com",
            "192.0.2.1",
            "localhost.example.com",
            "[2001:db8::1]",
        ] {
            assert!(!is_local(host), "{host}");
        }
    }

    #[test]
    fn an_address_holds_nothing_but_a_place() {
        assert_eq!(address("https://a.example/b/").unwrap().0, "https://a.example/b");

        for wrong in [
            "a.example",
            "ftp://a.example",
            "https://user:hunter2@a.example",
            "https://a.example?x=1",
            "//",
        ] {
            let failure = address(wrong).unwrap_err();
            assert!(!failure.message.contains("hunter2"));
        }
    }

    #[test]
    fn a_key_stays_one_segment() {
        assert_eq!(segment("shop:eu/1"), "shop%3Aeu%2F1");
    }
}
