mod base;
mod components;
pub mod http;
mod links;
mod save;
mod shared;
mod store;
#[cfg(any(test, feature = "test"))]
pub mod test_harness;
mod transfer;
mod workflows;

pub use base::GatewayStorage;
#[cfg(any(test, feature = "test"))]
pub use components::extensions::{ExtensionCache, namespace_for};
#[cfg(any(test, feature = "test"))]
pub use components::notifications::whats_news;
pub use components::programs::agent_file;
pub use components::{
    connectors::{ask as ask_connector, icons, proxy_request as proxy_service_request},
    extensions::{App, Apps, delete_extension_cache},
    github, programs, updates,
};
pub use links::Orders;
use meh_daemon_common::log_error;
use meh_harness::{now_ms, rpc, timed_command};
#[cfg(test)]
use meh_link::cli_error;
use shared::access::{Authenticated, WorkerCaller};
pub use shared::streams::hand_on as hand_on_stream;
pub use shared::{access::Caller, api::Routes};
#[cfg(any(test, feature = "test"))]
pub const OLD_GATEWAY_SQL: &str = include_str!("store/migrate_changes/old.sql");
#[cfg(any(test, feature = "test"))]
pub use store::Store as OpenStore;
pub use store::{STEPS, StoreError, delete_unfinished_copies, empty_secrets};
pub use transfer::IncomingTransfer;
pub use workflows::for_agents::{AgentGateway, enclosed};

