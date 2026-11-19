//! Where the backup object lives: a single object in Cloudflare R2, reached
//! through its S3 interface.
//!
//! The object is replaced only conditionally, on the version that was read,
//! so two installations writing at once cannot silently undo each other.
//!
//! In transit the connection is TLS 1.3 with the hybrid post-quantum key
//! exchange X25519MLKEM768 and nothing else on offer, unless classical
//! X25519 was explicitly allowed for an endpoint that lacks the hybrid one.
//! The object is sealed before it leaves, so even a recorded classical
//! session exposes only its name and size; requests are signed with
//! HMAC-SHA256 and never carry the secret key.

use super::archive::OBJECT_LIMIT;
use crate::i18n;
use anyhow::{Context, Result, bail};
use rustls::{NamedGroup, SupportedCipherSuite, crypto::CryptoProvider};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use std::{sync::Arc, time::Duration};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// How long one request may take, connection and transfer included.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a signed URL stays valid; clocks may be a little apart.
const SIGNATURE_LIFETIME: Duration = Duration::from_secs(300);

pub struct Object {
    pub bytes: Vec<u8>,
    /// The version identifier the server gave, quotes included.
    pub etag: String,
}

/// What must hold on the server for a write to happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// No object exists yet.
    Absent,
    /// The object is still the version with this ETag.
    Unchanged(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    Stored,
    /// The condition did not hold: someone else wrote first.
    Conflict,
}

/// The one object a backup is. Implemented by R2 and, in tests, by memory.
pub trait Remote {
    /// The object and its version, or `None` when it does not exist.
    fn get(&self) -> Result<Option<Object>>;
    fn put(&self, bytes: &[u8], condition: &Condition) -> Result<Put>;
}

/// Which key exchanges a connection offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tls {
    /// Only the hybrid post-quantum exchange; a server without it fails.
    PostQuantum,
    /// The hybrid exchange first, classical X25519 as a fallback.
    AllowClassical,
}

pub struct Location<'a> {
    pub endpoint: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
}

pub struct R2 {
    agent: ureq::Agent,
    bucket: Bucket,
    credentials: Credentials,
    object: String,
}

/// Turns what a person types into an endpoint URL: a Cloudflare account id
/// (32 hexadecimal digits) or the URL of an S3-compatible endpoint.
pub fn endpoint(input: &str) -> Result<String> {
    let input = input.trim();
    if input.len() == 32 && input.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!(
            "https://{}.r2.cloudflarestorage.com",
            input.to_ascii_lowercase()
        ));
    }
    let url: url::Url = input
        .parse()
        .ok()
        .filter(|url: &url::Url| url.has_host() && url.path() == "/" && url.query().is_none())
        .context(i18n::t().backup.endpoint_invalid)?;
    if url.scheme() != "https" && !is_loopback(&url) {
        bail!(i18n::t().backup.endpoint_invalid);
    }
    Ok(input.trim_end_matches('/').to_string())
}

/// Plain HTTP is accepted only where nothing leaves the machine.
fn is_loopback(url: &url::Url) -> bool {
    url.scheme() == "http" && is_local(url)
}

/// Whether the endpoint is this machine itself.
fn is_local(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        Some(url::Host::Domain(name)) => name == "localhost",
        None => false,
    }
}

/// The TLS building blocks a connection may use: TLS 1.3 suites only, and
/// only the key exchanges `tls` permits, hybrid first.
fn provider(tls: Tls) -> CryptoProvider {
    let allowed: &[NamedGroup] = match tls {
        Tls::PostQuantum => &[NamedGroup::X25519MLKEM768],
        Tls::AllowClassical => &[NamedGroup::X25519MLKEM768, NamedGroup::X25519],
    };
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider
        .cipher_suites
        .retain(|suite| matches!(suite, SupportedCipherSuite::Tls13(_)));
    provider
        .kx_groups
        .retain(|group| allowed.contains(&group.name()));
    provider
        .kx_groups
        .sort_by_key(|group| allowed.iter().position(|name| *name == group.name()));
    provider
}

