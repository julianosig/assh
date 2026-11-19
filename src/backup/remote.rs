//! Where the backup object lives: a single object in Cloudflare R2, reached
//! through its S3 interface.
//!
//! The object is replaced only conditionally, on the version that was read,
//! so two installations writing at once cannot silently undo each other.
//!
//! In transit the connection is TLS 1.3. The hybrid post-quantum key
//! exchange X25519MLKEM768 is tried first, alone; only when that handshake
//! is refused is the connection made with classical X25519 instead, and
//! [`R2::key_exchange`] says which one it was.
//!
//! Falling back needs no consent because secrecy does not rest on the
//! transport. The object is sealed before it leaves and requests are signed
//! with HMAC-SHA256 without carrying the secret key, so a recorded classical
//! session, once a quantum computer opens it, shows what the storage
//! provider holds anyway: the sealed object, its name and size, the access
//! key id, and signed URLs that stopped working five minutes after they
//! were made. The refusal itself is not authenticated, so someone in the
//! path can force the classical exchange; the server is still authenticated
//! by its certificate, which is classical cryptography either way.

use super::archive::OBJECT_LIMIT;
use crate::i18n;
use anyhow::{Context, Result, bail};
use rustls::{NamedGroup, SupportedCipherSuite, crypto::CryptoProvider};
use rusty_s3::{Bucket, Credentials, S3Action, UrlStyle};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use ureq::{
    tls::{RootCerts, TlsConfig, TlsProvider},
    unversioned::{
        resolver::DefaultResolver,
        transport::{ConnectionDetails, Connector, DefaultConnector},
    },
};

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

/// The key exchange the connections to the storage use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyExchange {
    /// The hybrid X25519MLKEM768, which a quantum computer does not undo.
    PostQuantum,
    /// X25519 alone, because the hybrid handshake was refused.
    Classical,
}

pub struct Location<'a> {
    pub endpoint: &'a str,
    pub bucket: &'a str,
    pub object: &'a str,
    pub access_key_id: &'a str,
    pub secret_access_key: &'a str,
}

pub struct R2 {
    /// Offers the hybrid key exchange and nothing else.
    hybrid: Offer,
    /// Offers the classical key exchange and nothing else.
    classical: Offer,
    /// Plain HTTP on this machine: there is no key exchange at all.
    plain: bool,
    bucket: Bucket,
    credentials: Credentials,
    object: String,
}

/// An agent whose connections all use one key exchange, and what became
/// of the connections it tried to make.
struct Offer {
    agent: ureq::Agent,
    watch: Arc<Watch>,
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
/// the one key exchange asked for. Offering a single group makes the
/// outcome a fact: a connection that exists used it.
fn provider(key_exchange: KeyExchange) -> CryptoProvider {
    let group = match key_exchange {
        KeyExchange::PostQuantum => NamedGroup::X25519MLKEM768,
        KeyExchange::Classical => NamedGroup::X25519,
    };
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider
        .cipher_suites
        .retain(|suite| matches!(suite, SupportedCipherSuite::Tls13(_)));
    provider.kx_groups.retain(|offered| offered.name() == group);
    provider
}

/// What became of the connections one agent tried to make. A client is
/// used by one thread at a time, which is what makes "the last one" mean
/// something.
#[derive(Debug, Default)]
struct Watch {
    /// How many `connect` calls are in progress. Behind a proxy the HTTP
    /// client calls the connector again, from inside, for the socket to
    /// the proxy; only the outer call is the connection to the storage.
    depth: AtomicUsize,
    /// The last connection asked for was refused during its handshake.
    refused: AtomicBool,
    /// Some connection asked for came to exist.
    connected: AtomicBool,
}

/// Makes connections as `inner` does, and notes what became of each.
///
/// Looking here, rather than at the error of a whole request, ties a
/// refusal to the handshake: a connection that was refused never existed,
/// so nothing of the request was sent on it. The same alert arriving later,
/// on a connection that carried a request, is an ordinary failure.
#[derive(Debug)]
struct Watched<C> {
    inner: C,
    watch: Arc<Watch>,
}
impl<C: Connector> Connector for Watched<C> {
    type Out = C::Out;
    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let outermost = self.watch.depth.fetch_add(1, Ordering::Relaxed) == 0;
        let made = self.inner.connect(details, chained);
        self.watch.depth.fetch_sub(1, Ordering::Relaxed);
        if outermost {
            let refused = made.as_ref().is_err_and(handshake_refused);
            self.watch.refused.store(refused, Ordering::Relaxed);
            if matches!(made, Ok(Some(_))) {
                self.watch.connected.store(true, Ordering::Relaxed);
            }
        }
        made
    }
}

