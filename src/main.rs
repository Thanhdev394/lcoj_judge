//! LCOJ-Judge: Online Judge dong goi thanh mot tep thuc thi duy nhat.
//!
//! Khoi dong: doc cau hinh -> ket noi MariaDB/MySQL (tu tao DB + migration) -> worker cham bai -> Axum server.

mod config;
mod db;
mod judge;
mod models;
mod routes;
mod sandbox;
mod teacher_tools;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use sqlx::MySqlPool;
use tokio::sync::{broadcast, mpsc};

pub struct AppState {
    pub pool: MySqlPool,
    pub cfg: config::Config,
    /// Kenh phat su kien trang thai bai nop toi WebSocket.
    pub events: broadcast::Sender<String>,
    /// Hang doi id bai nop can cham.
    pub queue: mpsc::UnboundedSender<i64>,
    pub sessions: Mutex<HashMap<String, routes::auth::SessionInfo>>,
}

pub type Shared = Arc<AppState>;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("LCOJ-Judge v{}", env!("CARGO_PKG_VERSION"));
    let cfg = config::load()?;
    let pool = db::connect(&cfg.database).await?;
    println!("[db] da ket noi co so du lieu");

    let (events, _) = broadcast::channel::<String>(1024);
    let (queue, queue_rx) = mpsc::unbounded_channel::<i64>();
    let state: Shared = Arc::new(AppState {
        pool,
        cfg: cfg.clone(),
        events,
        queue,
        sessions: Mutex::new(HashMap::new()),
    });

    tokio::spawn(judge::worker(state.clone(), queue_rx));
    judge::requeue_unfinished(&state).await?;

    let app = routes::router(state.clone());
    let addr: SocketAddr = format!("{}:{}", cfg.server.bind, cfg.server.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("[server] dang chay tai http://{addr}  (thi sinh: /  bang diem: /ranking  giao vien: /admin  giam thi: /proctor)");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await?;
    Ok(())
}
