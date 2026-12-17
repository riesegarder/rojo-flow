//! rojo-flow additions to the web server, kept in one module so merging
//! upstream Rojo stays easy.
//!
//! - Only the rojo-flow plugin may use `/api`: it marks every request with the
//!   `Rojo-Flow: 1` header (or `?flow=1` on the WebSocket URL, where Studio
//!   can't set headers). Stock Rojo plugins get a 403, so they never sync a
//!   place that flow already syncs.
//! - Every rojo-flow server tries to own the discovery port and serve flow's
//!   places file there, so the plugin can find the port for its place. Servers
//!   that lose the race retry, so discovery survives the owner exiting.

use std::{
    env,
    net::{Ipv4Addr, SocketAddr, TcpListener},
    path::PathBuf,
    thread,
    time::Duration,
};

use hyper::{
    service::{make_service_fn, service_fn},
    Body, Method, Request, Response, Server, StatusCode,
};
use serde_json::Value;

use super::{
    interface::ErrorResponse,
    origin,
    util::{json, msgpack},
};

/// rojo-flow's own version, separate from the Rojo version it's built on.
pub const ROJO_FLOW_VERSION: &str = include_str!("../../plugin/FlowVersion.txt");

pub const DISCOVERY_PORT: u16 = 34870;
const DISCOVERY_RETRY: Duration = Duration::from_secs(5);

const FLOW_HEADER: &str = "rojo-flow";
const FLOW_QUERY: &str = "flow=1";

/// Returns a 403 for `/api` requests that don't come from the rojo-flow plugin.
pub fn reject_non_flow_client(request: &Request<Body>) -> Option<Response<Body>> {
    if is_flow_client(request) {
        return None;
    }

    Some(msgpack(
        ErrorResponse::forbidden(
            "This server is run by flow for the rojo-flow plugin. \
             Use `rojo serve` to sync with the regular Rojo plugin.",
        ),
        StatusCode::FORBIDDEN,
    ))
}

fn is_flow_client(request: &Request<Body>) -> bool {
    let has_header = request
        .headers()
        .get(FLOW_HEADER)
        .is_some_and(|value| value.as_bytes() == b"1");

    let has_query = request
        .uri()
        .query()
        .is_some_and(|query| query.split('&').any(|pair| pair == FLOW_QUERY));

    has_header || has_query
}

/// `~/.flow/places.json`, or `FLOW_PLACES_FILE` when set (used by tests).
fn places_file() -> Option<PathBuf> {
    if let Some(path) = env::var_os("FLOW_PLACES_FILE") {
        return Some(PathBuf::from(path));
    }

    let home = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".flow").join("places.json"))
}

/// Flow's places file as JSON: `{"<placeId>": {"port": ..., ...}, ...}`. A
/// missing or unreadable file means no flow places, not an error: flow may
/// simply have nothing served yet.
fn read_places() -> Value {
    let Some(path) = places_file() else {
        return Value::Object(Default::default());
    };

    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|err| {
            log::warn!("Ignoring unreadable {}: {}", path.display(), err);
            Value::Object(Default::default())
        }),
        Err(_) => Value::Object(Default::default()),
    }
}

async fn discovery_call(request: Request<Body>) -> Response<Body> {
    let allowed = origin::allowed_hosts(Ipv4Addr::LOCALHOST.into(), DISCOVERY_PORT, &[]);
    if let Some(response) = origin::check_request_origin(&request, allowed.as_ref()) {
        return response;
    }

    match (request.method(), request.uri().path()) {
        (&Method::GET, "/flow/places") => json(
            serde_json::json!({
                "rojoFlow": ROJO_FLOW_VERSION,
                "places": read_places(),
            }),
            StatusCode::OK,
        ),
        _ => json(
            serde_json::json!({ "error": "not found" }),
            StatusCode::NOT_FOUND,
        ),
    }
}

