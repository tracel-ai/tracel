use std::path::PathBuf;

use tracel_client::error::{ApiErrorBody, ApiErrorCode, ClientError};

/// Errors produced while configuring, authenticating with or calling the console.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ConsoleError {
    /// The console base URL is malformed or cannot be used for HTTP requests.
    #[error("invalid console URL: {0}")]
    InvalidUrl(String),
    /// A request could not reach the console or receive its response.
    #[error("console transport failed: {0}")]
    Transport(String),
    /// The credential is no longer accepted by the console: an API key that expired or was
    /// deleted, or an app session that ended or was signed out.
    #[error("the console no longer accepts this credential")]
    SessionExpired,
    /// The stored sign-in could not be read, written or locked.
    #[error("the stored sign-in could not be used: {0}")]
    SessionStore(String),
    /// An environment variable holds a value the SDK does not accept.
    #[error("invalid {variable} value `{value}`: expected {expected}")]
    InvalidSetting {
        /// The environment variable.
        variable: &'static str,
        /// The value it holds.
        value: String,
        /// The values it accepts.
        expected: &'static str,
    },
    /// Neither `TRACEL_API_KEY` nor a `tracel login` sign-in provides a credential.
    #[error("no credentials found: set TRACEL_API_KEY or run `tracel login`")]
    NoCredentials,
    /// Neither `TRACEL_NAMESPACE` nor `tracel.toml` names the project's owner namespace.
    #[error(
        "no namespace found: set TRACEL_NAMESPACE, or `namespace` in tracel.toml \
         (expected keys: `namespace` and `project`)"
    )]
    NoNamespace,
    /// Neither `TRACEL_PROJECT` nor `tracel.toml` names the project.
    #[error(
        "no project found: set TRACEL_PROJECT, or `project` in tracel.toml \
         (expected keys: `namespace` and `project`)"
    )]
    NoProject,
    /// The `tracel.toml` that would name the project cannot be read, or is not valid TOML.
    #[error("could not read {}: {reason}", path.display())]
    InvalidTracelToml {
        /// The file.
        path: PathBuf,
        /// Why it cannot be used.
        reason: String,
    },
    /// The credential cannot be used for this request: an API key reaches project data only.
    #[error("this credential cannot be used for this request; API keys reach project data only")]
    CredentialNotAllowed,
    /// The API key was created in another namespace than the requested project's. The
    /// console's message names both namespaces.
    #[error("{0}")]
    ApiKeyOutsideItsNamespace(String),
    /// The namespace's plan has reached one of its limits, such as its storage. The console's
    /// message names the limit.
    #[error("{0}")]
    LimitReached(String),
    /// No such resource. The console answers the same way for resources that exist but are
    /// private, so the two cannot be told apart.
    #[error("the console has no such resource")]
    NotFound,
    /// The user refused the sign-in.
    #[error("the sign-in was denied")]
    LoginDenied,
    /// The user did not answer before the codes expired.
    #[error("the sign-in expired before it was approved")]
    LoginExpired,
    /// The stored refresh token was refused, so the session cannot be renewed.
    #[error("the refresh token was rejected; sign in again")]
    RefreshRejected,
    /// The console response did not match its documented contract.
    #[error("invalid console response: {0}")]
    InvalidResponse(String),
    /// The console returned an unsuccessful status without a more specific SDK meaning.
    #[error("console returned HTTP {status}: {message}")]
    Server {
        /// HTTP status code returned by the console.
        status: u16,
        /// Human-readable response detail, when one was available.
        message: String,
    },
}

impl ConsoleError {
    /// Returns whether the error means the caller must obtain a new session.
    pub fn is_session_expired(&self) -> bool {
        matches!(self, Self::SessionExpired)
    }
}

impl From<ClientError> for ConsoleError {
    fn from(error: ClientError) -> Self {
        if client_error_is_not_found(&error) {
            return Self::NotFound;
        }
        match error {
            ClientError::Unauthenticated | ClientError::AppSessionEnded => Self::SessionExpired,
            ClientError::SessionStore(reason) => Self::SessionStore(reason),
            ClientError::CredentialNotAllowed => Self::CredentialNotAllowed,
            ClientError::ApiKeyOutsideItsNamespace(message) => {
                Self::ApiKeyOutsideItsNamespace(message)
            }
            ClientError::ApiError { status, .. } if status == reqwest::StatusCode::UNAUTHORIZED => {
                Self::SessionExpired
            }
            ClientError::ApiError {
                body:
                    ApiErrorBody {
                        code: ApiErrorCode::LimitReached,
                        message,
                    },
                ..
            } => Self::LimitReached(message),
            ClientError::ApiError { status, body } => Self::Server {
                status: status.as_u16(),
                message: body.to_string(),
            },
            ClientError::Serialization(error) => Self::InvalidResponse(error.to_string()),
            ClientError::InternalServerError => Self::Server {
                status: reqwest::StatusCode::INTERNAL_SERVER_ERROR.as_u16(),
                message: "internal server error".to_string(),
            },
            ClientError::UnknownError(message) => Self::Transport(message),
            error => Self::Transport(error.to_string()),
        }
    }
}

pub fn client_error_is_not_found(error: &ClientError) -> bool {
    match error {
        ClientError::ApiError { status, body } => {
            matches!(
                *status,
                reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::NOT_FOUND
            ) && !matches!(body.code, ApiErrorCode::LimitReached)
        }
        error => error.is_not_found(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_used_outside_its_namespace_reads_as_the_console_message() {
        let message = "This API key belongs to the `test` namespace and cannot reach `tracel-ai`: \
                       use a key created in `tracel-ai`";

        let error = ConsoleError::from(ClientError::ApiKeyOutsideItsNamespace(message.to_string()));

        assert!(matches!(&error, ConsoleError::ApiKeyOutsideItsNamespace(_)));
        assert_eq!(error.to_string(), message);
    }

    #[test]
    fn a_reached_limit_reads_as_the_console_message_and_not_as_a_missing_resource() {
        let message = "Limit reached: CLOUD_STORAGE_LIMIT_REACHED";

        let error = ConsoleError::from(ClientError::ApiError {
            status: reqwest::StatusCode::FORBIDDEN,
            body: ApiErrorBody {
                code: ApiErrorCode::LimitReached,
                message: message.to_string(),
            },
        });

        assert!(matches!(&error, ConsoleError::LimitReached(_)));
        assert_eq!(error.to_string(), message);
    }
}