/// Which proxy the connections go through.
enum Route {
    /// The one the environment names, if any, unless the endpoint is this
    /// machine itself.
    Environment,
    #[cfg(test)]
    Through(ureq::Proxy),
}

impl R2 {
    pub fn new(location: &Location) -> Result<R2> {
        R2::with(
            location,
            &RootCerts::PlatformVerifier,
            REQUEST_TIMEOUT,
            Route::Environment,
        )
    }

    /// `new`, trusting `roots`: tests bring their own certificate
    /// authority, deadline and proxy.
    fn with(location: &Location, roots: &RootCerts, timeout: Duration, route: Route) -> Result<R2> {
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
        let proxy = match route {
            // A proxy named in the environment would carry the request off
            // this machine, which is exactly what a local endpoint excludes.
            Route::Environment if local => None,
            Route::Environment => ureq::Proxy::try_from_env(),
            #[cfg(test)]
            Route::Through(proxy) => Some(proxy),
        };
        let offer = |key_exchange| {
            let tls_config = TlsConfig::builder()
                .provider(TlsProvider::Rustls)
                .root_certs(roots.clone())
                .unversioned_rustls_crypto_provider(Arc::new(provider(key_exchange)))
                .build();
            let config = ureq::Agent::config_builder()
                .proxy(proxy.clone())
                .tls_config(tls_config)
                .https_only(!plain)
                // A status is an answer, not a failure: 404 and 412 are expected.
                .http_status_as_error(false)
                .max_redirects(0)
                // Every request makes its own connection, so a request
                // that was refused a connection is known to have sent
                // nothing: there is no older connection it could have used.
                .max_idle_connections(0)
                .timeout_global(Some(timeout))
                .build();
            Offer::new(config, DefaultConnector::default())
        };
        Ok(R2 {
            hybrid: offer(KeyExchange::PostQuantum),
            classical: offer(KeyExchange::Classical),
            plain,
            bucket,
            credentials: Credentials::new(location.access_key_id, location.secret_access_key),
            object: location.object.to_string(),
        })
    }

    /// The key exchange this client's connections used: classical if any
    /// of them had to, post-quantum if all of them were. `None` before
    /// the first connection and over plain HTTP on this machine.
    pub fn key_exchange(&self) -> Option<KeyExchange> {
        let connected = |offer: &Offer| offer.watch.connected.load(Ordering::Relaxed);
        if self.plain {
            None
        } else if connected(&self.classical) {
            Some(KeyExchange::Classical)
        } else if connected(&self.hybrid) {
            Some(KeyExchange::PostQuantum)
        } else {
            None
        }
    }

    /// Sends one request: over a connection made with the hybrid key
    /// exchange or, when making that connection is refused, over one made
    /// with the classical exchange. Any other failure is an error, and so
    /// is a server that refuses both.
    ///
    /// A connection that was refused never existed, so nothing of the
    /// request went out on it and sending the request again cannot repeat
    /// a write. A request that fails on a connection that did exist is
    /// never sent again. Every request starts over with the hybrid
    /// exchange: one refusal says nothing about the next connection.
    ///
    /// A proxy that is itself reached over TLS is one more handshake with
    /// the same offer, so its refusal counts as well: what is reported is
    /// what the connections of this client used, whoever made that
    /// necessary.
    fn send<T>(&self, request: impl Fn(&ureq::Agent) -> Result<T, ureq::Error>) -> Result<T> {
        self.hybrid.watch.refused.store(false, Ordering::Relaxed);
        match request(&self.hybrid.agent) {
            Err(_) if self.hybrid.watch.refused.load(Ordering::Relaxed) => {
                request(&self.classical.agent).map_err(transport)
            }
            answer => answer.map_err(transport),
        }
    }
}

