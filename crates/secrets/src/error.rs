use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretErrorKind {
    /// No working store here (no keyring service, no D-Bus, timeout, store refused to start).
    Unavailable,
    /// The store exists but refused: locked, user denied.
    NotAllowed,
    /// The value is bigger than [`crate::MAX_VALUE_LEN`].
    TooLarge,
    Other,
}

/// Never contains the secret: messages are built from the kind of failure only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretError {
    pub kind: SecretErrorKind,
    pub message: String,
}

impl SecretError {
    pub fn new(kind: SecretErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let k = match self.kind {
            SecretErrorKind::Unavailable => "secret store unavailable",
            SecretErrorKind::NotAllowed => "secret store refused access",
            SecretErrorKind::TooLarge => "secret too large",
            SecretErrorKind::Other => "secret store error",
        };
        write!(f, "{k}: {}", self.message)
    }
}

impl std::error::Error for SecretError {}
