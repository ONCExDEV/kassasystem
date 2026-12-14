//! Local network server for the phone app: serves the web page and a small
//! REST/WebSocket API on top of the same data layer as the interface.
//!
//! Phones only allow camera access over https; see `certificate.rs`.
use crate::catalog::Product;
use crate::certificate::Authority;
use crate::db::{e2s, Db, Res, SharedDb};
use crate::i18n::{language, tr};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use tokio::sync::{broadcast, oneshot};

const DEFAULT_PORT: u16 = 3939;

/// Answer to a barcode from a phone: the product, or a status with the reason.
pub type Scanned = Result<Value, (u16, String)>;

/// Tells phones and the interface that something changed.
#[derive(Clone)]
pub struct Hub {
    tx: broadcast::Sender<String>,
    ui: Arc<dyn Fn(&'static str) + Send + Sync>,
    scan: Arc<dyn Fn(String, oneshot::Sender<Scanned>) + Send + Sync>,
}

impl Hub {
    pub fn new(
        ui: impl Fn(&'static str) + Send + Sync + 'static,
        scan: impl Fn(String, oneshot::Sender<Scanned>) + Send + Sync + 'static,
    ) -> Self {
        Hub { tx: broadcast::channel(64).0, ui: Arc::new(ui), scan: Arc::new(scan) }
    }

    /// Changes made on this computer.
    pub fn tell_phones(&self, kind: &str, payload: Value) {
        let _ = self.tx.send(json!({ "type": kind, "payload": payload }).to_string());
    }

    /// Changes made on a phone.
    fn tell_all(&self, kind: &'static str, payload: Value) {
        self.tell_phones(kind, payload);
        (self.ui)(kind);
    }
}

#[derive(Clone)]
struct App {
    db: SharedDb,
    hub: Hub,
    authority: Arc<Authority>,
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<String> for ApiError {
    fn from(e: String) -> Self {
        ApiError(StatusCode::BAD_REQUEST, e)
    }
}

type Api = Result<Json<Value>, ApiError>;

fn out(v: impl serde::Serialize) -> Api {
    Ok(Json(serde_json::to_value(v).map_err(e2s)?))
}

/// Starts in the background and returns the port.
pub fn start(db: SharedDb, hub: Hub) -> Res<u16> {
    let dir = db.lock().dir.join("mobile-cert");
    let authority = Arc::new(Authority::load(&dir)?);
    for old in ["cert.pem", "key.pem"] {
        let _ = std::fs::remove_file(dir.join(old)); // from before version 1.0.2
    }
    let mut known = addresses();
    let (cert, key) = authority.issue(&known)?;
    #[allow(deprecated)] // only a notice about post-quantum keys; ring still runs on Windows 7
    let _ = rustls::crypto::ring::default_provider().install_default();
    let listener = (DEFAULT_PORT..=DEFAULT_PORT + 10)
        .find_map(|p| TcpListener::bind((Ipv4Addr::UNSPECIFIED, p)).ok())
        .ok_or("no free port")?;
    let port = listener.local_addr().map_err(e2s)?.port();
    listener.set_nonblocking(true).map_err(e2s)?;
    let app = router(App { db, hub, authority: authority.clone() });
    std::thread::Builder::new()
        .name("phone-server".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            rt.block_on(async move {
                let r = async {
                    let tls = axum_server::tls_rustls::RustlsConfig::from_pem(cert, key).await.map_err(e2s)?;
                    let live = tls.clone();
                    tokio::spawn(async move {
                        let mut made = std::time::Instant::now();
                        loop {
                            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                            let now = addresses();
                            if now == known && made.elapsed().as_secs() < 30 * 24 * 3600 {
                                continue;
                            }
                            if let Ok((cert, key)) = authority.issue(&now) {
                                if live.reload_from_pem(cert, key).await.is_ok() {
                                    (known, made) = (now, std::time::Instant::now());
                                }
                            }
                        }
                    });
                    axum_server::from_tcp_rustls(listener, tls)
                        .map_err(e2s)?
                        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
                        .await
                        .map_err(e2s)
                }
                .await;
                if let Err::<(), String>(e) = r {
                    eprintln!("phone server: {e}");
                }
            });
        })
        .map_err(e2s)?;
    crate::mdns::start();
    Ok(port)
}

/// Every IPv4 address of this computer, in a fixed order.
pub fn addresses() -> Vec<Ipv4Addr> {
    let mut list: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .into_iter()
        .flatten()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if !ip.is_loopback() => Some(ip),
            _ => None,
        })
        .collect();
    list.sort();
    list.dedup();
    list
}