impl Offer {
    fn new(config: ureq::config::Config, connector: impl Connector) -> Offer {
        let watch = Arc::new(Watch::default());
        let agent = ureq::Agent::with_parts(
            config,
            Watched {
                inner: connector,
                watch: watch.clone(),
            },
            DefaultResolver::default(),
        );
        Offer { agent, watch }
    }
}

impl Remote for R2 {
    fn get(&self) -> Result<Option<Object>> {
        let url = self
            .bucket
            .get_object(Some(&self.credentials), &self.object)
            .sign(SIGNATURE_LIFETIME);
        let mut response = self.send(|agent| agent.get(url.as_str()).call())?;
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
        let response =
            self.send(|agent| agent.put(url.as_str()).header(name, value).send(bytes))?;
        match response.status().as_u16() {
            200 | 201 | 204 => Ok(Put::Stored),
            // 412: the condition failed. 409: another conditional write to
            // the same object is in flight. Either way, read again.
            409 | 412 => Ok(Put::Conflict),
            status => bail!((i18n::t().backup.server_refused)(status)),
        }
    }
}

/// Whether the server turned the handshake down the way one does that
/// accepts none of the key exchanges on offer, as opposed to a certificate
/// that does not verify, a timeout, or anything this side objected to.
fn handshake_refused(error: &ureq::Error) -> bool {
    use rustls::AlertDescription::{HandshakeFailure, IllegalParameter, InsufficientSecurity};
    match error {
        ureq::Error::Io(io) => io
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>())
            .is_some_and(|tls| {
                matches!(
                    tls,
                    rustls::Error::AlertReceived(
                        HandshakeFailure | IllegalParameter | InsufficientSecurity
                    )
                )
            }),
        _ => false,
    }
}