impl R2 {
    pub fn new(location: &Location, tls: Tls) -> Result<R2> {
        let endpoint_url: url::Url = endpoint(location.endpoint)?
            .parse()
            .context(i18n::t().backup.endpoint_invalid)?;
        let plain = is_loopback(&endpoint_url);
        let local = is_local(&endpoint_url);
        let bucket = Bucket::new(
            endpoint_url,
            UrlStyle::Path,
            location.bucket.to_string(),
            "auto",
        )
        .map_err(|_| anyhow::anyhow!(i18n::t().backup.bucket_invalid))?;
        let tls_config = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(Arc::new(provider(tls)))
            .build();
        let mut config = ureq::Agent::config_builder();
        if local {
            // A proxy named in the environment would carry the request off
            // this machine, which is exactly what a local endpoint excludes.
            config = config.proxy(None);
        }
        let agent = config
            .tls_config(tls_config)
            .https_only(!plain)
            // A status is an answer, not a failure: 404 and 412 are expected.
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .new_agent();
        Ok(R2 {
            agent,
            bucket,
            credentials: Credentials::new(location.access_key_id, location.secret_access_key),
            object: location.object.to_string(),
        })
    }
}

impl Remote for R2 {
    fn get(&self) -> Result<Option<Object>> {
        let url = self
            .bucket
            .get_object(Some(&self.credentials), &self.object)
            .sign(SIGNATURE_LIFETIME);
        let mut response = self.agent.get(url.as_str()).call().map_err(transport)?;
        match response.status().as_u16() {
            200 => {}
            404 => return Ok(None),
            status => bail!((i18n::t().backup.server_refused)(status)),
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
            .context(i18n::t().backup.server_no_version)?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(OBJECT_LIMIT as u64)
            .read_to_vec()
            .map_err(transport)?;
        Ok(Some(Object { bytes, etag }))
    }

    fn put(&self, bytes: &[u8], condition: &Condition) -> Result<Put> {
        let (name, value) = match condition {
            Condition::Absent => ("if-none-match", "*"),
            Condition::Unchanged(etag) => ("if-match", etag.as_str()),
        };
        let mut action = self
            .bucket
            .put_object(Some(&self.credentials), &self.object);
        // The condition is part of what is signed, so it cannot be dropped
        // on the way without invalidating the request.
        action.headers_mut().insert(name, value);
        let url = action.sign(SIGNATURE_LIFETIME);
        let response = self
            .agent
            .put(url.as_str())
            .header(name, value)
            .send(bytes)
            .map_err(transport)?;
        match response.status().as_u16() {
            200 | 201 | 204 => Ok(Put::Stored),
            // 412: the condition failed. 409: another conditional write to
            // the same object is in flight. Either way, read again.
            409 | 412 => Ok(Put::Conflict),
            status => bail!((i18n::t().backup.server_refused)(status)),
        }
    }
}

/// A request that got no answer from the storage.
#[derive(Debug)]
pub struct Unreachable {
    reason: String,
    /// The server refused the key exchanges that were offered: the one
    /// failure that offering classical TLS can cure.
    key_exchange_refused: bool,
}
impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&(i18n::t().backup.connection_failed)(&self.reason))
    }
}
impl std::error::Error for Unreachable {}

/// A connection or protocol failure, without the request URL: the URL
/// carries the signature, which must not end up on a screen or in a log.
fn transport(error: ureq::Error) -> anyhow::Error {
    use rustls::AlertDescription::{HandshakeFailure, IllegalParameter, InsufficientSecurity};
    let key_exchange_refused = match &error {
        ureq::Error::Io(io) => io
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>())
            .is_some_and(|tls| {
                matches!(
                    tls,
                    rustls::Error::AlertReceived(
                        HandshakeFailure | IllegalParameter | InsufficientSecurity
                    ) | rustls::Error::PeerIncompatible(_)
                )
            }),
        _ => false,
    };
    let text = error.to_string();
    let reason = match text.split_once("http") {
        Some((before, _)) => before.trim_end_matches([' ', ':', '(']).to_string(),
        None => text,
    };
    Unreachable {
        reason,
        key_exchange_refused,
    }
    .into()
}