/// Address on which phones on the same network can reach this computer.
pub fn local_ip() -> IpAddr {
    // Connecting a UDP socket sends nothing; it only asks Windows for the route.
    let routed = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()))
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified());
    routed
        .or_else(|| {
            if_addrs::get_if_addrs().ok()?.into_iter().filter(|i| !i.is_loopback()).map(|i| i.ip()).find(IpAddr::is_ipv4)
        })
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

macro_rules! file {
    ($kind:expr, $path:expr) => {
        // Always ask again, or a phone keeps the old page after an update.
        get(|| async { ([(header::CONTENT_TYPE, $kind), (header::CACHE_CONTROL, "no-cache")], include_bytes!(concat!("../mobile/", $path)).as_slice()) })
    };
}

fn router(app: App) -> Router {
    let api = Router::new()
        .route("/categories", get(|State(a): State<App>| async move { out(a.db.lock().categories()?) }))
        .route("/suppliers", get(|State(a): State<App>| async move { out(a.db.lock().suppliers()?) }))
        .route("/fields", get(fields))
        .route("/products", get(|State(a): State<App>| async move { out(a.db.lock().products()?) }).post(create_product))
        .route("/products/barcode/{code}", get(by_barcode))
        .route("/products/{id}", put(update_product).delete(delete_product))
        .route("/scan-sessions", get(|State(a): State<App>| async move { out(a.db.lock().sessions()?) }).post(create_session))
        .route("/scan-sessions/{id}/pause", post(|s: State<App>, p: Path<i64>| set_status(s, p, "paused")))
        .route("/scan-sessions/{id}/resume", post(|s: State<App>, p: Path<i64>| set_status(s, p, "active")))
        .route("/scan-sessions/{id}/stop", post(|s: State<App>, p: Path<i64>| set_status(s, p, "stopped")))
        .route("/scan-sessions/{id}/products", post(add_to_session))
        .route("/scan-sessions/{id}", axum::routing::delete(delete_session))
        .layer(from_fn_with_state(app.clone(), auth));
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        .route("/scan", get(|State(a): State<App>| async move { page(&a, "scan") }))
        .route("/api/scan", get(scan_check).post(scan))
        .route("/css/mobile.css", file!("text/css", "css/mobile.css"))
        .route("/js/mobile.js", file!("text/javascript", "js/mobile.js"))
        .route("/js/scanner.js", file!("text/javascript", "js/scanner.js"))
        .route("/js/i18n.js", file!("text/javascript", "js/i18n.js"))
        .route("/js/vendor/zxing_reader.js", file!("text/javascript", "js/vendor/zxing_reader.js"))
        .route("/js/vendor/zxing_reader.wasm", get(scanner))
        .route("/manifest.json", get(manifest))
        .route("/icon.svg", file!("image/svg+xml", "icon.svg"))
        .route("/icon.png", file!("image/png", "icon.png"))
        .route("/kassa.crt", get(authority_file))
        .route("/hello", get(hello))
        .nest("/api", api)
        .with_state(app)
}

/// Nearly 1 MB, so phones keep it; the page asks for it with the version added.
async fn scanner() -> impl IntoResponse {
    let keep = "public, max-age=31536000, immutable";
    ([(header::CONTENT_TYPE, "application/wasm"), (header::CACHE_CONTROL, keep)], include_bytes!("../mobile/js/vendor/zxing_reader.wasm").as_slice())
}

