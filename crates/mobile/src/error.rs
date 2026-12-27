//! What failed, as the person reads it.

use folio_i18n::tr;
use folio_store::CryptoError;
use folio_sync::{AccountError, Rejected, SyncProblem, Unreachable};
use folio_cloud_proto::wire::Reject;

/// `text` is already in the language of the phone.
#[derive(Clone, Debug, thiserror::Error, uniffi::Error)]
pub enum Problem {
    #[error("{text}")]
    Offline { text: String },
    /// The notebook has a password, and none was given.
    #[error("{text}")]
    NeedsPassword { text: String },
    /// The password of the account has to be said for this, and has not been in a while.
    #[error("{text}")]
    Confirm { text: String },
    #[error("{text}")]
    WrongSecret { text: String },
    /// The account is being deleted: it can still be kept ([`crate::Folio::keep_account`]).
    #[error("{text}")]
    Deleting { text: String },
    /// The file of a notebook is: there may be a backup, and something of it can be read ([`crate::Folio::rescue`]).
    #[error("{text}")]
    Damaged { text: String },
    #[error("{text}")]
    Other { text: String },
}

impl Problem {
    /// Something was asked out of its order: the way to go is to start again.
    pub(crate) fn again() -> Problem {
        Problem::Other { text: tr!("cloud-acct-err-session") }
    }

    /// Why there is no server at `host`.
    pub(crate) fn server(e: anyhow::Error, host: &str) -> Problem {
        use folio_sync::find::FindError::*;
        let text = match e.downcast_ref() {
            Some(Address) => tr!("cloud-set-server-bad"),
            Some(Bare) => tr!("cloud-set-server-bare"),
            Some(Other) => tr!("cloud-set-server-other"),
            Some(Nobody) => tr!("cloud-set-server-silent", host = host),
            None => match Problem::from(e) {
                Problem::Offline { .. } => tr!("cloud-set-server-silent", host = host),
                p => return p,
            },
        };
        Problem::Other { text }
    }

    pub(crate) fn is_offline(&self) -> bool {
        matches!(self, Problem::Offline { .. })
    }
}

fn wait(ms: u64) -> Problem {
    Problem::WrongSecret { text: tr!("cloud-set-err-wait", minutes = ms.div_ceil(60_000).max(1) as i64) }
}