/// A connection or protocol failure, without the request URL: the URL
/// carries the signature, which must not end up on a screen or in a log.
fn transport(error: ureq::Error) -> anyhow::Error {
    let text = error.to_string();
    let reason = match text.split_once("http") {
        Some((before, _)) => before.trim_end_matches([' ', ':', '(']).to_string(),
        None => text,
    };
    anyhow::anyhow!((i18n::t().backup.connection_failed)(&reason))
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
    fn each_connection_offers_tls_1_3_and_exactly_one_key_exchange() {
        for (key_exchange, group) in [
            (KeyExchange::PostQuantum, NamedGroup::X25519MLKEM768),
            (KeyExchange::Classical, NamedGroup::X25519),
        ] {
            let provider = provider(key_exchange);
            let names: Vec<_> = provider
                .kx_groups
                .iter()
                .map(|group| group.name())
                .collect();
            assert_eq!(names, [group]);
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

    /// The one object a test server holds.
    #[derive(Default)]
    struct Stored {
        object: Option<Vec<u8>>,
        version: u64,
    }

    /// Reads one request from `stream` and answers it as the storage
    /// would, noting what the client sent. An error means no whole request
    /// arrived, as when the handshake under it failed.
    fn exchange(
        stream: &mut (impl Read + Write),
        stored: &mut Stored,
        requests: &Mutex<Vec<String>>,
        manner: Manner,
    ) -> std::io::Result<()> {
        let mut reader = BufReader::new(&mut *stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            if line == "\r\n" {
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
        reader.read_exact(&mut body)?;
        requests.lock().unwrap().push(head.clone());
        let etag = format!("\"v{}\"", stored.version);
        let empty = |status: &str| {
            format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                .into_bytes()
        };
        let reply = if head.starts_with("get ") {
            match &stored.object {
                Some(bytes) => {
                    let mut reply = format!(
                        "HTTP/1.1 200 OK\r\netag: {etag}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        bytes.len()
                    )
                    .into_bytes();
                    reply.extend_from_slice(bytes);
                    reply
                }
                None => empty("404 Not Found"),
            }
        } else {
            let allowed = match (header("if-none-match"), header("if-match")) {
                (Some(any), _) if any == "*" => stored.object.is_none(),
                (_, Some(expected)) => stored.object.is_some() && expected == etag,
                _ => false,
            };
            if allowed {
                stored.object = Some(body);
                stored.version += 1;
                if manner == Manner::LosesWrites {
                    return Err(std::io::ErrorKind::ConnectionAborted.into());
                }
                empty("200 OK")
            } else {
                empty("412 Precondition Failed")
            }
        };
        stream.write_all(&reply)?;
        stream.flush()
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
            let mut stored = Stored::default();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = exchange(&mut stream, &mut stored, &log, Manner::Serves);
            }
        });
        Server { address, requests }
    }
    fn location(endpoint: &str) -> Location<'_> {
        Location {
            endpoint,
            bucket: "bucket",
            object: "assh/backup",
            access_key_id: "AKIAIOSFODNN7EXAMPLE",
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        }
    }
    fn client(server: &Server) -> R2 {
        R2::new(&location(&server.address)).unwrap()
    }

    /// What a test server does with the connections it accepts.
    #[derive(Clone, Copy, PartialEq)]
    enum Manner {
        Serves,
        /// Accepts the connection and never says a word.
        Stalls,
        /// Stores what is written and hangs up instead of answering.
        LosesWrites,
        /// After the first connection, accepts only the classical key
        /// exchange: another machine behind the same name.
        TurnsClassical,
    }

    /// How long a test server waits on a client that went quiet, and a
    /// test on a server that should have finished.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// The same endpoint behind TLS 1.3, with a certificate made for this
    /// run and only the key exchanges it is told to accept.
    struct TlsServer {
        endpoint: String,
        /// Trusts this server's certificate and no other.
        roots: RootCerts,
        requests: Arc<Mutex<Vec<String>>>,
        address: std::net::SocketAddr,
        /// Where the connection that tells the server to finish comes from.
        last: Arc<Mutex<Option<std::net::SocketAddr>>>,
        /// Receives, when the server finishes, one entry per connection it
        /// accepted: the key exchange that connection ended up with, or
        /// `None` when no request was served on it.
        finished: std::sync::mpsc::Receiver<Vec<Option<NamedGroup>>>,
    }
    impl TlsServer {
        /// What became of every connection made to the server, in order.
        /// The server handles one at a time, so it is told to finish with
        /// a last connection and has dealt with all the others by then.
        fn connections(self) -> Vec<Option<NamedGroup>> {
            let mut last = self.last.lock().unwrap();
            let stream = std::net::TcpStream::connect(self.address).unwrap();
            *last = Some(stream.local_addr().unwrap());
            drop(last);
            self.finished.recv_timeout(PATIENCE).unwrap()
        }
    }
    fn serve_tls(groups: &[NamedGroup], manner: Manner) -> TlsServer {
        let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
        let certificate = certified.cert.der().clone();
        let key =
            rustls::pki_types::PrivatePkcs8KeyDer::from(certified.signing_key.serialize_der());
        let config = |groups: &[NamedGroup]| {
            let mut provider = rustls::crypto::aws_lc_rs::default_provider();
            provider
                .kx_groups
                .retain(|group| groups.contains(&group.name()));
            assert_eq!(provider.kx_groups.len(), groups.len());
            Arc::new(
                rustls::ServerConfig::builder_with_provider(Arc::new(provider))
                    .with_protocol_versions(&[&rustls::version::TLS13])
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(vec![certificate.clone()], key.clone_key().into())
                    .unwrap(),
            )
        };
        let (first, later) = (config(groups), config(&[NamedGroup::X25519]));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let endpoint = format!("https://{address}");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let last = Arc::new(Mutex::new(None));
        let (log, finish) = (requests.clone(), last.clone());
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut stored = Stored::default();
            let mut held = Vec::new();
            let mut seen = Vec::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                if stream.peer_addr().ok() == *finish.lock().unwrap() {
                    break;
                }
                if manner == Manner::Stalls {
                    seen.push(None);
                    held.push(stream);
                    continue;
                }
                stream.set_read_timeout(Some(PATIENCE)).unwrap();
                stream.set_write_timeout(Some(PATIENCE)).unwrap();
                let config = match manner {
                    Manner::TurnsClassical if !seen.is_empty() => later.clone(),
                    _ => first.clone(),
                };
                let mut connection = rustls::ServerConnection::new(config).unwrap();
                let served = exchange(
                    &mut rustls::Stream::new(&mut connection, &mut stream),
                    &mut stored,
                    &log,
                    manner,
                )
                .is_ok();
                let group = connection
                    .negotiated_key_exchange_group()
                    .map(|group| group.name());
                seen.push(group.filter(|_| served));
                if served {
                    connection.send_close_notify();
                    let _ = connection.complete_io(&mut stream);
                }
            }
            let _ = done.send(seen);
        });
        TlsServer {
            endpoint,
            roots: RootCerts::Specific(Arc::new(vec![
                ureq::tls::Certificate::from_der(&certificate).to_owned(),
            ])),
            requests,
            address,
            last,
            finished,
        }
    }
    fn tls_client(server: &TlsServer) -> R2 {
        R2::with(
            &location(&server.endpoint),
            &server.roots,
            Duration::from_secs(10),
            Route::Environment,
        )
        .unwrap()
    }
    fn count(requests: &Mutex<Vec<String>>, method: &str) -> usize {
        let requests = requests.lock().unwrap();
        requests
            .iter()
            .filter(|request| request.starts_with(method))
            .count()
    }

    #[test]
    fn an_endpoint_with_the_hybrid_exchange_is_reached_post_quantum() {
        // Both on offer, as a server in the middle of a migration has.
        let server = serve_tls(
            &[NamedGroup::X25519MLKEM768, NamedGroup::X25519],
            Manner::Serves,
        );
        let remote = tls_client(&server);
        assert_eq!(remote.key_exchange(), None);
        assert!(remote.get().unwrap().is_none());
        assert_eq!(remote.key_exchange(), Some(KeyExchange::PostQuantum));
        assert_eq!(
            remote.put(b"first", &Condition::Absent).unwrap(),
            Put::Stored
        );
        assert_eq!(remote.get().unwrap().unwrap().bytes, b"first");
        assert_eq!(remote.key_exchange(), Some(KeyExchange::PostQuantum));
        // The server agrees about what every connection used.
        assert_eq!(server.connections(), [Some(NamedGroup::X25519MLKEM768); 3]);
    }

    #[test]
    fn an_endpoint_without_it_is_reached_classically_one_request_at_a_time() {
        let server = serve_tls(&[NamedGroup::X25519], Manner::Serves);
        let remote = tls_client(&server);
        // A write as the very first request: it must reach the server
        // exactly once, however the key exchange gets settled.
        assert_eq!(
            remote.put(b"first", &Condition::Absent).unwrap(),
            Put::Stored
        );
        assert_eq!(remote.key_exchange(), Some(KeyExchange::Classical));
        assert_eq!(count(&server.requests, "put "), 1);
        let object = remote.get().unwrap().unwrap();
        assert_eq!(object.bytes, b"first");
        assert_eq!(
            remote
                .put(b"second", &Condition::Unchanged(object.etag))
                .unwrap(),
            Put::Stored
        );
        assert_eq!(remote.get().unwrap().unwrap().bytes, b"second");
        assert_eq!(count(&server.requests, "put "), 2);
        // Every request tries the hybrid exchange before the classical
        // one: a refusal says nothing about the next connection.
        assert_eq!(
            server.connections(),
            [None, Some(NamedGroup::X25519)].repeat(4)
        );
    }

    #[test]
    fn an_endpoint_that_refuses_both_fails_without_showing_the_signed_url() {
        let server = serve_tls(&[NamedGroup::secp384r1], Manner::Serves);
        let remote = tls_client(&server);
        let error = format!("{:#}", remote.get().err().unwrap());
        assert!(!error.contains("X-Amz"), "{error}");
        assert!(!error.contains("Signature"), "{error}");
        assert!(!error.contains("AKIA"), "{error}");
        assert_eq!(remote.key_exchange(), None);
        // Both were tried, neither got as far as a request.
        assert!(server.requests.lock().unwrap().is_empty());
        assert_eq!(server.connections(), [None, None]);
    }

    #[test]
    fn a_certificate_that_does_not_verify_is_no_reason_to_fall_back() {
        let server = serve_tls(&[NamedGroup::X25519MLKEM768], Manner::Serves);
        let other = serve_tls(&[NamedGroup::X25519MLKEM768], Manner::Serves);
        let remote = R2::with(
            &location(&server.endpoint),
            &other.roots,
            Duration::from_secs(10),
            Route::Environment,
        )
        .unwrap();
        assert!(remote.put(b"first", &Condition::Absent).is_err());
        assert_eq!(remote.key_exchange(), None);
        assert!(server.requests.lock().unwrap().is_empty());
        assert_eq!(server.connections(), [None]);
    }

    #[test]
    fn a_server_that_stops_taking_the_hybrid_exchange_is_followed() {
        // The name leads to machines that do not all accept the same.
        let server = serve_tls(&[NamedGroup::X25519MLKEM768], Manner::TurnsClassical);
        let remote = tls_client(&server);
        assert!(remote.get().unwrap().is_none());
        assert_eq!(remote.key_exchange(), Some(KeyExchange::PostQuantum));
        // The write meets the refusal, and still arrives exactly once.
        assert_eq!(
            remote.put(b"first", &Condition::Absent).unwrap(),
            Put::Stored
        );
        assert_eq!(count(&server.requests, "put "), 1);
        // One classical connection is enough to say so.
        assert_eq!(remote.key_exchange(), Some(KeyExchange::Classical));
        assert_eq!(
            server.connections(),
            [
                Some(NamedGroup::X25519MLKEM768),
                None,
                Some(NamedGroup::X25519)
            ]
        );
    }

    #[test]
    fn a_write_whose_answer_is_lost_reaches_the_server_exactly_once() {
        for groups in [&[NamedGroup::X25519MLKEM768][..], &[NamedGroup::X25519]] {
            let server = serve_tls(groups, Manner::LosesWrites);
            let remote = tls_client(&server);
            // Nobody can tell whether it was stored, so nobody tries again.
            assert!(remote.put(b"first", &Condition::Absent).is_err());
            assert_eq!(count(&server.requests, "put "), 1);
            // The connection existed, so its key exchange is known even
            // though no answer came back on it.
            let classical = groups == [NamedGroup::X25519];
            assert_eq!(
                remote.key_exchange(),
                Some(match classical {
                    true => KeyExchange::Classical,
                    false => KeyExchange::PostQuantum,
                })
            );
            assert_eq!(server.connections().len(), usize::from(classical) + 1);
        }
    }

    /// A connection that exists and then fails the way a refused handshake
    /// does: the alert comes when the answer is awaited.
    #[derive(Debug)]
    struct Alerts(ureq::unversioned::transport::LazyBuffers);
    impl ureq::unversioned::transport::Transport for Alerts {
        fn buffers(&mut self) -> &mut dyn ureq::unversioned::transport::Buffers {
            &mut self.0
        }
        fn transmit_output(
            &mut self,
            _: usize,
            _: ureq::unversioned::transport::NextTimeout,
        ) -> Result<(), ureq::Error> {
            Ok(())
        }
        fn await_input(
            &mut self,
            _: ureq::unversioned::transport::NextTimeout,
        ) -> Result<bool, ureq::Error> {
            Err(refusal())
        }
        fn is_open(&mut self) -> bool {
            true
        }
        fn is_tls(&self) -> bool {
            true
        }
    }
    fn failure(tls: rustls::Error) -> ureq::Error {
        ureq::Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, tls))
    }
    fn refusal() -> ureq::Error {
        failure(rustls::Error::AlertReceived(
            rustls::AlertDescription::HandshakeFailure,
        ))
    }
    /// What a `Fake` makes of a request for a connection.
    #[derive(Debug, Clone, Copy)]
    enum Makes {
        /// A connection that fails like a refusal once it is used.
        Alerts,
        /// No connection: the server refused the handshake.
        Refusal,
        /// No connection: this side found the server unacceptable.
        Objection,
    }
    /// Stands in for the network, and counts what is asked of it.
    #[derive(Debug)]
    struct Fake {
        makes: Makes,
        asked: Arc<Mutex<usize>>,
    }
    impl Connector for Fake {
        type Out = Alerts;
        fn connect(
            &self,
            _: &ConnectionDetails,
            _: Option<()>,
        ) -> Result<Option<Alerts>, ureq::Error> {
            *self.asked.lock().unwrap() += 1;
            match self.makes {
                Makes::Alerts => Ok(Some(Alerts(
                    ureq::unversioned::transport::LazyBuffers::new(4096, 4096),
                ))),
                Makes::Refusal => Err(refusal()),
                Makes::Objection => Err(failure(rustls::Error::PeerIncompatible(
                    rustls::PeerIncompatible::NoKxGroupsInCommon,
                ))),
            }
        }
    }
    /// A client whose hybrid connections are what `makes` says, and the
    /// number of connections asked of each of its two agents. The
    /// classical agent is always refused.
    fn faked(makes: Makes) -> (R2, Arc<Mutex<usize>>, Arc<Mutex<usize>>) {
        let mut remote = R2::new(&location("https://127.0.0.1:9")).unwrap();
        let (hybrid, classical) = (Arc::<Mutex<usize>>::default(), Arc::default());
        let offer = |makes, asked: &Arc<Mutex<usize>>| {
            Offer::new(
                ureq::Agent::config_builder().build(),
                Fake {
                    makes,
                    asked: asked.clone(),
                },
            )
        };
        remote.hybrid = offer(makes, &hybrid);
        remote.classical = offer(Makes::Refusal, &classical);
        (remote, hybrid, classical)
    }

    #[test]
    fn only_a_refusal_while_connecting_is_a_reason_to_fall_back() {
        let asked = |makes| {
            let (remote, hybrid, classical) = faked(makes);
            assert!(remote.put(b"first", &Condition::Absent).is_err());
            let asked = (*hybrid.lock().unwrap(), *classical.lock().unwrap());
            (asked, remote.key_exchange())
        };
        // The alert of a refused handshake, but on a connection that was
        // made and already carried the request: an ordinary failure.
        assert_eq!(
            asked(Makes::Alerts),
            ((1, 0), Some(KeyExchange::PostQuantum))
        );
        // The same alert in place of a connection: the classical agent is
        // asked, once.
        assert_eq!(asked(Makes::Refusal), ((1, 1), None));
        // A handshake this side gave up on is not the server refusing.
        assert_eq!(asked(Makes::Objection), ((1, 0), None));
    }

    /// A CONNECT proxy on the loopback interface that leads to `target`,
    /// whatever it is asked for, and counts the tunnels it opened.
    fn proxy_to(target: std::net::SocketAddr) -> (ureq::Proxy, Arc<Mutex<usize>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy =
            ureq::Proxy::new(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let tunnels = Arc::<Mutex<usize>>::default();
        let opened = tunnels.clone();
        std::thread::spawn(move || {
            for client in listener.incoming() {
                let Ok(mut client) = client else { break };
                let opened = opened.clone();
                std::thread::spawn(move || {
                    client.set_read_timeout(Some(PATIENCE)).unwrap();
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        let mut byte = [0];
                        if client.read_exact(&mut byte).is_err() {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    assert!(head.starts_with(b"CONNECT "));
                    let mut server = std::net::TcpStream::connect(target).unwrap();
                    server.set_read_timeout(Some(PATIENCE)).unwrap();
                    *opened.lock().unwrap() += 1;
                    client
                        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                        .unwrap();
                    let (mut from_client, mut to_server) =
                        (client.try_clone().unwrap(), server.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = std::io::copy(&mut from_client, &mut to_server);
                        let _ = to_server.shutdown(std::net::Shutdown::Write);
                    });
                    let _ = std::io::copy(&mut server, &mut client);
                    let _ = client.shutdown(std::net::Shutdown::Write);
                });
            }
        });
        (proxy, tunnels)
    }

    #[test]
    fn the_fallback_also_works_through_a_proxy() {
        for (groups, expected) in [
            (NamedGroup::X25519MLKEM768, KeyExchange::PostQuantum),
            (NamedGroup::X25519, KeyExchange::Classical),
        ] {
            let server = serve_tls(&[groups], Manner::Serves);
            let (proxy, tunnels) = proxy_to(server.address);
            let remote = R2::with(
                &location(&server.endpoint),
                &server.roots,
                Duration::from_secs(10),
                Route::Through(proxy),
            )
            .unwrap();
            // Reaching the proxy is a connection too, and a successful
            // one; it must not be taken for the one to the storage.
            assert_eq!(
                remote.put(b"first", &Condition::Absent).unwrap(),
                Put::Stored
            );
            assert_eq!(remote.key_exchange(), Some(expected));
            assert_eq!(count(&server.requests, "put "), 1);
            let refused = usize::from(expected == KeyExchange::Classical);
            assert_eq!(*tunnels.lock().unwrap(), refused + 1);
            assert_eq!(server.connections().len(), refused + 1);
        }

        // A storage that refuses both: reaching the proxy twice is not
        // having reached the storage at all.
        let server = serve_tls(&[NamedGroup::secp384r1], Manner::Serves);
        let (proxy, tunnels) = proxy_to(server.address);
        let remote = R2::with(
            &location(&server.endpoint),
            &server.roots,
            Duration::from_secs(10),
            Route::Through(proxy),
        )
        .unwrap();
        assert!(remote.put(b"first", &Condition::Absent).is_err());
        assert_eq!(remote.key_exchange(), None);
        assert_eq!(*tunnels.lock().unwrap(), 2);
        assert_eq!(server.connections(), [None, None]);
    }

    #[test]
    fn a_handshake_that_stalls_is_no_reason_to_fall_back() {
        let server = serve_tls(&[NamedGroup::X25519MLKEM768], Manner::Stalls);
        let remote = R2::with(
            &location(&server.endpoint),
            &server.roots,
            Duration::from_millis(300),
            Route::Environment,
        )
        .unwrap();
        assert!(remote.get().is_err());
        assert_eq!(remote.key_exchange(), None);
        assert_eq!(server.connections(), [None]);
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
        // Plain HTTP on this machine has no key exchange to report.
        assert_eq!(remote.key_exchange(), None);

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
        let error = format!("{:#}", remote.get().err().unwrap());
        assert!(!error.contains("X-Amz"), "{error}");
        assert!(!error.contains("Signature"), "{error}");
        assert!(!error.contains("AKIA"), "{error}");
    }

    #[test]
    fn plain_http_is_refused_before_anything_is_sent_off_the_machine() {
        assert!(R2::new(&location("http://s3.example.com")).is_err());
        assert!(R2::new(&location("https://s3.example.com")).is_ok());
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
