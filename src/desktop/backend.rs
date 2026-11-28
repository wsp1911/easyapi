use std::{net::TcpListener, path::PathBuf, sync::Arc};

use crate::{
    codex_config::CodexConfigManager, codex_oauth::CodexOAuthManager, logging, proxy,
    state::AppState, storage::Database,
};

pub const ADDRESS: &str = "127.0.0.1:8787";
const APP_ID: &str = "com.wsp.easyapi";

#[derive(Clone)]
pub struct Backend {
    pub state: Arc<AppState>,
    pub config: Arc<CodexConfigManager>,
}

impl Backend {
    pub async fn start() -> Result<Self, String> {
        let (backend, listener) = blocking(|| {
            let directory = dirs::data_dir().ok_or("无法定位应用数据目录")?.join(APP_ID);
            let home = dirs::home_dir().ok_or("无法定位用户主目录")?;
            Self::open(directory, home, ADDRESS)
        })
        .await?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(|e| e.to_string())?;
        let state = backend.state.clone();
        tokio::spawn(async move {
            tracing::info!(address = %state.listen_address, "EasyAPI proxy started");
            if let Err(error) = axum::serve(listener, proxy::router(state)).await {
                tracing::error!(%error, "EasyAPI proxy stopped");
            }
        });
        Ok(backend)
    }

    fn open(
        directory: PathBuf,
        home: PathBuf,
        address: &str,
    ) -> Result<(Self, TcpListener), String> {
        let listener =
            TcpListener::bind(address).map_err(|error| format!("无法监听 {address}：{error}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let log_path = logging::init(&directory)?;
        tracing::info!(path = %log_path.display(), "EasyAPI logging initialized");
        let db = Arc::new(Database::open(&directory.join("easyapi.sqlite3"))?);
        let oauth = CodexOAuthManager::new(directory.join("codex_oauth.json"))?;
        let state = AppState::new(db, address.to_owned(), oauth)?;
        let config = Arc::new(CodexConfigManager::new(home));
        Ok((Self { state, config }, listener))
    }
}

pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|error| error.to_string())?
}
