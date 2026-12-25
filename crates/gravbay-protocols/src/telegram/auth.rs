//! File-backed MTProto session storage (`0600`) and interactive 2FA login helpers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use directories::ProjectDirs;
use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::{Client, SignInError};
use grammers_mtsender::{InvocationError, SenderPool, SenderPoolFatHandle};
use grammers_session::types::{
    ChannelState, DcOption, PeerId, PeerInfo, UpdateState, UpdatesState,
};
use grammers_session::{BoxFuture, Session, SessionData};
use gravbay_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use tokio::task::AbortHandle;

/// JSON-serializable mirror of [`SessionData`] (uses vecs so keys never break JSON).
#[derive(Default, Serialize, Deserialize)]
struct StoredSession {
    home_dc: i32,
    dc_options: Vec<DcOption>,
    peer_infos: Vec<PeerInfo>,
    updates_state: UpdatesState,
}

impl From<&SessionData> for StoredSession {
    fn from(d: &SessionData) -> Self {
        Self {
            home_dc: d.home_dc,
            dc_options: d.dc_options.values().cloned().collect(),
            peer_infos: d.peer_infos.values().cloned().collect(),
            updates_state: d.updates_state.clone(),
        }
    }
}

impl From<StoredSession> for SessionData {
    fn from(s: StoredSession) -> Self {
        let dc_options: HashMap<i32, DcOption> =
            s.dc_options.into_iter().map(|d| (d.id, d)).collect();
        let peer_infos: HashMap<PeerId, PeerInfo> =
            s.peer_infos.into_iter().map(|p| (p.id(), p)).collect();
        SessionData {
            home_dc: s.home_dc,
            dc_options,
            peer_infos,
            updates_state: s.updates_state,
        }
    }
}

/// Return the local session JSON path for a Telegram bookmark (`<config_dir>/telegram/<id>.json`).
#[must_use]
pub fn session_file_path(bookmark_id: &str) -> PathBuf {
    let safe_id: String = bookmark_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = ProjectDirs::from("com", "GravSpace", "gravbay")
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("telegram").join(format!("{safe_id}.json"))
}

/// Persistent JSON-backed [`Session`] enforcing restrictive file permissions (`0600`).
pub(super) struct FileSession {
    path: PathBuf,
    data: Mutex<SessionData>,
}

impl FileSession {
    pub(super) fn load_or_create(path: PathBuf) -> CoreResult<Self> {
        let data = if path.exists() {
            let raw = std::fs::read_to_string(&path).map_err(|e| CoreError::Config {
                message: format!("failed to read Telegram session {}: {e}", path.display()),
            })?;
            let stored: StoredSession =
                serde_json::from_str(&raw).map_err(|e| CoreError::Config {
                    message: format!("corrupt Telegram session {}: {e}", path.display()),
                })?;
            stored.into()
        } else {
            SessionData::default()
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
        })
    }

    fn lock(&self) -> Result<MutexGuard<'_, SessionData>, SessionIoErr> {
        self.data.lock().map_err(|_| SessionIoErr::Poisoned)
    }

    pub(super) fn persist(&self) -> CoreResult<()> {
        let payload = {
            let guard = self.data.lock().map_err(|_| CoreError::Config {
                message: "Telegram session mutex poisoned".to_string(),
            })?;
            serde_json::to_vec(&StoredSession::from(&*guard)).map_err(|e| CoreError::Config {
                message: format!("failed to serialize Telegram session: {e}"),
            })?
        };
        write_secret_file(&self.path, &payload)
    }

    fn save_locked(&self, data: &SessionData) -> Result<(), SessionIoErr> {
        let payload = serde_json::to_vec(&StoredSession::from(data))
            .map_err(|e| SessionIoErr::Io(e.to_string()))?;
        write_secret_file(&self.path, &payload).map_err(|e| SessionIoErr::Io(e.to_string()))
    }
}

fn write_secret_file(path: &Path, payload: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CoreError::Config {
            message: format!("failed to create Telegram session dir: {e}"),
        })?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, payload).map_err(|e| CoreError::Config {
        message: format!("failed to write Telegram session: {e}"),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| CoreError::Config {
        message: format!("failed to finalize Telegram session: {e}"),
    })?;
    Ok(())
}

#[derive(Debug)]
pub(super) enum SessionIoErr {
    Poisoned,
    Io(String),
}

