use std::net::{IpAddr, SocketAddr};

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::Response;
use axum::serve::IncomingStream;

#[derive(Clone)]
pub(super) struct Connection {
    local: Option<SocketAddr>,
    remote: SocketAddr,
}

impl Connected<IncomingStream<'_, super::moving::Moving>> for Connection {
    fn connect_info(stream: IncomingStream<'_, super::moving::Moving>) -> Self {
        Self {
            local: stream.io().local_addr().ok(),
            remote: *stream.remote_addr(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Authority {
    host: String,
    port: u16,
}

impl Authority {
    fn parse(value: &str) -> Option<Self> {
        let authority = value.parse::<axum::http::uri::Authority>().ok()?;
        let host = authority.host();
        if host.contains('@') || authority.as_str().contains('@') {
            return None;
        }
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let host = match host.parse::<IpAddr>() {
            Ok(ip) => ip.to_canonical().to_string(),
            Err(_) => host.to_ascii_lowercase(),
        };
        let port = match authority.as_str().strip_prefix(authority.host())? {
            "" => 80,
            suffix => suffix.strip_prefix(':')?.parse().ok()?,
        };
        Some(Self { host, port })
    }

    fn origin(value: &str) -> Option<Self> {
        let uri = value.parse::<Uri>().ok()?;
        if uri.scheme_str() != Some("http")
            || uri
                .path_and_query()
                .is_some_and(|path| path.as_str() != "/")
            || value.ends_with('/')
        {
            return None;
        }
        Self::parse(uri.authority()?.as_str())
    }

    fn loopback(&self) -> bool {
        self.host == "localhost" || self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    fn serves(&self, local: SocketAddr) -> bool {
        self.port == local.port()
            && (self.host == local.ip().to_canonical().to_string()
                || (self.host == "localhost" && local.ip().to_canonical().is_loopback()))
    }
}

#[derive(Clone, Default)]
pub(super) struct Guard {
    dev_origin: Option<Authority>,
}

impl Guard {
    pub(super) fn from_env() -> anyhow::Result<Self> {
        let value = match std::env::var("LIVEMIX_DEV_ORIGIN") {
            Ok(value) => value,
            Err(std::env::VarError::NotPresent) => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let origin = Authority::origin(&value)
            .filter(Authority::loopback)
            .ok_or_else(|| anyhow::anyhow!("LIVEMIX_DEV_ORIGIN must be an HTTP loopback origin, for example http://localhost:8080"))?;
        Ok(Self {
            dev_origin: Some(origin),
        })
    }

    fn allows(&self, headers: &HeaderMap, connection: &Connection) -> bool {
        let Some(local) = connection.local else {
            return false;
        };
        let Some(host) = single(headers, header::HOST).and_then(Authority::parse) else {
            return false;
        };
        // A proxy's headers do not prove where the browser came from. Development
        // opts into one local origin, and only on local TCP connections.
        let dev = self.dev_origin.as_ref().filter(|_| {
            local.ip().to_canonical().is_loopback()
                && connection.remote.ip().to_canonical().is_loopback()
        });
        let origin = if headers.contains_key(header::ORIGIN) {
            let Some(origin) = single(headers, header::ORIGIN).and_then(Authority::origin) else {
                return false;
            };
            Some(origin)
        } else {
            None
        };
        let dev_request = dev.is_some() && dev == origin.as_ref();
        // The dev server's WebSocket proxy omits the backend port from Host.
        let proxy_host = dev_request
            && (dev == Some(&host)
                || (host.port == 80
                    && Authority {
                        port: local.port(),
                        ..host.clone()
                    }
                    .serves(local)));
        if !host.serves(local) && !proxy_host {
            return false;
        }
        origin.is_none() || origin.as_ref() == Some(&host) || dev_request
    }
}

fn single(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

pub(super) async fn check(
    State(guard): State<Guard>,
    ConnectInfo(connection): ConnectInfo<Connection>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !guard.allows(request.headers(), &connection) {
        return Err(StatusCode::FORBIDDEN);
    }
    request
        .extensions_mut()
        .insert(ConnectInfo(connection.remote));
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(local: &str) -> Connection {
        Connection {
            local: Some(local.parse().unwrap()),
            remote: "127.0.0.1:1234".parse().unwrap(),
        }
    }

    fn headers(host: &str, origin: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, host.parse().unwrap());
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().unwrap());
        }
        headers
    }

    #[test]
    fn browser_origin_and_host_must_match_the_socket() {
        let guard = Guard::default();
        let local = connection("127.0.0.1:8140");
        assert!(guard.allows(
            &headers("localhost:8140", Some("http://localhost:8140")),
            &local
        ));
        assert!(guard.allows(&headers("127.0.0.1:8140", None), &local));
        for origin in [
            "http://evil.example",
            "null",
            "https://localhost:8140",
            "http://localhost:8141",
            "http://localhost:8140/path",
            "http://localhost:8140/",
            "http://localhost:8140?x",
            "http://user@localhost:8140",
            "http://localhost:8140 http://evil.example",
        ] {
            assert!(
                !guard.allows(&headers("localhost:8140", Some(origin)), &local),
                "{origin}"
            );
        }
        for host in [
            "evil.example:8140",
            "localhost:8141",
            "localhost",
            "user@localhost:8140",
            "localhost:99999",
        ] {
            assert!(!guard.allows(&headers(host, None), &local), "{host}");
        }
        let mut forged = headers("evil.example:8140", Some("http://evil.example:8140"));
        forged.insert("x-forwarded-host", "localhost:8140".parse().unwrap());
        forged.insert(
            "forwarded",
            "host=localhost:8140;proto=http".parse().unwrap(),
        );
        assert!(!guard.allows(&forged, &local));
        let mut duplicate = headers("localhost:8140", Some("http://localhost:8140"));
        duplicate.append(header::ORIGIN, "http://evil.example".parse().unwrap());
        assert!(!guard.allows(&duplicate, &local));
        assert!(!guard.allows(&HeaderMap::new(), &local));
    }

    #[test]
    fn lan_ipv6_and_new_ports_use_the_accepted_socket() {
        let guard = Guard::default();
        for (local, host, origin) in [
            (
                "192.168.1.20:8140",
                "192.168.1.20:8140",
                "http://192.168.1.20:8140",
            ),
            ("[::1]:8140", "[::1]:8140", "http://[::1]:8140"),
            ("[fd00::1]:8140", "[fd00::1]:8140", "http://[fd00::1]:8140"),
            (
                "[::ffff:127.0.0.1]:8140",
                "127.0.0.1:8140",
                "http://127.0.0.1:8140",
            ),
            ("127.0.0.1:80", "localhost", "http://localhost"),
        ] {
            assert!(guard.allows(&headers(host, Some(origin)), &connection(local)));
        }
        assert!(!guard.allows(
            &headers("localhost:8140", None),
            &connection("192.168.1.20:8140")
        ));
        let old = headers("localhost:8140", Some("http://localhost:8140"));
        assert!(!guard.allows(&old, &connection("127.0.0.1:8141")));
        assert!(guard.allows(
            &headers("localhost:8141", Some("http://localhost:8141")),
            &connection("127.0.0.1:8141")
        ));
    }

    #[test]
    fn development_proxy_requires_explicit_local_origin() {
        let request = headers("localhost:8140", Some("http://localhost:8080"));
        let local = connection("127.0.0.1:8140");
        assert!(!Guard::default().allows(&request, &local));
        let guard = Guard {
            dev_origin: Authority::origin("http://localhost:8080"),
        };
        assert!(guard.allows(&request, &local));
        assert!(guard.allows(&headers("localhost", Some("http://localhost:8080")), &local));
        assert!(!guard.allows(&headers("localhost", Some("http://evil.example")), &local));
        assert!(!guard.allows(&headers("localhost", None), &local));
        assert!(!guard.allows(
            &headers("localhost:8141", Some("http://localhost:8080")),
            &local
        ));
        assert!(guard.allows(
            &headers("localhost:8080", Some("http://localhost:8080")),
            &local
        ));
        assert!(!guard.allows(
            &headers("localhost:8080", Some("http://evil.example")),
            &local
        ));
        assert!(!guard.allows(
            &headers("evil.example", Some("http://localhost:8080")),
            &local
        ));
        assert!(!guard.allows(
            &request,
            &Connection {
                remote: "192.168.1.2:1234".parse().unwrap(),
                ..local
            }
        ));
    }

    async fn request(address: SocketAddr, path: &str, origin: Option<&str>, host: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
        let method = if path == "/tracks/import" {
            "POST"
        } else {
            "GET"
        };
        let mut request =
            format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: 0\r\n");
        if matches!(path, "/ws" | "/peer") {
            request.push_str("Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n");
        } else {
            request.push_str("Connection: close\r\n");
        }
        if let Some(origin) = origin {
            request.push_str(&format!("Origin: {origin}\r\n"));
        }
        request.push_str("\r\n");
        socket.write_all(request.as_bytes()).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut response = Vec::new();
            while !response.ends_with(b"\r\n\r\n") {
                response.push(socket.read_u8().await.unwrap());
            }
            String::from_utf8(response).unwrap()
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn application_routes_refuse_foreign_browsers_and_accept_native_peers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let root = tempfile::tempdir().unwrap();
        let db = crate::Db::open(root.path().join("desk.db")).unwrap();
        let app = crate::testing::application(listener, db).without_audio();
        let server = tokio::spawn(app.run());
        let host = address.to_string();
        let origin = format!("http://{host}");
        for path in ["/ws", "/tracks/export", "/tracks/import", "/peer"] {
            let foreign = request(address, path, Some("http://evil.example"), &host).await;
            assert!(foreign.starts_with("HTTP/1.1 403"), "{path}: {foreign}");
            let rebound = request(address, path, Some("http://evil.example"), "evil.example").await;
            assert!(rebound.starts_with("HTTP/1.1 403"), "{path}: {rebound}");
            let own = request(address, path, Some(&origin), &host).await;
            assert!(!own.starts_with("HTTP/1.1 403"), "{path}: {own}");
            assert!(
                !own.to_ascii_lowercase()
                    .contains("access-control-allow-origin")
            );
            if matches!(path, "/ws" | "/peer") {
                assert!(own.starts_with("HTTP/1.1 101"), "{path}: {own}");
            }
        }
        let peer = request(address, "/peer", None, &host).await;
        assert!(peer.starts_with("HTTP/1.1 101"), "{peer}");
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }

    #[tokio::test]
    async fn request_guard_follows_a_moving_listener() {
        use super::super::moving::{Moving, Serving};
        let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
        let first = SocketAddr::from(([127, 0, 0, 1], listener.local_addr().unwrap().port()));
        let (asked, wanted) = tokio::sync::watch::channel(None);
        let (serving, mut reading) = tokio::sync::watch::channel(Serving {
            address: first.to_string(),
            bind: None,
        });
        let router = axum::Router::new()
            .route(
                "/",
                axum::routing::get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move {
                    assert!(peer.ip().is_loopback());
                    StatusCode::OK
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                Guard::default(),
                check,
            ));
        let server = tokio::spawn(async move {
            axum::serve(
                Moving::new(listener, wanted, serving),
                router.into_make_service_with_connect_info::<Connection>(),
            )
            .await
            .unwrap();
        });
        let response = request(
            first,
            "/",
            Some(&format!("http://{first}")),
            &first.to_string(),
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        asked.send_replace(Some(api::Bind {
            host: "127.0.0.1".into(),
            port: 0,
        }));
        tokio::time::timeout(std::time::Duration::from_secs(5), reading.changed())
            .await
            .unwrap()
            .unwrap();
        let second: SocketAddr = reading.borrow().address.parse().unwrap();
        let response = request(
            second,
            "/",
            Some(&format!("http://{second}")),
            &second.to_string(),
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        let stale = request(
            second,
            "/",
            Some(&format!("http://{first}")),
            &first.to_string(),
        )
        .await;
        assert!(stale.starts_with("HTTP/1.1 403"), "{stale}");
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
    }
}