/// An icon on the home screen opens with the pairing included, because some
/// phones give it a storage of its own.
async fn manifest(Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let token = q.get("token").filter(|t| t.chars().all(|c| c.is_ascii_alphanumeric())).cloned().unwrap_or_default();
    let (name, path) = if q.get("app").is_some_and(|a| a == "scan") { ("KASSA Scan", "/scan") } else { ("KASSA", "/") };
    Json(json!({
        "name": name,
        "short_name": name,
        "start_url": if token.is_empty() { path.to_string() } else { format!("{path}?token={token}") },
        // In the browser itself: there the phone remembers the camera permission.
        "display": "browser",
        "background_color": "#f5f6f9",
        "theme_color": "#3763f4",
        "icons": [
            { "src": "icon.svg", "sizes": "any", "type": "image/svg+xml" },
            { "src": "icon.png", "sizes": "256x256", "type": "image/png" }
        ]
    }))
}

/// What a phone installs to trust this register.
async fn authority_file(State(a): State<App>) -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (headers, a.authority.der.clone())
}

/// Lets the page find out whether kassa.local is this same register.
async fn hello(State(a): State<App>) -> impl IntoResponse {
    let headers = [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"), (header::CACHE_CONTROL, "no-store")];
    (headers, Json(json!({ "name": a.authority.name() })))
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    /// Sees and changes products.
    All,
    /// Only sends barcodes to the register.
    Scan,
}

fn access(db: &SharedDb, token: &str) -> Option<Access> {
    let db = db.lock();
    if !token.is_empty() && db.sync_token().ok().as_deref() == Some(token) {
        Some(Access::All)
    } else {
        db.is_scan_token(token).then_some(Access::Scan)
    }
}

fn bearer(headers: &HeaderMap) -> &str {
    headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).and_then(|h| h.strip_prefix("Bearer ")).unwrap_or("")
}

/// Lets the scan app find out whether it may scan.
async fn scan_check(State(a): State<App>, headers: HeaderMap) -> Api {
    match access(&a.db, bearer(&headers)) {
        Some(_) => out(json!({ "ok": true })),
        None => Err(ApiError(StatusCode::UNAUTHORIZED, tr("Invalid or missing token"))),
    }
}

/// A barcode for the cart of the register.
async fn scan(State(a): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Api {
    let _ = scan_check(State(a.clone()), headers).await?;
    let code = body.get("code").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let (tx, rx) = oneshot::channel();
    (a.hub.scan)(code, tx);
    match tokio::time::timeout(std::time::Duration::from_secs(5), rx).await {
        Ok(Ok(Ok(v))) => out(v),
        Ok(Ok(Err((status, e)))) => Err(ApiError(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), e)),
        _ => Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, tr("The register does not answer"))),
    }
}

async fn auth(State(a): State<App>, req: Request, next: Next) -> Response {
    if access(&a.db, bearer(req.headers())) != Some(Access::All) {
        return ApiError(StatusCode::UNAUTHORIZED, tr("Invalid or missing token")).into_response();
    }
    next.run(req).await
}

/// The page itself, or the live connection when a WebSocket is asked for.
async fn index(
    State(a): State<App>,
    Query(q): Query<HashMap<String, String>>,
    ws: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    match ws {
        Ok(ws) => {
            let token = q.get("token").cloned().unwrap_or_default();
            let Some(kind) = access(&a.db, &token) else { return StatusCode::UNAUTHORIZED.into_response() };
            ws.on_upgrade(move |s| live(s, a, token, kind))
        }
        Err(_) => page(&a, "products"),
    }
}