impl std::fmt::Display for SessionIoErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Poisoned => write!(f, "session lock poisoned"),
            Self::Io(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for SessionIoErr {}

impl Session for FileSession {
    type Error = SessionIoErr;

    fn home_dc_id(&self) -> Result<i32, Self::Error> {
        Ok(self.lock()?.home_dc)
    }

    fn set_home_dc_id(&self, dc_id: i32) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut d = self.lock()?;
            d.home_dc = dc_id;
            self.save_locked(&d)
        })
    }

    fn dc_option(&self, dc_id: i32) -> Result<Option<DcOption>, Self::Error> {
        Ok(self.lock()?.dc_options.get(&dc_id).cloned())
    }

    fn set_dc_option(&self, dc_option: &DcOption) -> BoxFuture<'_, Result<(), Self::Error>> {
        let opt = dc_option.clone();
        Box::pin(async move {
            let mut d = self.lock()?;
            d.dc_options.insert(opt.id, opt);
            self.save_locked(&d)
        })
    }

    fn peer(&self, peer: PeerId) -> BoxFuture<'_, Result<Option<PeerInfo>, Self::Error>> {
        Box::pin(async move { Ok(self.lock()?.peer_infos.get(&peer).cloned()) })
    }

    fn cache_peer(&self, peer: PeerInfo) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut d = self.lock()?;
            d.peer_infos
                .entry(peer.id())
                .or_insert_with(|| peer.clone())
                .extend_info(&peer);
            self.save_locked(&d)
        })
    }

    fn updates_state(&self) -> BoxFuture<'_, Result<UpdatesState, Self::Error>> {
        Box::pin(async move { Ok(self.lock()?.updates_state.clone()) })
    }

    fn set_update_state(&self, update: UpdateState) -> BoxFuture<'_, Result<(), Self::Error>> {
        Box::pin(async move {
            let mut d = self.lock()?;
            match update {
                UpdateState::All(s) => d.updates_state = s,
                UpdateState::Primary { pts, date, seq } => {
                    d.updates_state.pts = pts;
                    d.updates_state.date = date;
                    d.updates_state.seq = seq;
                }
                UpdateState::Secondary { qts } => d.updates_state.qts = qts,
                UpdateState::Channel { id, pts } => {
                    d.updates_state.channels.retain(|c| c.id != id);
                    d.updates_state.channels.push(ChannelState { id, pts });
                }
            }
            Ok(())
        })
    }
}

pub(super) struct RunningClient {
    pub(super) client: Client,
    pub(super) handle: SenderPoolFatHandle,
    pub(super) session: Arc<FileSession>,
    pub(super) runner_task: AbortHandle,
}

impl RunningClient {
    pub(super) fn start(api_id: i32, session_path: PathBuf) -> CoreResult<Self> {
        let session = Arc::new(FileSession::load_or_create(session_path)?);
        let pool = SenderPool::new(Arc::clone(&session), api_id);
        let client = Client::new(pool.handle.clone());
        let handle = pool.handle;
        let runner = pool.runner;
        let runner_task = tokio::spawn(async move {
            runner.run().await;
        })
        .abort_handle();
        Ok(Self {
            client,
            handle,
            session,
            runner_task,
        })
    }

    pub(super) fn stop(&self) {
        let _ = self.handle.quit();
        self.runner_task.abort();
    }
}

/// Interactive MTProto login session bridging the UI Phone → OTP → 2FA flow.
pub struct TelegramAuthSession {
    running: RunningClient,
    api_hash: String,
    login_token: Option<LoginToken>,
    password_token: Option<PasswordToken>,
}

impl TelegramAuthSession {
    /// Start an MTProto connection for signing into a bookmark's Telegram account.
    pub fn start(bookmark_id: &str, api_id: i32, api_hash: String) -> CoreResult<Self> {
        let running = RunningClient::start(api_id, session_file_path(bookmark_id))?;
        Ok(Self {
            running,
            api_hash,
            login_token: None,
            password_token: None,
        })
    }

    /// Request a login code sent to the user's Telegram app or SMS.
    pub async fn request_code(&mut self, phone: &str) -> CoreResult<()> {
        let token = self
            .running
            .client
            .request_login_code(phone.trim(), &self.api_hash)
            .await
            .map_err(map_inv_err)?;
        self.login_token = Some(token);
        Ok(())
    }

    /// Submit the OTP code. Returns `Ok(true)` if signed in, `Ok(false)` if 2FA is required.
    pub async fn submit_code(&mut self, code: &str) -> CoreResult<bool> {
        let token = self
            .login_token
            .as_ref()
            .ok_or_else(|| CoreError::AuthFailed {
                target: "Telegram".to_string(),
                reason: "login code was not requested yet".to_string(),
            })?;
        match self.running.client.sign_in(token, code.trim()).await {
            Ok(_) => {
                self.running.session.persist()?;
                Ok(true)
            }
            Err(SignInError::PasswordRequired(pw_token)) => {
                self.password_token = Some(pw_token);
                Ok(false)
            }
            Err(SignInError::InvalidCode) => Err(CoreError::AuthFailed {
                target: "Telegram".to_string(),
                reason: "invalid verification code".to_string(),
            }),
            Err(err) => Err(CoreError::AuthFailed {
                target: "Telegram".to_string(),
                reason: err.to_string(),
            }),
        }
    }

    /// Complete sign-in using the user's 2FA cloud password.
    pub async fn submit_password(&mut self, password: &str) -> CoreResult<()> {
        let token = self
            .password_token
            .take()
            .ok_or_else(|| CoreError::AuthFailed {
                target: "Telegram".to_string(),
                reason: "no pending 2FA challenge".to_string(),
            })?;
        self.running
            .client
            .check_password(token, password.as_bytes())
            .await
            .map_err(|err| CoreError::AuthFailed {
                target: "Telegram".to_string(),
                reason: err.to_string(),
            })?;
        self.running.session.persist()?;
        Ok(())
    }

    /// Disconnect cleanly after login completes (or is cancelled).
    pub fn close(self) {
        self.running.stop();
    }
}

pub(super) fn map_inv_err(err: InvocationError) -> CoreError {
    CoreError::Connection {
        message: format!("Telegram RPC failed: {err}"),
    }
}
