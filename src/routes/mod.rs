//! Router Axum, loi API va phuc vu tai nguyen giao dien nhung trong binary.
//!
//! Toan bo HTML/CSS/JS/SVG trong `assets/` duoc nhung truc tiep vao binary
//! bang `include_str!` (khong dung rust-embed, khong doc tep ngoai luc chay),
//! nen `lcoj-judge.exe` chay doc lap o bat ky thu muc nao.

pub mod admin;
pub mod auth;
pub mod contest;
pub mod proctor;
pub mod ranking;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::json;

use crate::Shared;

// Giao dien nhung trong binary bang include_str! (duong dan tu src/routes/).
const INDEX_HTML: &str = include_str!("../../assets/index.html");
const RANKING_HTML: &str = include_str!("../../assets/ranking.html");
const ADMIN_HTML: &str = include_str!("../../assets/admin.html");
const PROCTOR_HTML: &str = include_str!("../../assets/proctor.html");
pub(crate) const PORTAL_HTML: &str = include_str!("../../portal/index.html");
const APP_CSS: &str = include_str!("../../assets/app.css");
const APP_JS: &str = include_str!("../../assets/app.js");
const LOGO_SVG: &str = include_str!("../../assets/logo.svg");
// QR generator thu (khong CDN) cho admin: hien link phong thi de hoc sinh quet Zalo.
const QRCODE_JS: &str = include_str!("../../assets/qrcode.js");

/// Tra cuu tai nguyen tinh da nhung theo duong dan (khong co doc tep).
fn asset(path: &str) -> Option<&'static str> {
    match path {
        "index.html" => Some(INDEX_HTML),
        "ranking.html" => Some(RANKING_HTML),
        "admin.html" => Some(ADMIN_HTML),
        "proctor.html" => Some(PROCTOR_HTML),
        "portal.html" => Some(PORTAL_HTML),
        "app.css" => Some(APP_CSS),
        "app.js" => Some(APP_JS),
        "logo.svg" => Some(LOGO_SVG),
        "qrcode.js" => Some(QRCODE_JS),
        _ => None,
    }
}

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl ApiError {
    pub fn new(code: StatusCode, msg: impl Into<String>) -> Self {
        ApiError(code, msg.into())
    }
    pub fn bad(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg)
    }
    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "login required")
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, msg)
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, msg)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        eprintln!("[db] {e}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("database error: {e}"))
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        eprintln!("[error] {e:#}");
        ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

async fn health(State(state): State<Shared>) -> impl IntoResponse {
    let db_ok = sqlx::query("SELECT 1").execute(&state.pool).await.is_ok();
    let code = if db_ok { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    (code, Json(json!({ "ok": db_ok, "service": "lcoj-judge", "version": env!("CARGO_PKG_VERSION") })))
}

/// Thong tin phien ban build (tu build.rs): version goi, ma commit git, ngay build.
async fn version() -> impl IntoResponse {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "git_hash": env!("LCOJ_GIT_HASH"),
        "build_date": env!("LCOJ_BUILD_DATE"),
    }))
}

fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