impl From<anyhow::Error> for Problem {
    fn from(e: anyhow::Error) -> Problem {
        let other = |text| Problem::Other { text };
        let wrong = |text| Problem::WrongSecret { text };
        folio_log::warn("phone: a call failed", &[("error", folio_log::err(&e))]);
        if let Some(a) = e.downcast_ref::<AccountError>() {
            use AccountError::*;
            return match a {
                WrongCode => wrong(tr!("cloud-acct-err-code")),
                CodeGone => wrong(tr!("cloud-acct-err-code-gone")),
                WrongPassword { left: Some(0) } => wrong(tr!("cloud-acct-err-password-last")),
                WrongPassword { left: Some(n) } => wrong(tr!("cloud-acct-err-password-left", count = *n)),
                WrongPassword { left: None } => wrong(tr!("cloud-acct-err-password")),
                WrongRecoveryKey => wrong(tr!("cloud-acct-err-recovery")),
                Locked { retry_after_ms } => wait(*retry_after_ms),
                NeedsNotebookPassword | OpensAnotherWay => Problem::NeedsPassword { text: tr!("cloud-acct-err-notebook-password") },
                ConfirmPassword => Problem::Confirm { text: tr!("cloud-acct-err-confirm") },
                AccountExists => other(tr!("cloud-acct-err-exists")),
                NoAccount => other(tr!("cloud-acct-err-no-account")),
                NoSpace { .. } => other(tr!("cloud-acct-err-space")),
                NotFolioCloud => other(tr!("cloud-acct-err-not-folio")),
                Unproven => other(tr!("cloud-set-server-unproven")),
                AppTooOld => other(tr!("cloud-set-err-app-old")),
                ServerTooOld => other(tr!("cloud-set-err-server-old")),
                Deleting { .. } => Problem::Deleting { text: tr!("mobile-err-deleting") },
                PasskeyCancelled => other(tr!("cloud-acct-err-passkey-cancelled")),
                PasskeyAlreadyThere => other(tr!("mobile-passkey-there")),
                PasskeyRefused => other(tr!("cloud-acct-err-passkey-refused")),
                PasskeyExpired => other(tr!("cloud-acct-err-passkey-expired")),
                PasskeyFailed => other(tr!("cloud-acct-err-passkey-failed")),
                TooManyPasskeys => other(tr!("cloud-acct-err-passkey-many")),
                PasskeysOff => other(tr!("cloud-acct-err-passkey-off")),
                InvitationGone => other(tr!("cloud-share-err-gone")),
                BadInvitation => other(tr!("cloud-share-err-bad")),
                CannotInvite => other(tr!("cloud-share-err-cannot")),
                AlreadyMember => other(tr!("cloud-share-err-member")),
                CannotTakeNotebook => other(tr!("mobile-share-cannot-take")),
                SharesNotebooks => other(tr!("cloud-yours-shared-sub")),
                PageTaken => other(tr!("cloud-pub-err-taken")),
                PageWithdrawn => other(tr!("cloud-pub-withdrawn")),
                PageGone => other(tr!("cloud-pub-err-gone")),
                PageNotCopied => other(tr!("cloud-pub-err-not-copied")),
                LastAdmin => other(tr!("cloud-team-err-last")),
                NoTeamPlan => other(tr!("cloud-team-err-plan")),
                HasTeam => other(tr!("cloud-team-err-has")),
                TeamHasNotebooks => other(tr!("cloud-team-err-notebooks")),
                NoSeats => other(tr!("cloud-team-err-seats")),
                NoLicense => other(tr!("cloud-acct-err-license")),
                _ => other(tr!("cloud-acct-err-other")),
            };
        }
        match e.downcast_ref::<CryptoError>() {
            Some(CryptoError::WrongPassword) => return wrong(tr!("cloud-acct-err-password")),
            Some(CryptoError::WrongRecoveryKey | CryptoError::RecoveryKeyMalformed) => return wrong(tr!("cloud-acct-err-recovery")),
            Some(CryptoError::LockedOut { retry_after_ms }) => return wait(*retry_after_ms),
            Some(CryptoError::PasswordRequired) => return Problem::NeedsPassword { text: tr!("cloud-acct-err-notebook-password") },
            _ => {}
        }
        if let Some(Rejected(r)) = e.downcast_ref::<Rejected>() {
            return match r {
                Reject::QuotaExceeded { .. } => other(tr!("cloud-acct-err-space")),
                Reject::NotMember | Reject::ReadOnly => other(tr!("cloud-set-err-member")),
                Reject::UnknownNotebook => other(tr!("cloud-set-err-gone")),
                Reject::Suspended => other(tr!("cloud-set-err-suspended")),
                Reject::RateLimited { retry_after_ms } => wait(*retry_after_ms),
                _ => other(tr!("cloud-acct-err-refused")),
            };
        }
        if e.chain().any(|c| c.is::<Unreachable>()) {
            return Problem::Offline { text: tr!("cloud-acct-err-offline") };
        }
        other(tr!("cloud-acct-err-other"))
    }
}

/// Why a notebook does not sync.
pub(crate) fn problem_text(p: Option<&SyncProblem>) -> String {
    match p {
        Some(SyncProblem::NoSpace { .. }) => tr!("cloud-set-err-quota"),
        Some(SyncProblem::TooLarge { .. }) => tr!("cloud-set-err-large"),
        Some(SyncProblem::Deleted) => tr!("cloud-set-err-gone"),
        Some(SyncProblem::Removed) => tr!("cloud-set-err-member"),
        Some(SyncProblem::Suspended) => tr!("cloud-set-err-suspended"),
        Some(SyncProblem::AppTooOld) => tr!("cloud-set-err-app-old"),
        Some(SyncProblem::ServerTooOld) => tr!("cloud-set-err-server-old"),
        Some(SyncProblem::SessionEnded) => tr!("cloud-set-ended"),
        Some(SyncProblem::Other | SyncProblem::OpensAnotherWay) | None => tr!("cloud-set-err-sync"),
    }
}
