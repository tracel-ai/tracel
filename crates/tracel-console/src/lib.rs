#![deny(missing_docs)]

//! Burn-free, blocking SDK for the Tracel console domain.
//!
//! [`Console`] owns one connection to the console. Creating it performs no I/O: the first
//! request verifies the credential. Project handles are cheap views over that shared client and
//! vend backend-agnostic, project-scoped registries and services without performing I/O when
//! created.
//!
//! [`Console::from_env`] and [`ProjectHandle::from_env`] read the console, the credential and the
//! project from `TRACEL_ENV`, `TRACEL_API_KEY`, `TRACEL_NAMESPACE` and `TRACEL_PROJECT`, falling
//! back to the `tracel login` sign-in and to `tracel.toml`. [`env_from_environment`],
//! [`CredentialSource::from_env`] and [`ProjectRef::from_env`] read each of the three on its own.
//! Their `from_vars` variants, and [`ProjectHandle::from_vars`], read the variables from a lookup,
//! `tracel.toml` from a directory and the sign-in from a session store the caller gives.
//!
//! An application that keeps its own sign-in hands [`Console::connect`] an
//! [`AppSession`] over its own [`SessionStore`], through [`TracelCredentials::app_session`]: the
//! client then renews the session's access token as it expires, with the [`DeviceAuthClient`]
//! the session was given.

mod console;
mod datasets;
mod domain;
mod env;
mod error;
mod experiment;
mod inference;
mod login;
mod models;
mod wire;

pub use console::{Console, ProjectHandle};
pub use domain::{Namespace, NamespaceKind, Organization, Project, User, Visibility};
pub use env::{CredentialSource, ProjectRef, env_from_environment, env_from_vars};
pub use error::ConsoleError;
pub use login::{DeviceApproval, DeviceLogin, refresh_session, sign_out};
pub use tracel_client::console::auth::{DeviceAuthClient, IssuedAppSession};
pub use tracel_client::console::{
    AccessToken, AppSession, Env, FileSessionStore, RefreshToken, SessionStore, SessionStoreError,
    StoredAppSession, TracelCredentials,
};
