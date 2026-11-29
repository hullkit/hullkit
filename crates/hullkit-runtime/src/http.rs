//! Outgoing HTTP for plugins, gated by `net:` grants.
//!
//! Every request is checked before any connection: the scheme, host and port must match a
//! grant, and the host's addresses are resolved here and filtered, so a name that resolves to a
//! private, loopback or link-local address is refused unless a grant names that exact address.
//! The connection goes only to the addresses that passed, which closes the gap a second DNS
//! lookup would leave (DNS rebinding). `wasi:http` never follows redirects itself: each hop is a
//! new request from the plugin and is checked again.
//!
//! The sending code is adapted from `wasmtime-wasi-http`'s `default_send_request` (Apache-2.0
//! WITH LLVM-exception), changed to connect to vetted addresses, trust the operating system's
//! certificate store, and stop at the plugin's deadline.

use std::future::{Future, poll_fn};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::{Pin, pin};
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::uri::Scheme;
use http::{Request, Response};
use http_body_util::BodyExt as _;
use tokio::net::TcpStream;
use wasmtime_wasi_http::io::TokioIo;
use wasmtime_wasi_http::{Error, RequestOptions, WasiBody, WasiHttpHooks};

use crate::grants::Grants;

/// Checks and sends a plugin's outgoing requests.
pub(crate) struct HttpHooks {
    pub(crate) grants: Grants,
    pub(crate) deadline: Instant,
}

/// Where a checked request may connect.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) tls: bool,
    /// The host is an IP address literal, so its address was named by the grant.
    pub(crate) literal: Option<IpAddr>,
}

/// Checks a request's URI against the grants.
pub(crate) fn check(grants: &Grants, uri: &http::Uri) -> Result<Target, Error> {
    let tls = match uri.scheme() {
        Some(s) if *s == Scheme::HTTPS => true,
        Some(s) if *s == Scheme::HTTP => false,
        _ => return Err(Error::HttpProtocolError),
    };
    let authority = uri.authority().ok_or(Error::HttpRequestUriInvalid)?;
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let port = authority.port_u16().unwrap_or(if tls { 443 } else { 80 });
    if host.is_empty() || !grants.net(tls, &host, port) {
        return Err(Error::HttpRequestDenied);
    }
    let literal = host.parse::<IpAddr>().ok();
    Ok(Target {
        host,
        port,
        tls,
        literal,
    })
}

/// Whether an address is private, loopback, link-local or otherwise not on the public
/// internet. Such addresses are only reached when a grant names them exactly.
pub(crate) fn restricted(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => restricted_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return restricted_v4(v4);
            }
            let segments = v6.segments();
            // NAT64 (64:ff9b::/96) embeds an IPv4 address.
            if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [a, b] = segments[6].to_be_bytes();
                let [c, d] = segments[7].to_be_bytes();
                return restricted_v4(Ipv4Addr::new(a, b, c, d));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segments[0] & 0xfe00) == 0xfc00 // unique local, fc00::/7
                || (segments[0] & 0xffc0) == 0xfe80 // link-local, fe80::/10
                || (segments[0] & 0xffc0) == 0xfec0 // deprecated site-local, fec0::/10
                || v6 == Ipv6Addr::from([0, 0, 0, 0, 0, 0, 0, 1])
        }
    }
}

fn restricted_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // shared address space, 100.64.0.0/10
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking, 198.18.0.0/15
        || a >= 240 // reserved
}

/// The addresses a checked target may connect to.
async fn resolve(target: &Target) -> Result<Vec<SocketAddr>, Error> {
    if let Some(ip) = target.literal {
        return Ok(vec![SocketAddr::new(ip, target.port)]);
    }
    let found: Vec<SocketAddr> = tokio::net::lookup_host((target.host.as_str(), target.port))
        .await
        .map_err(|_| Error::DestinationNotFound)?
        .collect();
    if found.is_empty() {
        return Err(Error::DestinationNotFound);
    }
    let allowed: Vec<SocketAddr> = found
        .into_iter()
        .filter(|addr| !restricted(addr.ip()))
        .collect();
    if allowed.is_empty() {
        return Err(Error::DestinationIpProhibited);
    }
    Ok(allowed)
}

/// The TLS settings, trusting the operating system's certificate store. Loaded once.
fn tls_config() -> Result<Arc<rustls::ClientConfig>, Error> {
    static CONFIG: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            if roots.is_empty() {
                return None;
            }
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .ok()?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Some(Arc::new(config))
        })
        .clone()
        .ok_or(Error::TlsCertificateError)
}

type BoxFuture<T> = Box<dyn Future<Output = T> + Send>;

impl WasiHttpHooks for HttpHooks {
    fn send_request(
        &mut self,
        request: Request<WasiBody>,
        options: Option<RequestOptions>,
        fut: BoxFuture<Result<(), Error>>,
    ) -> BoxFuture<Result<(Response<WasiBody>, BoxFuture<Result<(), Error>>), Error>> {
        // Like the default sender, request-side errors are not reported through `fut`.
        drop(fut);
        let checked = check(&self.grants, request.uri());
        let deadline = self.deadline;
        Box::new(async move { send(request, options, checked?, deadline).await })
    }
}

/// The shorter of the requested timeout and the time left before the plugin's deadline.
fn bounded(requested: Option<Duration>, deadline: Instant) -> Duration {
    let left = deadline.saturating_duration_since(Instant::now());
    requested
        .map_or(left, |r| r.min(left))
        .max(Duration::from_nanos(1))
}

trait Stream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin + 'static {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Sync + Unpin + 'static> Stream for T {}