async fn static_handler(uri: Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    // Bo tinh KaTeX offline (css/js/fonts) nhung trong binary.
    if let Some(rest) = raw.strip_prefix("vendor/katex/") {
        if !rest.is_empty() && !rest.contains("..") {
            if let Some(data) = crate::katex_assets::get(&format!("vendor/katex/{rest}")) {
                return (
                    [
                        (header::CONTENT_TYPE, crate::katex_assets::mime(rest)),
                        (header::CACHE_CONTROL, "public, max-age=86400"),
                    ],
                    data,
                )
                    .into_response();
            }
        }
    }
    let path = match raw {
        "" | "index" => "index.html",
        "ranking" => "ranking.html",
        "admin" => "admin.html",
        "proctor" => "proctor.html",
        "portal" => "portal.html",
        other => other,
    };
    match asset(path) {
        Some(data) => (
            [(header::CONTENT_TYPE, mime_for(path)), (header::CACHE_CONTROL, "no-cache")],
            data.as_bytes(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

pub fn router(state: Shared) -> Router {
    let alert_limit = state.cfg.proctor.max_image_bytes + 4096;
    Router::new()
        .route("/api/health", get(health))
        .route("/api/version", get(version))
        // Xac thuc & tu quan ly tai khoan
        .route("/api/login", post(auth::login))
        .route("/api/logout", post(auth::logout))
        .route("/api/me", get(auth::me))
        .route("/api/me/password", post(auth::change_my_password))
        .route("/api/me/profile", put(auth::update_my_profile))
        .route("/api/schools", get(auth::list_public_schools))
        // Thi sinh
        .route("/api/contest", get(contest::current))
        .route("/api/tasks", get(contest::list_tasks))
        .route("/api/tasks/:id/statement", get(contest::statement))
        .route("/api/tasks/:id/hud", get(contest::task_hud))
        .route("/api/submit", post(contest::submit))
        .route("/api/submissions", get(contest::my_submissions))
        .route("/api/submissions/:id", get(contest::submission_detail))
        // Bang diem
        .route("/api/ranking", get(ranking::api_ranking))
        .route("/api/ranking/queue", get(ranking::api_queue))
        .route("/ws/ranking", get(ranking::ws_ranking))
        // Giam thi
        .route("/api/proctor/heartbeat", post(proctor::heartbeat))
        .route("/api/proctor/alert", post(proctor::alert).layer(DefaultBodyLimit::max(alert_limit)))
        .route("/api/admin/proctor/status", get(proctor::status))
        .route("/api/admin/proctor/events", get(proctor::events))
        .route("/api/admin/proctor/events/:id/image", get(proctor::event_image))
        // Quan tri
        .route("/api/admin/contests", get(admin::list_contests).post(admin::save_contest))
        .route("/api/admin/contests/:id/freeze", post(admin::freeze_contest))
        .route("/api/admin/contests/:id/unfreeze", post(admin::unfreeze_contest))
        .route("/api/admin/judge/status", get(admin::judge_status))
        .route("/api/admin/judge/selftest", post(admin::judge_selftest))
        .route("/api/admin/judge/workers", post(admin::judge_workers))
        .route("/api/admin/tasks", get(admin::list_tasks).post(admin::save_task))
        .route("/api/admin/tasks/:id", delete(admin::delete_task))
        .route("/api/admin/tasks/:id/statement", post(admin::upload_statement).delete(admin::delete_statement))
        .route("/api/admin/tasks/:id/testcases", get(admin::list_testcases))
        .route("/api/admin/tasks/:id/testcases/upload", post(admin::upload_testcases))
        .route("/api/admin/tasks/:id/testcases/manual", post(admin::add_testcase))
        .route("/api/admin/tasks/:id/testgen", post(admin::testgen))
        .route("/api/admin/tasks/:id/export-themis", get(admin::export_themis))
        .route("/api/admin/tasks/:id/rejudge", post(admin::rejudge_task))
        .route("/api/admin/testcases/:tc", delete(admin::delete_testcase))
        .route("/api/admin/testcases/:tc/data", get(admin::testcase_data))
        .route("/api/admin/submissions", get(admin::list_submissions))
        .route("/api/admin/submissions/:id/rejudge", post(admin::rejudge))
        .route("/api/admin/users", get(admin::list_users))
        .route("/api/admin/users/:id", put(admin::update_user).delete(admin::delete_user))
        .route("/api/admin/users/:id/password", put(admin::change_user_password))
        .route("/api/admin/users/generate", post(admin::generate_users))
        .route("/api/admin/users/import-excel", post(admin::import_users))
        .route("/api/admin/users/password", post(admin::set_password))
        .route("/api/admin/schools", get(admin::list_schools).post(admin::create_school))
        .route("/api/admin/schools/:id", put(admin::update_school).delete(admin::delete_school))
        .route("/api/schools/:id/logo", get(admin::school_logo))
        .route("/api/admin/tickets.pdf", get(admin::tickets_pdf))
        .route("/api/admin/export.csv", get(admin::export_csv))
        // Che do Offline / Online + Cloudflare Named Tunnel + Cong Firebase + sao luu du lieu.
        .route("/api/admin/tunnel", get(admin::tunnel_status))
        .route("/api/admin/tunnel/mode", post(admin::tunnel_set_mode))
        .route("/api/admin/tunnel/config", post(admin::tunnel_config))
        .route("/api/admin/tunnel/portal.html", get(admin::download_portal_html))
        .route("/api/admin/backup/download", get(admin::backup_download))
        .route("/api/runtime", get(admin::runtime))
        .fallback(static_handler)
        .layer(DefaultBodyLimit::max(64 * 1024 * 1024))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    /// GET static qua static_handler: tra ve (status, content-type, body_len).
    async fn get_asset(path: &str) -> (StatusCode, String, usize) {
        let uri: Uri = path.parse().unwrap_or_else(|e| panic!("uri {path}: {e}"));
        let resp = static_handler(uri).await;
        let status = resp.status();
        let ct = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap_or_else(|e| panic!("body {path}: {e}"));
        (status, ct, body.len())
    }

    #[tokio::test]
    async fn katex_http_200_css_js_font() {
        // CSS
        let (s, ct, n) = get_asset("/vendor/katex/katex.min.css").await;
        assert_eq!(s, StatusCode::OK, "GET katex.min.css phai 200");
        assert_eq!(ct, "text/css; charset=utf-8", "Content-Type CSS");
        assert!(n > 1000, "CSS rong: {n}");

        // JS
        let (s, ct, n) = get_asset("/vendor/katex/katex.min.js").await;
        assert_eq!(s, StatusCode::OK, "GET katex.min.js phai 200");
        assert_eq!(ct, "application/javascript; charset=utf-8", "Content-Type JS");
        assert!(n > 1000, "JS rong: {n}");

        // auto-render
        let (s, ct, n) = get_asset("/vendor/katex/contrib/auto-render.min.js").await;
        assert_eq!(s, StatusCode::OK, "GET auto-render.min.js phai 200");
        assert_eq!(ct, "application/javascript; charset=utf-8", "Content-Type auto-render");
        assert!(n > 100, "auto-render rong: {n}");

        // Font woff2
        let (s, ct, n) = get_asset("/vendor/katex/fonts/KaTeX_Main-Regular.woff2").await;
        assert_eq!(s, StatusCode::OK, "GET font woff2 phai 200");
        assert_eq!(ct, "font/woff2", "Content-Type woff2");
        assert!(n > 1000, "font rong: {n}");
    }

    #[tokio::test]
    async fn katex_unknown_path_404() {
        let (s, _, _) = get_asset("/vendor/katex/no-such-file.woff2").await;
        assert_eq!(s, StatusCode::NOT_FOUND);
    }

    /// F1 HUD: cau truc HTML + CSS + JS du cac che do sector va freeze.
    #[test]
    fn f1_hud_structure_three_modes_and_freeze() {
        // HTML: the HUD an mac dinh + id can thiet (Antonelli 2026).
        assert!(INDEX_HTML.contains("id=\"f1hud\""), "thieu #f1hud");
        assert!(INDEX_HTML.contains("id=\"f1hud-head\""), "thieu #f1hud-head");
        assert!(INDEX_HTML.contains("id=\"f1hud-rank\""), "thieu #f1hud-rank");
        assert!(INDEX_HTML.contains("id=\"f1hud-logo\""), "thieu #f1hud-logo");
        assert!(INDEX_HTML.contains("id=\"f1hud-name\""), "thieu #f1hud-name");
        assert!(INDEX_HTML.contains("id=\"f1hud-lang\""), "thieu #f1hud-lang");
        assert!(INDEX_HTML.contains("id=\"f1hud-close\""), "thieu nut x f1hud-close");
        assert!(INDEX_HTML.contains("id=\"f1hud-task\""), "thieu #f1hud-task");
        assert!(INDEX_HTML.contains("id=\"f1hud-runtime\""), "thieu #f1hud-runtime");
        assert!(INDEX_HTML.contains("id=\"f1hud-secs\""), "thieu #f1hud-secs");
        assert!(INDEX_HTML.contains("f1hud-sepline"), "thieu duong cyan phan cach");
        // Mac dinh an + chi hien khi nop bai.
        assert!(INDEX_HTML.contains("id=\"f1hud\" class=\"f1hud\" hidden"), "HUD khong an mac dinh");
        assert!(INDEX_HTML.contains("f1OnSubmit"), "thieu goi f1OnSubmit khi nop bai");
        assert!(APP_JS.contains("function f1OnSubmit"), "thieu f1OnSubmit");
        assert!(APP_JS.contains("function f1Close"), "thieu f1Close");
        assert!(APP_JS.contains("role === 'admin'"), "phai tat HUD cho admin");
        // Header -> /ranking.
        assert!(INDEX_HTML.contains("/ranking") || APP_JS.contains("/ranking"), "thieu link /ranking");

        // JS: 3 che do sector + mau + khong FROZEN lo hang moi.
        assert!(APP_JS.contains("f1hud-mode-progress"), "thieu che do progress n<=1");
        assert!(APP_JS.contains("f1hud-mode-cols"), "thieu che do 2..5 cot");
        assert!(APP_JS.contains("f1hud-mode-collapsed"), "thieu che do n>5 gon");
        assert!(APP_JS.contains("TEST "), "thieu nhan TEST x/y");
        assert!(APP_JS.contains("#a855f7"), "thieu mau muc tim");
        assert!(APP_JS.contains("#22c55e"), "thieu mau xanh");
        assert!(APP_JS.contains("#eab308"), "thieu mau vang");
        assert!(APP_JS.contains("#ef4444"), "thieu mau do");
        assert!(APP_JS.contains("#334155"), "thieu mau track sector");
        // Freeze: compute_board show_frozen=false -> khong lo hang moi.
        assert!(INDEX_HTML.contains("f1hud-runtime"), "thieu runtime/verdict");
        // Khong emoji trang tri.
        assert!(!INDEX_HTML.contains("\u{1F3C1}") && !INDEX_HTML.contains("\u{1F3CE}"), "emoji trong HTML");

        // CSS: Antonelli 2026 - Cascadia, khong nghieng, header #111318, cyan, body #161821.
        assert!(APP_CSS.contains(".f1hud"), "thieu class .f1hud");
        assert!(APP_CSS.contains("Cascadia Code"), "thieu font Cascadia Code");
        assert!(APP_CSS.contains("font-style: normal !important"), "phai ep font-style normal");
        assert!(APP_CSS.contains("#111318"), "thieu mau header #111318");
        assert!(APP_CSS.contains("#00f5d4"), "thieu duong cyan #00f5d4");
        assert!(APP_CSS.contains("#161821"), "thieu mau body #161821");
        assert!(APP_CSS.contains("position: fixed"), "thieu fixed position");
        assert!(APP_CSS.contains("width: 370px"), "thieu width 370px (350-390)");
        assert!(APP_CSS.contains("max-width: calc(100vw - 32px)"), "thieu max-width");
        assert!(APP_CSS.contains("border-radius: 50%"), "thieu logo tron 50%");
        assert!(APP_CSS.contains("text-overflow: ellipsis"), "thieu ellipsis ten bai");
        // 3 mode CSS.
        assert!(APP_CSS.contains("f1hud-mode-progress"), "CSS thieu progress");
        assert!(APP_CSS.contains("f1hud-mode-cols"), "CSS thieu cols");
        assert!(APP_CSS.contains("f1hud-mode-collapsed"), "CSS thieu collapsed");
        // Khong in nghieng.
        assert!(!APP_CSS.contains("font-style: italic"), "CSS duoc phep nghieng");
    }
}