use base::{Keep, Subscriptions, Work, log, secrets::Secrets};
use components::{agents::OpenAi, members};
use links::Links;
use meh_daemon_common::{
    agent_releases::ReleaseSources,
    blocking_mutex::BlockingMutex,
    git_credentials::{CredentialHelper, SearchPath},
    internet::Internet,
};
use meh_link::{
    api::{
        Hidden, Index, Moved, Scope,
        members::{Did, NewCode},
    },
    keys::DeviceKey,
    pairing::{Code, DeviceKind, PairError},
    rpc::{RpcError, RpcErrorKind},
    shared::{Device, setting::CantSet},
    tls::GatewayCertificate,
};
use meh_proto::id::DeviceId;
use save::{Components, Part, Step, View, While};
use shared::{
    access::{Access, Challenges, Identity, may_answer, not_suspended},
    devices::{self, Devices},
    github::{GitHub, Places},
    settings::Settings,
    sign_ins,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, MutexGuard},
};
use store::Store;
use tokio::sync::{oneshot, watch};

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("sign in again")]
    SignedOut,
    #[error("this device isn't paired with the gateway, or was removed")]
    NotPaired,
    #[error("this device is blocked. Unblock it on another computer")]
    Suspended,
    #[error("{0} is offline")]
    Offline(String),
    #[error(
        "meh is already set up on this device, as {0}. If that's no longer true, remove {0} in the \
         app first, under Settings, Devices"
    )]
    SetUpAlready(String),
    #[error("no such thread")]
    NoThread,
    #[error("the gateway doesn't know that request. It may need an update")]
    UnknownRequest,
    #[error("the gateway can't read that request: {0}")]
    Unreadable(String),
    #[error("that's more than the gateway takes at once")]
    TooLarge,
    #[error("this app is too old for the gateway. Update meh")]
    TooOld,
    #[error("{0} is taking over as your gateway. Give it a minute")]
    Moving(String),
    #[error("{} is your gateway now", .0.name)]
    Moved(Box<Moved>),
    #[error(transparent)]
    Pairing(#[from] PairError),
    #[error("that device was removed. Pair it again to use it")]
    Removed,
    #[error(transparent)]
    CantSet(#[from] CantSet),
    #[error("the gateway has too much to do for this device right now. Try again in a moment")]
    Busy,
    #[error("{0} took too long to answer")]
    TooSlow(String),
    #[error("{0} went offline before it answered. It may still have done it")]
    CutOff(String),
    #[error(transparent)]
    Worker(#[from] RpcError),
    #[error(transparent)]
    ChatGpt(#[from] components::agents::ChatGptError),
    #[error(transparent)]
    SignIn(#[from] shared::sign_ins::Error),
    #[error("the gateway couldn't save that: {0}")]
    Store(#[from] StoreError),
    #[error("the gateway's key, certificate or secrets: {0}")]
    Io(#[from] std::io::Error),
}

type Result<T> = std::result::Result<T, GatewayError>;

impl GatewayError {
    fn is_off(&self) -> bool {
        matches!(self, Self::Offline(_) | Self::CutOff(_))
    }
}

impl From<GatewayError> for RpcError {
    fn from(error: GatewayError) -> Self {
        let kind = match &error {
            GatewayError::NoThread => RpcErrorKind::NoThread,
            GatewayError::Offline(_) | GatewayError::Moving(_) => RpcErrorKind::Unreachable,
            GatewayError::TooSlow(_) | GatewayError::CutOff(_) => RpcErrorKind::TimedOut,
            GatewayError::Worker(failure) => failure.kind,
            _ => RpcErrorKind::Other,
        };
        Self::new(kind, error.to_string())
    }
}

#[derive(Clone)]
pub struct Gateway(Arc<Inner>);

struct Inner {
    own: DeviceId,
    key: DeviceKey,
    folder: PathBuf,
    certificate: GatewayCertificate,
    core: BlockingMutex<Core>,
    github: GitHub,
    stops_answering: watch::Sender<bool>,
}

struct Core {
    settings: Settings,
    store: Store,
    index: Subscriptions,
    parts: Components,
    work: Work<Gateway>,
    github: GitHub,
    links: Links,
    devices: Devices,
    secrets: Secrets,
    access: Access,
    outgoing: Option<transfer::OutgoingTransfer>,
    waits_for_start: Option<oneshot::Sender<()>>,
    was_cancelled: bool,
}

pub struct Elsewhere {
    pub openai: String,
    pub github: Places,
    pub agents: ReleaseSources,
    pub internet: Internet,
    pub apps: Apps,
}

impl Elsewhere {
    pub fn usual(internet: Internet) -> Self {
        Self {
            openai: OpenAi::ADDRESS.to_owned(),
            github: Places::usual(),
            agents: ReleaseSources::default(),
            internet,
            apps: Apps::built_in(),
        }
    }
}

impl Core {
    fn device_name(&self, id: DeviceId) -> String {
        let device = self.settings.state().devices.get(&id);
        device.map_or_else(|| "that device".to_owned(), |d| d.name.clone())
    }
}

impl Gateway {
    pub fn open(dir: &Path, own: DeviceId, key: DeviceKey, name: &str) -> Result<Self> {
        Self::open_with(dir, own, key, name, Elsewhere::usual(Internet::usual()))
    }

    pub fn open_with(
        dir: &Path,
        own: DeviceId,
        key: DeviceKey,
        name: &str,
        elsewhere: Elsewhere,
    ) -> Result<Self> {
        let Elsewhere {
            openai,
            github,
            agents,
            internet,
            apps,
        } = elsewhere;
        let storage = GatewayStorage::new(dir);
        let store = Store::open(&storage.database())?;
        let book = components::usage::Book::open(&storage.database())?;
        let (mut settings, secrets) = (store.settings()?, store.secrets()?);
        let spaces = store.read(components::spaces::all)?;
        let artifacts = store.read(components::artifacts::all)?;
        settings.set_spaces(&meh_link::api::spaces::refs(&spaces));
        let this = Device::new(name.to_owned(), DeviceKind::Computer, key.public());
        let is_known = settings.knows_this_device(own, || this.clone());
        let certificate = GatewayCertificate::load_or_create(dir)?;
        let github = GitHub::new(github, storage.clones());
        let openai = OpenAi::new(openai, key.public().thumbprint());
        let (parts, known) = {
            let tx = store.begin(Keep::Soon)?;
            let from = workflows::start::From {
                internet,
                openai,
                newest: agents,
                apps,
                key: key.clone(),
            };
            let parts = workflows::start::load(&tx, book, &storage, from)?;
            let known = devices::load(&tx, now_ms())?;
            tx.commit().map_err(StoreError::from)?;
            (parts, known)
        };
        let drawings = components::extensions::drawings();
        let mut index = Index {
            views: Some(settings.state().views(&drawings)),
            state: settings.state().clone().with_facts(),
            threads: store.threads()?,
            held_messages: store.read(components::threads::held_messages)?,
            held_answers: store.read(components::threads::held_answers)?,
            starting: store.read(components::threads::kept_starting)?,
            thread_order: Some(store.read(shared::thread_order::load)?),
            spaces,
            artifacts,
            workers: known.workers,
            quotas: store.quotas()?,
            apps: known.apps,
            updates: Some(BTreeMap::new()),
            questions: members::questions(settings.state()),
            may_answer: may_answer(settings.state()),
            drawings,
            ..Index::default()
        };
        components::threads::join(&mut index);
        let identity = Identity {
            gateway: own,
            key: key.public(),
            name: name.to_owned(),
            certificate: certificate.fingerprint(),
        };
        let core = Core {
            settings,
            store,
            index: Subscriptions::new(index),
            parts,
            work: Work::default(),
            github: github.clone(),
            links: Links::default(),
            devices: Devices::default(),
            secrets,
            access: Access::new(identity, Challenges::new()?),
            outgoing: None,
            waits_for_start: None,
            was_cancelled: false,
        };
        let inner = Arc::new(Inner {
            own,
            key,
            folder: dir.to_owned(),
            certificate,
            core: BlockingMutex::new(core),
            github,
            stops_answering: watch::Sender::new(false),
        });
        let gateway = Self(inner);
        let within = Arc::downgrade(&gateway.0);
        let listener = sign_ins::Listener::new(move |whose, said| {
            if let Some(gateway) = within.upgrade() {
                sign_ins::heard(&Self(gateway), whose, &said);
            }
        });
        let github = listener.hears_of(shared::github::whose());
        gateway.0.github.is_heard_by(github);
        sign_ins::is_heard_by(&mut gateway.core().view(), listener);
        workflows::start::settle(&mut gateway.core());
        if !is_known {
            gateway
                .core()
                .save(While::ItsTheGateway, Keep::ForSure, |step| {
                    step.edit(|state| {
                        state.devices.insert(own, this);
                        Ok(())
                    })
                })?;
        }
        workflows::start::show(&mut gateway.core().view());
        let startup_prune = gateway.core().parts.extensions.take_pending_cache_prune();
        if let Some(cache) = startup_prune {
            cache.prune_orphans();
        }
        Ok(gateway)
    }

    pub fn use_credentials_of_git(
        &self,
        search_path: impl Fn() -> SearchPath + Send + Sync + 'static,
    ) {
        if !Places::is_pretend() {
            let helper = CredentialHelper::new(search_path);
            self.0.github.use_credential_helper(helper);
        }
    }

    pub fn close_extension_cache(&self) {
        let cache = self.with(|core| components::extensions::cache(&core.view()));
        cache.close();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn extension_cache(&self) -> ExtensionCache {
        self.with(|core| components::extensions::cache(&core.view()))
    }

    pub fn is_broken(&self) -> bool {
        self.0.core.is_poisoned() || self.0.github.is_broken()
    }

    fn core(&self) -> MutexGuard<'_, Core> {
        self.0.core.lock()
    }

    fn with<T>(&self, work: impl FnOnce(&mut Core) -> T) -> T {
        let (out, prune) = {
            let mut core = self.core();
            let out = work(&mut core);
            let prune = core.parts.extensions.take_pending_cache_prune();
            (out, prune)
        };
        if let Some(cache) = prune {
            if tokio::runtime::Handle::try_current().is_ok() {
                drop(meh_telemetry::blocking(move || cache.prune_orphans()));
            } else {
                cache.prune_orphans();
            }
        }
        out
    }

    fn who_has(&self, token: &str) -> Result<(Authenticated, watch::Receiver<()>)> {
        self.with(|core| core.access.who_has(core.settings.state(), token))
    }

    fn admits(&self, device: DeviceId, scopes: &[Scope]) -> Result<()> {
        self.with(|core| core.access.admits(core.settings.state(), device, scopes))
    }

    fn admits_again(&self, caller: &Caller, scopes: &[Scope]) -> Result<Caller> {
        self.with(|core| {
            let settings = core.settings.state();
            core.access.admits_again(settings, caller, scopes)
        })
    }

    fn admits_worker(&self, device: DeviceId) -> Result<WorkerCaller> {
        self.with(|core| core.access.admits_worker(core.settings.state(), device))
    }

    #[cfg(any(test, feature = "test"))]
    fn lets_in(&self, device: DeviceId, scopes: &[Scope]) -> Result<Caller> {
        self.with(|core| {
            let settings = core.settings.state();
            core.access.admits_client(settings, device, scopes)
        })
    }

    fn why_its_out(&self, device: DeviceId) -> GatewayError {
        let suspended = self.with(|core| not_suspended(core.settings.state(), device));
        suspended.err().unwrap_or(GatewayError::NotPaired)
    }

    pub async fn works(self) {
        workflows::scheduler::works(self).await;
    }

    pub async fn own_skills(&self, sum: &str) -> Result<Vec<u8>> {
        let itself = self.admits_worker(self.0.own)?;
        components::skills::skill_archive_for_device(self.clone(), itself, sum.to_owned()).await
    }

    pub async fn own_extension(&self, mark: &str) -> Result<Vec<u8>> {
        let itself = self.admits_worker(self.0.own)?;
        components::extensions::files_for_device(self.clone(), itself, mark.to_owned()).await
    }

    pub fn id(&self) -> DeviceId {
        self.0.own
    }

    pub fn certificate(&self) -> &GatewayCertificate {
        &self.0.certificate
    }

    pub fn key(&self) -> &DeviceKey {
        &self.0.key
    }

    pub fn folder(&self) -> &Path {
        &self.0.folder
    }

    pub fn index(&self) -> Index {
        self.core().index.clone()
    }

    fn audit(&self, core: &mut Core, device: DeviceId, what: &str, ongoing: bool) {
        core.parts.notifications.is_used(device, now_ms());
        self.note(core, device, what, ongoing);
    }

    fn note(&self, core: &Core, device: DeviceId, what: &str, ongoing: bool) {
        if let Err(error) = core.store.audit(now_ms(), device, what, ongoing) {
            meh_telemetry::report!(error, "couldn't write the audit log");
        }
    }

    pub fn offer(&self, code: Code) {
        self.with(|core| members::pairing::offers(&mut core.view(), code, now_ms()));
    }

    pub fn new_code(&self) -> NewCode {
        self.with(|core| members::pairing::make(&mut core.view(), None, None, now_ms()))
    }

    pub fn odd_sign_ins(&self, device: DeviceId) -> u32 {
        self.core().parts.members.odd_sign_ins(device)
    }

    pub fn is_known_to_nobody(&self) -> bool {
        let own = self.id();
        self.core().index.state.devices.keys().all(|id| *id == own)
    }

    #[doc(hidden)]
    pub async fn renew_sign_ins(&self) {
        components::agents::renew_now(self).await;
        shared::sign_ins::renew_now(self).await;
    }

    #[doc(hidden)]
    pub fn refuse_github_token(&self) {
        if let Ok(token) = self.0.github.token() {
            let status = reqwest::StatusCode::UNAUTHORIZED;
            self.0.github.answered_with(&token, status);
        }
    }

    #[doc(hidden)]
    pub fn github_token(&self) -> Option<Hidden> {
        self.0.github.token().ok()
    }

    pub fn audited(&self, limit: u32) -> Result<Vec<Did>> {
        Ok(self
            .core()
            .store
            .read(|db| log::read(db, limit, None))?
            .items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_means_the_same_to_apps_and_to_agents() {
        use crate::cli_error::{CliError, ExitCode};
        use axum::{http::StatusCode, response::IntoResponse as _};
        let means = |error: &dyn Fn() -> GatewayError| {
            let problem = CliError::from(RpcError::from(error()));
            assert_eq!(problem.text, error().to_string());
            (error().into_response().status(), problem.exit)
        };
        let worker = |kind| means(&|| GatewayError::Worker(RpcError::new(kind, "no")));
        let offline = (StatusCode::SERVICE_UNAVAILABLE, ExitCode::Unreachable);
        assert_eq!(means(&|| GatewayError::Offline("atlas".into())), offline);
        assert_eq!(worker(RpcErrorKind::Unreachable), offline);
        let slow = (StatusCode::GATEWAY_TIMEOUT, ExitCode::TimedOut);
        assert_eq!(means(&|| GatewayError::TooSlow("atlas".into())), slow);
        assert_eq!(worker(RpcErrorKind::TimedOut), slow);
        let refused = (StatusCode::CONFLICT, ExitCode::Failed);
        assert_eq!(worker(RpcErrorKind::Other), refused);
        assert_eq!(worker(RpcErrorKind::TooOld), refused);
        let gone = (StatusCode::NOT_FOUND, ExitCode::Failed);
        assert_eq!(means(&|| GatewayError::NoThread), gone);
        assert_eq!(worker(RpcErrorKind::NoThread), gone);
    }
}