async fn send(
    mut request: Request<WasiBody>,
    options: Option<RequestOptions>,
    target: Target,
    deadline: Instant,
) -> Result<(Response<WasiBody>, BoxFuture<Result<(), Error>>), Error> {
    let connect_timeout = bounded(options.and_then(|o| o.connect_timeout), deadline);
    let first_byte_timeout = bounded(options.and_then(|o| o.first_byte_timeout), deadline);
    let between_bytes_timeout = bounded(options.and_then(|o| o.between_bytes_timeout), deadline);

    let connect = async {
        let addrs = resolve(&target).await?;
        let tcp = TcpStream::connect(addrs.as_slice())
            .await
            .map_err(Error::Connect)?;
        let stream: Box<dyn Stream> = if target.tls {
            let name = match target.literal {
                Some(ip) => rustls::pki_types::ServerName::from(ip),
                None => rustls::pki_types::ServerName::try_from(target.host.clone())
                    .map_err(|_| Error::HttpRequestUriInvalid)?,
            };
            let connector = tokio_rustls::TlsConnector::from(tls_config()?);
            Box::new(connector.connect(name, tcp).await.map_err(Error::Tls)?)
        } else {
            Box::new(tcp)
        };
        hyper::client::conn::http1::Builder::new()
            .handshake(TokioIo::new(stream))
            .await
            .map_err(Error::from)
    };
    let (mut sender, conn) = tokio::time::timeout(connect_timeout, connect)
        .await
        .map_err(|_| Error::ConnectionTimeout)??;

    // Requests to an origin server carry only the path; the authority went into the connection.
    let path = request
        .uri()
        .path_and_query()
        .map_or_else(|| "/".to_owned(), |p| p.as_str().to_owned());
    *request.uri_mut() = http::Uri::builder()
        .path_and_query(path)
        .build()
        .map_err(|_| Error::HttpRequestUriInvalid)?;

    let send = async move {
        let response = tokio::time::timeout(first_byte_timeout, sender.send_request(request))
            .await
            .map_err(|_| Error::ConnectionReadTimeout)?
            .map_err(Error::from)?;
        let mut timeout = tokio::time::interval(between_bytes_timeout);
        timeout.reset();
        Ok::<_, Error>(response.map(|incoming| IncomingBody { incoming, timeout }.boxed_unsync()))
    };
    let mut send = pin!(send);
    let mut conn = Some(conn);
    // Drive the connection while waiting for the response.
    let response = poll_fn(|cx| match send.as_mut().poll(cx) {
        Poll::Ready(result) => Poll::Ready(result),
        Poll::Pending => {
            let Some(fut) = conn.as_mut() else {
                return Poll::Pending;
            };
            let result = ready!(Pin::new(fut).poll(cx));
            conn = None;
            match result {
                Ok(()) => send.as_mut().poll(cx),
                Err(error) => Poll::Ready(Err(Error::from(error))),
            }
        }
    })
    .await?;
    let io: BoxFuture<Result<(), Error>> = Box::new(async move {
        let Some(conn) = conn else {
            return Ok(());
        };
        conn.await.map_err(|error| {
            if error.is_timeout() {
                Error::HttpResponseTimeout
            } else {
                Error::from(error)
            }
        })
    });
    Ok((response, io))
}

/// A response body that fails when no data arrives for the between-bytes timeout.
struct IncomingBody {
    incoming: hyper::body::Incoming,
    timeout: tokio::time::Interval,
}

impl http_body::Body for IncomingBody {
    type Data = Bytes;
    type Error = Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<http_body::Frame<Self::Data>, Self::Error>>> {
        match Pin::new(&mut self.incoming).poll_frame(cx) {
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Ready(Some(Err(error))) => Poll::Ready(Some(Err(if error.is_timeout() {
                Error::HttpResponseTimeout
            } else {
                Error::from(error)
            }))),
            Poll::Ready(Some(Ok(frame))) => {
                self.timeout.reset();
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Pending => {
                ready!(self.timeout.poll_tick(cx));
                Poll::Ready(Some(Err(Error::ConnectionReadTimeout)))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.incoming.is_end_stream()
    }

    fn size_hint(&self) -> http_body::SizeHint {
        self.incoming.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;

    use super::{Target, check, restricted};
    use crate::grants::Grants;

    #[test]
    fn restricted_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "255.255.255.255",
            "224.0.0.1",
            "198.18.0.1",
            "::1",
            "::",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::a9fe:a9fe",
        ] {
            let parsed: IpAddr = ip.parse().unwrap_or(IpAddr::from([0, 0, 0, 0]));
            assert!(restricted(parsed), "{ip} should be restricted");
        }
        for ip in [
            "1.1.1.1",
            "93.184.216.34",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "100.128.0.1",
        ] {
            let parsed: IpAddr = ip.parse().unwrap_or(IpAddr::from([127, 0, 0, 1]));
            assert!(!restricted(parsed), "{ip} should be allowed");
        }
    }

    #[test]
    fn requests_are_checked_against_grants() {
        let grants = Grants::new(vec![
            "net:api.acme.dev".into(),
            "net:http://127.0.0.1:8080".into(),
        ]);
        let check = |uri: &str| check(&grants, &uri.parse().unwrap_or_default()).ok();
        assert_eq!(
            check("https://API.acme.dev./v1?x=1"),
            Some(Target {
                host: "api.acme.dev".into(),
                port: 443,
                tls: true,
                literal: None
            })
        );
        assert!(check("https://api.acme.dev:444/").is_none());
        assert!(check("http://api.acme.dev/").is_none());
        assert!(check("https://other.dev/").is_none());
        assert!(check("ftp://api.acme.dev/").is_none());
        assert_eq!(
            check("http://127.0.0.1:8080/").and_then(|t| t.literal),
            "127.0.0.1".parse().ok()
        );
        assert!(check("http://localhost:8080/").is_none());
    }
}
