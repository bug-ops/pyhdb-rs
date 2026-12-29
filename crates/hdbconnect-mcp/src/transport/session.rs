//! The sessions of the HTTP transport, of which only so many are held.
//!
//! [`SessionRegistry`] is rmcp's in-memory session manager behind a limit that also records
//! whose each session is. [`supervise`] keeps callers to their own sessions and turns a
//! refusal by a limit into a reply a client can act on.

use std::cell::Cell;
use std::collections::HashMap;
use std::mem::DropGuard;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_core::Stream;
use rmcp::model::{ClientJsonRpcMessage, ServerJsonRpcMessage};
use rmcp::transport::common::http_header::HEADER_SESSION_ID;
use rmcp::transport::streamable_http_server::SessionId;
use rmcp::transport::streamable_http_server::session::local::{
    LocalSessionManager, LocalSessionManagerError,
};
use rmcp::transport::streamable_http_server::session::{ServerSseMessage, SessionManager};

use crate::access::{AccessMode, Caller};

/// Sessions held at most. Each one lasts until it is closed or has been idle for 5 minutes.
pub(super) const MAX_SESSIONS: usize = 256;

/// Sessions one authenticated caller holds at most.
const MAX_SESSIONS_PER_CALLER: usize = 32;

const RETRY_AFTER_SECS: &str = "30";

tokio::task_local! {
    /// Whether serving the current request was refused a session.
    static REFUSED: Cell<bool>;
    /// The subject of the current request, if it was authenticated.
    static SUBJECT: Option<Arc<str>>;
}

/// Why a session operation failed.
#[derive(Debug, thiserror::Error)]
pub(super) enum SessionError {
    #[error("too many sessions")]
    Limit,
    #[error("a session needs an authenticated caller")]
    Unowned,
    #[error(transparent)]
    Local(#[from] LocalSessionManagerError),
}

/// The subject that owns a session; `None` while callers are not told apart.
type Owner = Option<Arc<str>>;

#[derive(Default)]
struct Held {
    /// Slots taken by sessions that are being created.
    opening: Vec<Owner>,
    open: HashMap<SessionId, Owner>,
}

impl Held {
    fn release(&mut self, owner: &Owner) {
        if let Some(slot) = self.opening.iter().position(|taken| taken == owner) {
            self.opening.swap_remove(slot);
        }
    }

    fn owned_by(&self, owner: &Owner) -> usize {
        self.open
            .values()
            .chain(&self.opening)
            .filter(|taken| *taken == owner)
            .count()
    }
}

fn lock(held: &Mutex<Held>) -> MutexGuard<'_, Held> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// rmcp's [`LocalSessionManager`], holding at most `limit` sessions.
pub(super) struct SessionRegistry {
    inner: LocalSessionManager,
    mode: AccessMode,
    limit: usize,
    held: Mutex<Held>,
}

impl SessionRegistry {
    pub(super) fn new(limit: usize, mode: AccessMode) -> Self {
        Self {
            inner: LocalSessionManager::default(),
            mode,
            limit,
            held: Mutex::default(),
        }
    }

    fn take_slot(&self, owner: &Owner) -> bool {
        let mut held = lock(&self.held);
        let free = held.open.len() + held.opening.len() < self.limit
            && (owner.is_none() || held.owned_by(owner) < MAX_SESSIONS_PER_CALLER);
        if free {
            held.opening.push(owner.clone());
        }
        drop(held);
        free
    }

    fn reserve(&self) -> Result<Owner, SessionError> {
        let owner = match self.mode {
            AccessMode::Open => None,
            AccessMode::PerCaller => Some(
                SUBJECT
                    .try_with(Clone::clone)
                    .ok()
                    .flatten()
                    .ok_or(SessionError::Unowned)?,
            ),
        };
        if self.take_slot(&owner) {
            return Ok(owner);
        }
        tracing::warn!(limit = self.limit, "Session limit reached");
        REFUSED.try_with(|refused| refused.set(true)).ok();
        Err(SessionError::Limit)
    }

    /// Whether a request of `subject` may name the session `id`.
    fn admits(&self, subject: Option<&Arc<str>>, id: &str) -> bool {
        match self.mode {
            AccessMode::Open => true,
            AccessMode::PerCaller => {
                subject.is_some()
                    && lock(&self.held).open.get(id).and_then(Option::as_ref) == subject
            }
        }
    }
}

impl SessionManager for SessionRegistry {
    type Error = SessionError;
    type Transport = <LocalSessionManager as SessionManager>::Transport;

    async fn create_session(&self) -> Result<(SessionId, Self::Transport), Self::Error> {
        let owner = self.reserve()?;
        // Frees the slot if creating fails or the request is abandoned meanwhile.
        let reservation = DropGuard::new((&self.held, owner), |(held, owner)| {
            lock(held).release(&owner);
        });
        let (id, transport) = self.inner.create_session().await?;
        let (held, owner) = DropGuard::dismiss(reservation);
        let mut held = lock(held);
        held.release(&owner);
        held.open.insert(id.clone(), owner);
        drop(held);
        Ok((id, transport))
    }

