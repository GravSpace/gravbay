use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gravbay_core::entry::Permissions;
use gravbay_core::{
    AuthMethod, Bookmark, CoreError, CoreResult, FsCapabilities, ProtocolKind, RemoteEntry,
    RemoteFs, RemotePath,
};

use super::{BookmarkConnState, TabConnState, TabManager};

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct StubFs {
    alive: Arc<AtomicBool>,
}

impl StubFs {
    fn new(alive: bool) -> (Arc<Self>, Arc<AtomicBool>) {
        let flag = Arc::new(AtomicBool::new(alive));
        (
            Arc::new(Self {
                alive: Arc::clone(&flag),
            }),
            flag,
        )
    }
}

impl RemoteFs for StubFs {
    fn protocol_name(&self) -> &'static str {
        "STUB"
    }

    fn capabilities(&self) -> FsCapabilities {
        FsCapabilities {
            supports_chmod: false,
            supports_object_acl: false,
            supports_resume_download: false,
            supports_resume_upload: false,
            supports_rename: false,
            supports_write: true,
        }
    }

    fn is_connected(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    fn home_dir<'a, 'b>(&'a self) -> BoxFut<'b, CoreResult<RemotePath>>
    where
        'a: 'b,
        Self: 'b,
    {
        Box::pin(async { Ok(RemotePath::root()) })
    }

    fn list<'a, 'b, 'c>(&'a self, _path: &'b RemotePath) -> BoxFut<'c, CoreResult<Vec<RemoteEntry>>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async { Ok(vec![]) })
    }

    fn stat<'a, 'b, 'c>(&'a self, path: &'b RemotePath) -> BoxFut<'c, CoreResult<RemoteEntry>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        let p = path.to_string();
        Box::pin(async move { Err(CoreError::NotFound { path: p }) })
    }

    fn mkdir<'a, 'b, 'c>(&'a self, _path: &'b RemotePath) -> BoxFut<'c, CoreResult<()>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async { Ok(()) })
    }

    fn rename<'a, 'b, 'c, 'd>(
        &'a self,
        _from: &'b RemotePath,
        _to: &'c RemotePath,
    ) -> BoxFut<'d, CoreResult<()>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        Box::pin(async { Ok(()) })
    }

    fn remove<'a, 'b, 'c>(
        &'a self,
        _path: &'b RemotePath,
        _recursive: bool,
    ) -> BoxFut<'c, CoreResult<()>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async { Ok(()) })
    }

    fn chmod<'a, 'b, 'c>(
        &'a self,
        _path: &'b RemotePath,
        _permissions: Permissions,
    ) -> BoxFut<'c, CoreResult<()>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async { Ok(()) })
    }

    fn read_chunk<'a, 'b, 'c>(
        &'a self,
        _path: &'b RemotePath,
        _offset: u64,
        _len: usize,
    ) -> BoxFut<'c, CoreResult<Vec<u8>>>
    where
        'a: 'c,
        'b: 'c,
        Self: 'c,
    {
        Box::pin(async { Ok(vec![]) })
    }

    fn write_chunk<'a, 'b, 'c, 'd>(
        &'a self,
        _path: &'b RemotePath,
        _offset: u64,
        _data: &'c [u8],
    ) -> BoxFut<'d, CoreResult<()>>
    where
        'a: 'd,
        'b: 'd,
        'c: 'd,
        Self: 'd,
    {
        Box::pin(async { Ok(()) })
    }

    fn close<'a, 'b>(&'a self) -> BoxFut<'b, CoreResult<()>>
    where
        'a: 'b,
        Self: 'b,
    {
        self.alive.store(false, Ordering::Release);
        Box::pin(async { Ok(()) })
    }
}

fn stub_bm(id: &str) -> Bookmark {
    Bookmark::new(
        id,
        id,
        ProtocolKind::S3,
        "localhost",
        "u",
        AuthMethod::SshAgent,
    )
}

#[test]
fn detects_active_background_and_disconnected_bookmarks() {
    let mut mgr = TabManager::new(false);
    let (fs1, alive1) = StubFs::new(true);
    let (fs2, _alive2) = StubFs::new(true);
    mgr.active_mut().bookmark = Some(stub_bm("bm-a"));
    mgr.active_mut().fs = Some(fs1);

    let t2 = mgr.open_tab(false);
    mgr.active_mut().bookmark = Some(stub_bm("bm-b"));
    mgr.active_mut().fs = Some(fs2);

    let states = mgr.bookmark_conn_states();
    assert_eq!(
        states.get("bm-a"),
        Some(&BookmarkConnState::Connected { active: false })
    );
    assert_eq!(
        states.get("bm-b"),
        Some(&BookmarkConnState::Connected { active: true })
    );
    assert_eq!(states.get("bm-c"), None);

    // Passive transport drop updates tab state on poller sync.
    alive1.store(false, Ordering::Release);
    assert!(mgr.sync_disconnected_states());
    assert!(!mgr.sync_disconnected_states());
    assert_eq!(mgr.tabs()[0].conn_state(), TabConnState::Disconnected);
    assert_eq!(mgr.tabs()[0].status_text, "Disconnected");
    assert_eq!(
        mgr.bookmark_conn_states().get("bm-a"),
        Some(&BookmarkConnState::Disconnected)
    );

    // Closing a bookmark removes all tabs for that bookmark.
    let closed = mgr.close_bookmark_tabs("bm-a", false);
    assert_eq!(closed.len(), 1);
    assert_eq!(mgr.tabs().len(), 1);
    assert_eq!(mgr.active_id(), t2);
}

#[test]
fn multi_tab_prefers_live_tab_and_active_state() {
    let mut mgr = TabManager::new(false);
    let (dead_fs, _) = StubFs::new(true);
    mgr.active_mut().bookmark = Some(stub_bm("bm-a"));
    mgr.active_mut().fs = Some(dead_fs);
    mgr.active_mut().session_lost = true; // e.g., stateless S3/WebDAV after retries failed

    let t2 = mgr.open_tab(false);
    let (live_fs, _) = StubFs::new(true);
    mgr.active_mut().bookmark = Some(stub_bm("bm-a"));
    mgr.active_mut().fs = Some(live_fs);

    assert_eq!(mgr.find_tab_by_bookmark("bm-a"), Some(t2));
    assert_eq!(
        mgr.bookmark_conn_states().get("bm-a"),
        Some(&BookmarkConnState::Connected { active: true })
    );

    let closed = mgr.close_bookmark_tabs("bm-a", false);
    assert_eq!(closed.len(), 2);
    assert_eq!(mgr.tabs().len(), 1);
    assert_eq!(mgr.active().conn_state(), TabConnState::Idle);
}