/// `name` is "products" for the whole app or "scan" for only the scanner.
fn page(a: &App, name: &str) -> Response {
    let page = include_str!("../mobile/index.html")
        .replace("<html lang=\"en\">", &format!("<html lang=\"{}\">", language()))
        .replace("{app}", name)
        .replace("{version}", crate::update::VERSION)
        .replace("{authority}", &a.authority.name());
    ([(header::CACHE_CONTROL, "no-cache")], Html(page)).into_response()
}

async fn live(mut socket: WebSocket, a: App, token: String, kind: Access) {
    let mut rx = a.hub.tx.subscribe();
    loop {
        tokio::select! {
            change = rx.recv() => {
                // A renewed token disconnects phones that were paired before.
                let valid = access(&a.db, &token) == Some(kind);
                match change {
                    // The scan app gets no data, only a line that stays open.
                    Ok(_) if valid && kind == Access::Scan => {}
                    Ok(text) if valid => if socket.send(Message::Text(text.into())).await.is_err() { break },
                    Err(broadcast::error::RecvError::Lagged(_)) if valid => {}
                    _ => break,
                }
            }
            msg = socket.recv() => if !matches!(msg, Some(Ok(_))) { break },
        }
    }
}

/// Which parts of a product the phone shows; chosen in the settings.
async fn fields(State(a): State<App>) -> Json<Value> {
    let settings = a.db.lock().settings();
    let on = |k: &str| settings.get(&format!("phone_show_{k}")).map(String::as_str) != Some("0");
    Json(json!({
        "category": on("category"),
        "stock": on("stock"),
        // Without stock there is nothing to warn about.
        "low_stock": on("stock") && on("low_stock"),
        "supplier": on("supplier"),
    }))
}

async fn by_barcode(State(a): State<App>, Path(code): Path<String>) -> Api {
    match a.db.lock().product_by_barcode(&code)? {
        Some(p) => out(p),
        None => Err(ApiError(StatusCode::NOT_FOUND, tr("Product not found"))),
    }
}

async fn create_product(State(a): State<App>, Json(body): Json<Value>) -> Api {
    let saved = a.db.lock().save_product(&Product::from_json(&body)?)?;
    a.hub.tell_all("products", json!(saved));
    out(saved)
}

async fn update_product(State(a): State<App>, Path(id): Path<i64>, Json(body): Json<Value>) -> Api {
    let saved = {
        let db: &Db = &a.db.lock();
        let old = db.product(id)?.ok_or_else(|| tr("This item no longer exists"))?;
        // The phone does not know about the tile colour, so keep it.
        db.save_product(&Product { id, color: old.color, ..Product::from_json(&body)? })?
    };
    a.hub.tell_all("products", json!(saved));
    out(saved)
}

async fn delete_product(State(a): State<App>, Path(id): Path<i64>) -> Api {
    a.db.lock().delete_product(id)?;
    a.hub.tell_all("products", json!({ "deletedId": id }));
    out(json!({ "ok": true }))
}

async fn create_session(State(a): State<App>, Json(body): Json<Value>) -> Api {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err(tr("Enter a name").into());
    }
    let s = a.db.lock().create_session(&name)?;
    a.hub.tell_all("scanSessions", json!(s));
    out(s)
}

async fn set_status(State(a): State<App>, Path(id): Path<i64>, status: &'static str) -> Api {
    let s = a.db.lock().set_session_status(id, status)?;
    a.hub.tell_all("scanSessions", json!(s));
    out(s)
}

async fn add_to_session(State(a): State<App>, Path(id): Path<i64>, Json(body): Json<Value>) -> Api {
    let product = body.get("product_id").and_then(Value::as_i64).ok_or_else(|| tr("Product not found"))?;
    a.db.lock().session_add(id, &[product])?;
    a.hub.tell_all("scanSessions", json!({ "touchedSessionId": id }));
    out(json!({ "ok": true }))
}

async fn delete_session(State(a): State<App>, Path(id): Path<i64>) -> Api {
    a.db.lock().delete_session(id)?;
    a.hub.tell_all("scanSessions", json!({ "deletedId": id }));
    out(json!({ "ok": true }))
}