    async fn initialize_session(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<ServerJsonRpcMessage, Self::Error> {
        Ok(self.inner.initialize_session(id, message).await?)
    }

    async fn has_session(&self, id: &SessionId) -> Result<bool, Self::Error> {
        Ok(self.inner.has_session(id).await?)
    }

    async fn close_session(&self, id: &SessionId) -> Result<(), Self::Error> {
        lock(&self.held).open.remove(id);
        Ok(self.inner.close_session(id).await?)
    }

    async fn create_stream(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        Ok(self.inner.create_stream(id, message).await?)
    }

    async fn accept_message(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<(), Self::Error> {
        Ok(self.inner.accept_message(id, message).await?)
    }

    async fn create_standalone_stream(
        &self,
        id: &SessionId,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        Ok(self.inner.create_standalone_stream(id).await?)
    }

    async fn resume(
        &self,
        id: &SessionId,
        last_event_id: String,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        Ok(self.inner.resume(id, last_event_id).await?)
    }
}

/// Answer 404 for a session that is not the caller's, and 503 with `Retry-After` when
/// serving the request was refused a session.
///
/// rmcp reports every session error as 500, so the refusal is carried beside its reply.
pub(super) async fn supervise(
    State(registry): State<Arc<SessionRegistry>>,
    request: Request,
    next: Next,
) -> Response {
    let subject = request
        .extensions()
        .get::<Caller>()
        .map(|caller| Arc::clone(caller.subject()));
    if let Some(id) = request.headers().get(HEADER_SESSION_ID)
        && !id
            .to_str()
            .is_ok_and(|id| registry.admits(subject.as_ref(), id))
    {
        return (StatusCode::NOT_FOUND, "Session not found").into_response();
    }
    let served = REFUSED.scope(Cell::new(false), async {
        let response = next.run(request).await;
        (response, REFUSED.with(Cell::get))
    });
    let (response, refused) = SUBJECT.scope(subject, served).await;
    if refused {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, RETRY_AFTER_SECS)],
            "Too many sessions",
        )
            .into_response();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(limit: usize) -> SessionRegistry {
        SessionRegistry::new(limit, AccessMode::Open)
    }

    async fn create_as(
        registry: &SessionRegistry,
        subject: &str,
    ) -> Result<SessionId, SessionError> {
        let subject = Some(Arc::from(subject));
        let (id, _transport) = SUBJECT.scope(subject, registry.create_session()).await?;
        Ok(id)
    }

    #[tokio::test]
    async fn a_closed_session_frees_its_slot() {
        let registry = open(1);
        let (first, _transport) = registry.create_session().await.unwrap();
        assert!(matches!(
            registry.create_session().await,
            Err(SessionError::Limit)
        ));
        registry.close_session(&first).await.unwrap();
        registry.close_session(&first).await.unwrap();
        let _second = registry.create_session().await.unwrap();
        assert_eq!(lock(&registry.held).open.len(), 1);
        assert_eq!(lock(&registry.held).opening.len(), 0);
    }

    #[tokio::test]
    async fn parallel_creation_stays_within_the_limit() {
        let registry = Arc::new(open(4));
        let attempts: Vec<_> = (0..16)
            .map(|_| {
                let registry = Arc::clone(&registry);
                tokio::spawn(async move { registry.create_session().await.is_ok() })
            })
            .collect();
        let mut created = 0;
        for attempt in attempts {
            created += usize::from(attempt.await.unwrap());
        }
        assert_eq!(created, 4);
    }

    #[tokio::test]
    async fn a_caller_is_limited_without_shutting_out_others() {
        let registry = SessionRegistry::new(MAX_SESSIONS, AccessMode::PerCaller);
        let first = create_as(&registry, "alice").await.unwrap();
        for _ in 1..MAX_SESSIONS_PER_CALLER {
            create_as(&registry, "alice").await.unwrap();
        }
        assert!(matches!(
            create_as(&registry, "alice").await,
            Err(SessionError::Limit)
        ));
        create_as(&registry, "bob").await.unwrap();
        registry.close_session(&first).await.unwrap();
        create_as(&registry, "alice").await.unwrap();
    }

    #[tokio::test]
    async fn a_session_belongs_to_the_caller_that_created_it() {
        let registry = SessionRegistry::new(MAX_SESSIONS, AccessMode::PerCaller);
        assert!(matches!(
            registry.create_session().await,
            Err(SessionError::Unowned)
        ));
        let id = create_as(&registry, "alice").await.unwrap();
        let [alice, bob]: [Arc<str>; 2] = ["alice".into(), "bob".into()];
        assert!(registry.admits(Some(&alice), &id));
        assert!(!registry.admits(Some(&bob), &id));
        assert!(!registry.admits(None, &id));
        assert!(!registry.admits(Some(&alice), "unknown"));
        registry.close_session(&id).await.unwrap();
        assert!(!registry.admits(Some(&alice), &id));
    }
}