/// Serves discovery on `listener` until the server fails.
fn serve_discovery(listener: TcpListener) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    rt.block_on(async move {
        let make_service = make_service_fn(|_| async {
            Ok::<_, std::convert::Infallible>(service_fn(|request| async {
                Ok::<_, std::convert::Infallible>(discovery_call(request).await)
            }))
        });

        Server::from_tcp(listener)?.serve(make_service).await?;
        Ok(())
    })
}

/// Starts a background thread that keeps trying to own the discovery port.
pub fn spawn_discovery() {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, DISCOVERY_PORT));

    let spawned = thread::Builder::new()
        .name("rojo-flow-discovery".to_owned())
        .spawn(move || loop {
            if let Ok(listener) = TcpListener::bind(address) {
                log::debug!("Serving rojo-flow discovery on {address}");

                if let Err(err) = listener
                    .set_nonblocking(true)
                    .map_err(anyhow::Error::from)
                    .and_then(|()| serve_discovery(listener))
                {
                    log::warn!("rojo-flow discovery on {address} stopped: {err:#}");
                }
            }

            thread::sleep(DISCOVERY_RETRY);
        });

    if let Err(err) = spawned {
        log::warn!("Could not start rojo-flow discovery: {err}");
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn request(uri: &str, header: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder().uri(uri);
        if let Some(value) = header {
            builder = builder.header("Rojo-Flow", value);
        }
        builder.body(Body::empty()).unwrap()
    }

    #[test]
    fn version_has_no_whitespace() {
        assert_eq!(ROJO_FLOW_VERSION, ROJO_FLOW_VERSION.trim());
        assert!(!ROJO_FLOW_VERSION.is_empty());
    }

    #[test]
    fn accepts_flow_header() {
        assert!(reject_non_flow_client(&request("/api/rojo", Some("1"))).is_none());
    }

    #[test]
    fn accepts_flow_query() {
        assert!(reject_non_flow_client(&request("/api/socket/0?flow=1", None)).is_none());
        assert!(reject_non_flow_client(&request("/api/socket/0?a=b&flow=1", None)).is_none());
    }

    #[test]
    fn rejects_stock_plugin() {
        let response = reject_non_flow_client(&request("/api/rojo", None)).unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    fn discover(host: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri("/flow/places")
            .header("host", host)
            .body(Body::empty())
            .unwrap();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let response = rt.block_on(discovery_call(request));
        let status = response.status();
        let body = rt
            .block_on(hyper::body::to_bytes(response.into_body()))
            .unwrap();

        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    // One test owns FLOW_PLACES_FILE, so parallel tests can't race on it.
    #[test]
    fn discovery_serves_places_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("places.json");
        env::set_var("FLOW_PLACES_FILE", &path);

        let host = format!("127.0.0.1:{DISCOVERY_PORT}");

        // No file yet: flow serves nothing, which is not an error.
        let (status, body) = discover(&host);
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["places"], serde_json::json!({}));
        assert_eq!(body["rojoFlow"], ROJO_FLOW_VERSION);

        std::fs::write(&path, r#"{"123": {"port": 34873, "slot": "s1"}}"#).unwrap();
        let (_, body) = discover(&host);
        assert_eq!(body["places"]["123"]["port"], 34873);

        // A corrupt file reads as empty instead of failing the plugin's lookup.
        std::fs::write(&path, "{not json").unwrap();
        let (_, body) = discover(&host);
        assert_eq!(body["places"], serde_json::json!({}));

        // The plugin asks by hostname: Studio refuses plugin HTTP to IP literals.
        let (status, body) = discover(&format!("localhost:{DISCOVERY_PORT}"));
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["places"], serde_json::json!({}));

        // DNS rebinding: a foreign Host never sees the places.
        let (status, _) = discover("evil.com");
        assert_eq!(status, StatusCode::NOT_FOUND);

        env::remove_var("FLOW_PLACES_FILE");
    }

    #[test]
    fn rejects_wrong_marker() {
        assert!(reject_non_flow_client(&request("/api/rojo", Some("0"))).is_some());
        assert!(reject_non_flow_client(&request("/api/rojo?flow=10", None)).is_some());
    }
}