/// Whether `error` means the server accepted none of the key exchanges on
/// offer, as opposed to a bad certificate, a timeout or anything else.
pub fn key_exchange_refused(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<Unreachable>()
        .is_some_and(|unreachable| unreachable.key_exchange_refused)
}

/// A backup object held in memory, with the conditional-write behaviour of
/// the real storage and switches to make it misbehave.
#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    /// Something another writer does to the object at a chosen moment.
    pub type Interference = Box<dyn FnOnce(&mut State) + Send>;

    #[derive(Default)]
    pub struct State {
        pub object: Option<Vec<u8>>,
        pub version: u64,
        pub gets: usize,
        pub puts: usize,
        /// Fail this many coming reads.
        pub fail_gets: usize,
        /// Store the next write, then report a failure: an ambiguous write.
        pub lose_reply: bool,
        /// Run once before the next write is judged, as a concurrent writer would.
        pub before_put: Option<Interference>,
    }
    impl State {
        pub fn store(&mut self, bytes: Vec<u8>) {
            self.object = Some(bytes);
            self.version += 1;
        }
        fn etag(&self) -> String {
            format!("\"v{}\"", self.version)
        }
    }

    #[derive(Default)]
    pub struct Memory(pub Mutex<State>);

    impl Remote for Memory {
        fn get(&self) -> Result<Option<Object>> {
            let mut state = self.0.lock().unwrap();
            state.gets += 1;
            if state.fail_gets > 0 {
                state.fail_gets -= 1;
                bail!("the connection dropped");
            }
            Ok(state.object.clone().map(|bytes| Object {
                bytes,
                etag: state.etag(),
            }))
        }
        fn put(&self, bytes: &[u8], condition: &Condition) -> Result<Put> {
            let mut state = self.0.lock().unwrap();
            state.puts += 1;
            if let Some(interfere) = state.before_put.take() {
                interfere(&mut state);
            }
            let holds = match condition {
                Condition::Absent => state.object.is_none(),
                Condition::Unchanged(etag) => state.object.is_some() && *etag == state.etag(),
            };
            if !holds {
                return Ok(Put::Conflict);
            }
            state.store(bytes.to_vec());
            if std::mem::take(&mut state.lose_reply) {
                bail!("the reply was lost");
            }
            Ok(Put::Stored)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::Mutex,
    };

    #[test]
    fn only_tls_1_3_and_the_permitted_key_exchanges_are_offered() {
        let strict = provider(Tls::PostQuantum);
        let names: Vec<_> = strict.kx_groups.iter().map(|group| group.name()).collect();
        assert_eq!(names, [NamedGroup::X25519MLKEM768]);
        let relaxed = provider(Tls::AllowClassical);
        let names: Vec<_> = relaxed.kx_groups.iter().map(|group| group.name()).collect();
        // The hybrid exchange stays first, so it wins wherever it exists.
        assert_eq!(names, [NamedGroup::X25519MLKEM768, NamedGroup::X25519]);
        for provider in [strict, relaxed] {
            assert!(!provider.cipher_suites.is_empty());
            assert!(
                provider
                    .cipher_suites
                    .iter()
                    .all(|suite| matches!(suite, SupportedCipherSuite::Tls13(_)))
            );
        }
    }

    #[test]
    fn an_account_id_or_an_https_url_names_the_endpoint() {
        assert_eq!(
            endpoint(" 0123456789ABCDEF0123456789abcdef ").unwrap(),
            "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com"
        );
        for (input, expected) in [
            (
                "https://0123456789abcdef0123456789abcdef.eu.r2.cloudflarestorage.com",
                "https://0123456789abcdef0123456789abcdef.eu.r2.cloudflarestorage.com",
            ),
            ("https://s3.example.com/", "https://s3.example.com"),
            ("http://127.0.0.1:9000", "http://127.0.0.1:9000"),
            ("http://localhost:9000", "http://localhost:9000"),
            ("http://[::1]:9000", "http://[::1]:9000"),
        ] {
            assert_eq!(endpoint(input).unwrap(), expected);
        }
        // Plain HTTP anywhere else, and anything that is not an endpoint.
        for input in [
            "http://s3.example.com",
            "http://127.0.0.1.example.com",
            "http://192.168.0.10:9000",
            "ftp://127.0.0.1",
            "https://s3.example.com/bucket",
            "https://s3.example.com/?x=1",
            "0123456789abcdef",
            "not a url",
            "",
        ] {
            assert!(endpoint(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn signatures_match_an_independent_implementation() {
        // The expected signature was computed by a separate SigV4
        // implementation for this exact request: path style, region `auto`,
        // a key that needs percent-encoding, and a signed condition.
        let url: url::Url = "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com"
            .parse()
            .unwrap();
        let bucket = Bucket::new(url, UrlStyle::Path, "my-bucket".to_string(), "auto").unwrap();
        let credentials = Credentials::new(
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        );
        let mut action = bucket.put_object(Some(&credentials), "assh/backup v1+é");
        action.headers_mut().insert("if-match", "\"abc\"");
        let when: jiff::Timestamp = "2026-11-18T12:00:00Z".parse().unwrap();
        let signed = action.sign_with_time(Duration::from_secs(300), &when);
        assert_eq!(signed.path(), "/my-bucket/assh/backup%20v1%2B%C3%A9");
        let query: HashMap<_, _> = signed.query_pairs().into_owned().collect();
        assert_eq!(query["X-Amz-SignedHeaders"], "host;if-match");
        assert_eq!(
            query["X-Amz-Credential"],
            "AKIAIOSFODNN7EXAMPLE/20261118/auto/s3/aws4_request"
        );
        assert_eq!(
            query["X-Amz-Signature"],
            "28002469e0bbd35f8ede7b873b85af22fc0949a7abf1c3163f8abe5c377257c8"
        );
    }

    /// A minimal S3 endpoint on the loopback interface: one object, ETags
    /// and conditional writes. It records what the client sent.
    struct Server {
        address: String,
        requests: Arc<Mutex<Vec<String>>>,
    }
    fn serve() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            let mut object: Option<Vec<u8>> = None;
            let mut version = 0;
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line.to_ascii_lowercase());
                }
                let header = |name: &str| {
                    head.lines()
                        .find_map(|line| line.strip_prefix(&format!("{name}: ")))
                        .map(|value| value.trim().to_string())
                };
                let mut body = vec![0; header("content-length").map_or(0, |n| n.parse().unwrap())];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(head.clone());
                let etag = format!("\"v{version}\"");
                let reply = if head.starts_with("get ") {
                    match &object {
                        Some(bytes) => {
                            let mut reply = format!(
                                "HTTP/1.1 200 OK\r\netag: {etag}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                                bytes.len()
                            )
                            .into_bytes();
                            reply.extend_from_slice(bytes);
                            reply
                        }
                        None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                    }
                } else {
                    let allowed = match (header("if-none-match"), header("if-match")) {
                        (Some(any), _) if any == "*" => object.is_none(),
                        (_, Some(expected)) => object.is_some() && expected == etag,
                        _ => false,
                    };
                    if allowed {
                        object = Some(body);
                        version += 1;
                        b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                            .to_vec()
                    } else {
                        b"HTTP/1.1 412 Precondition Failed\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec()
                    }
                };
                let _ = stream.write_all(&reply);
            }
        });
        Server { address, requests }
    }
    fn client(server: &Server) -> R2 {
        R2::new(
            &Location {
                endpoint: &server.address,
                bucket: "bucket",
                object: "assh/backup",
                access_key_id: "AKIAIOSFODNN7EXAMPLE",
                secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            },
            Tls::PostQuantum,
        )
        .unwrap()
    }

    #[test]
    fn the_client_reads_and_conditionally_replaces_the_object() {
        let server = serve();
        let remote = client(&server);
        assert!(remote.get().unwrap().is_none());
        // Creation succeeds once; a second creation loses.
        assert_eq!(
            remote.put(b"first", &Condition::Absent).unwrap(),
            Put::Stored
        );
        assert_eq!(
            remote.put(b"again", &Condition::Absent).unwrap(),
            Put::Conflict
        );
        let object = remote.get().unwrap().unwrap();
        assert_eq!(object.bytes, b"first");
        // Replacing the version that was read succeeds; a stale version loses.
        let unchanged = Condition::Unchanged(object.etag.clone());
        assert_eq!(remote.put(b"second", &unchanged).unwrap(), Put::Stored);
        assert_eq!(remote.put(b"stale", &unchanged).unwrap(), Put::Conflict);
        assert_eq!(remote.get().unwrap().unwrap().bytes, b"second");

        let requests = server.requests.lock().unwrap();
        for request in requests.iter() {
            // Signed, addressed to the object, and never carrying the secret.
            assert!(request.contains("/bucket/assh/backup?"), "{request}");
            assert!(request.contains("x-amz-signature="), "{request}");
            assert!(!request.contains("wjalrxutnfemi"), "{request}");
        }
        let conditional = requests
            .iter()
            .filter(|request| request.starts_with("put "))
            .all(|request| {
                (request.contains("if-match: \"v") || request.contains("if-none-match: *"))
                    && (request.contains("signedheaders=host%3bif-match")
                        || request.contains("signedheaders=host%3bif-none-match"))
            });
        assert!(conditional, "a write went out without a signed condition");
    }

    #[test]
    fn an_unreachable_endpoint_fails_without_showing_the_signed_url() {
        // A port nothing listens on.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let remote = client(&Server {
            address,
            requests: Arc::default(),
        });
        let error = remote.get().err().unwrap();
        // Nothing listening is not a reason to offer weaker TLS.
        assert!(!key_exchange_refused(&error));
        let error = format!("{error:#}");
        assert!(!error.contains("X-Amz"), "{error}");
        assert!(!error.contains("Signature"), "{error}");
        assert!(!error.contains("AKIA"), "{error}");
    }

    #[test]
    fn plain_http_is_refused_before_anything_is_sent_off_the_machine() {
        let location = |endpoint| Location {
            endpoint,
            bucket: "bucket",
            object: "assh/backup",
            access_key_id: "id",
            secret_access_key: "secret",
        };
        assert!(R2::new(&location("http://s3.example.com"), Tls::PostQuantum).is_err());
        assert!(R2::new(&location("https://s3.example.com"), Tls::PostQuantum).is_ok());
    }

    #[test]
    fn the_memory_remote_behaves_like_conditional_storage() {
        let remote = fake::Memory::default();
        assert!(remote.get().unwrap().is_none());
        assert_eq!(remote.put(b"a", &Condition::Absent).unwrap(), Put::Stored);
        assert_eq!(remote.put(b"b", &Condition::Absent).unwrap(), Put::Conflict);
        let etag = remote.get().unwrap().unwrap().etag;
        let unchanged = Condition::Unchanged(etag);
        assert_eq!(remote.put(b"c", &unchanged).unwrap(), Put::Stored);
        assert_eq!(remote.put(b"d", &unchanged).unwrap(), Put::Conflict);
        remote.0.lock().unwrap().lose_reply = true;
        let etag = remote.get().unwrap().unwrap().etag;
        assert!(remote.put(b"e", &Condition::Unchanged(etag)).is_err());
        assert_eq!(remote.get().unwrap().unwrap().bytes, b"e");
    }
}
