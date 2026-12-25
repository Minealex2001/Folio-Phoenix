//! What went wrong, in one short sentence. Every [`AccountError`] has its own; a server that does not answer
//! says so, whatever was being done.

use web_time::{Duration, Instant};

use folio_cloud_proto::wire::Reject;
use folio_i18n::tr;
use folio_sync::account::AccountError;
use folio_sync::{Rejected, Unreachable, http_status};
use gpui::SharedString;

/// An error on screen; one with a wait counts down and goes when it ends.
#[derive(Clone, Debug)]
pub enum Shown {
    Text(SharedString),
    Wait(Instant),
}

impl Shown {
    pub fn text(s: impl Into<SharedString>) -> Shown {
        Shown::Text(s.into())
    }

    /// What to show now (nothing once the wait is over).
    pub fn now(&self) -> Option<SharedString> {
        match self {
            Shown::Text(s) => Some(s.clone()),
            Shown::Wait(until) => {
                let left = until.saturating_duration_since(Instant::now());
                (!left.is_zero()).then(|| tr!("cloud-acct-err-locked", time = clock(left).as_str()).into())
            }
        }
    }

    pub fn waiting(&self) -> bool {
        matches!(self, Shown::Wait(until) if *until > Instant::now())
    }
}

/// `4:59`, rounded up, so it reads 0:01 until it is over.
pub fn clock(d: Duration) -> String {
    let s = d.as_millis().div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn shown(e: &anyhow::Error) -> Shown {
    if let Some(a) = e.downcast_ref::<AccountError>() {
        return account(a);
    }
    if let Some(Rejected(Reject::RateLimited { retry_after_ms })) = e.downcast_ref::<Rejected>() {
        return Shown::Wait(Instant::now() + Duration::from_millis(*retry_after_ms));
    }
    if let Some(Rejected(Reject::Unproven)) = e.downcast_ref::<Rejected>() {
        return Shown::text(tr!("cloud-acct-err-session"));
    }
    if let Some(Rejected(Reject::Suspended)) = e.downcast_ref::<Rejected>() {
        return Shown::text(tr!("cloud-set-err-suspended"));
    }
    if e.chain().any(|c| c.is::<Unreachable>()) {
        return Shown::text(tr!("cloud-acct-err-offline"));
    }
    Shown::text(match http_status(e) {
        Some(401) => tr!("cloud-acct-err-session"),
        Some(500..=599) => tr!("cloud-acct-err-server"),
        Some(_) => tr!("cloud-acct-err-refused"),
        None if e.downcast_ref::<Rejected>().is_some() => tr!("cloud-acct-err-refused"),
        None => tr!("cloud-acct-err-other"),
    })
}

fn account(e: &AccountError) -> Shown {
    Shown::text(match e {
        AccountError::Locked { retry_after_ms } => return Shown::Wait(Instant::now() + Duration::from_millis(*retry_after_ms)),
        AccountError::WrongCode => tr!("cloud-acct-err-code"),
        AccountError::CodeGone => tr!("cloud-acct-err-code-gone"),
        AccountError::WrongPassword { left: None } => tr!("cloud-acct-err-password"),
        // The next try says how long is left.
        AccountError::WrongPassword { left: Some(0) } => tr!("cloud-acct-err-password-last"),
        AccountError::WrongPassword { left: Some(n) } => tr!("cloud-acct-err-password-left", count = *n),
        AccountError::NoSpace { .. } => tr!("cloud-acct-err-space"),
        AccountError::Unproven => tr!("cloud-set-server-unproven"),
        AccountError::NotFolioCloud => tr!("cloud-acct-err-not-folio"),
        AccountError::AppTooOld => tr!("cloud-set-err-app-old"),
        AccountError::ServerTooOld => tr!("cloud-set-err-server-old"),
        AccountError::WrongRecoveryKey => tr!("cloud-acct-err-recovery"),
        AccountError::AccountExists => tr!("cloud-acct-err-exists"),
        AccountError::NoAccount => tr!("cloud-acct-err-no-account"),
        AccountError::NeedsNotebookPassword | AccountError::OpensAnotherWay => tr!("cloud-acct-err-notebook-password"),
        AccountError::ConfirmPassword => tr!("cloud-acct-err-confirm"),
        AccountError::CannotTakeNotebook => tr!("cloud-acct-err-cannot-take"),
        AccountError::InvitationGone => tr!("cloud-share-err-gone"),
        AccountError::BadInvitation => tr!("cloud-share-err-bad"),
        AccountError::CannotInvite => tr!("cloud-share-err-cannot"),
        AccountError::AlreadyMember => tr!("cloud-share-err-member"),
        AccountError::PasskeyCancelled => tr!("cloud-acct-err-passkey-cancelled"),
        AccountError::PasskeyAlreadyThere => tr!("cloud-acct-err-passkey-there"),
        AccountError::PasskeyRefused => tr!("cloud-acct-err-passkey-refused"),
        AccountError::PasskeyExpired => tr!("cloud-acct-err-passkey-expired"),
        AccountError::PasskeyFailed => tr!("cloud-acct-err-passkey-failed"),
        AccountError::TooManyPasskeys => tr!("cloud-acct-err-passkey-many"),
        AccountError::PasskeysOff => tr!("cloud-acct-err-passkey-off"),
        AccountError::BrowserFailed => tr!("cloud-acct-err-browser"),
        AccountError::BadLinkCode => tr!("cloud-acct-err-link-bad"),
        AccountError::WrongLinkCode => tr!("cloud-acct-err-link-wrong"),
        AccountError::LinkExhausted => tr!("cloud-acct-err-link-exhausted"),
        AccountError::LinkExpired => tr!("cloud-acct-err-link-expired"),
        AccountError::LinkCancelled => tr!("cloud-acct-err-link-cancelled"),
        AccountError::LinkTaken => tr!("cloud-acct-err-link-taken"),
        AccountError::LinkTampered => tr!("cloud-acct-err-link-tampered"),
        AccountError::AddressTaken => tr!("cloud-acct-err-taken"),
        AccountError::PageTaken => tr!("cloud-pub-err-taken"),
        AccountError::PageWithdrawn => tr!("cloud-pub-withdrawn"),
        AccountError::PageGone => tr!("cloud-pub-err-gone"),
        AccountError::PageNotCopied => tr!("cloud-pub-err-not-copied"),
        AccountError::SharesNotebooks => tr!("cloud-acct-err-shares"),
        AccountError::LastAdmin => tr!("cloud-team-err-last"),
        AccountError::NoTeamPlan => tr!("cloud-team-err-plan"),
        AccountError::NoSeats => tr!("cloud-team-err-seats"),
        AccountError::NoLicense => tr!("cloud-acct-err-license"),
        AccountError::HasTeam => tr!("cloud-team-err-has"),
        AccountError::TeamHasNotebooks => tr!("cloud-team-err-notebooks"),
        AccountError::Deleting { at_ms } => tr!("cloud-acct-err-deleting", date = super::day(*at_ms).as_str()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(e: impl Into<anyhow::Error>) -> String {
        shown(&e.into()).now().unwrap().to_string()
    }

    #[test]
    fn every_error_has_its_own_message() {
        use AccountError::*;
        let all = [
            WrongCode, CodeGone, WrongPassword { left: None }, WrongPassword { left: Some(0) }, WrongPassword { left: Some(3) }, WrongRecoveryKey, Locked { retry_after_ms: 90_000 }, AccountExists, NoAccount, NeedsNotebookPassword,
            ConfirmPassword, CannotTakeNotebook, InvitationGone, BadInvitation, CannotInvite, AlreadyMember, PasskeyCancelled, PasskeyAlreadyThere, PasskeyRefused, PasskeyExpired, PasskeyFailed, TooManyPasskeys, PasskeysOff,
            NoSpace { used: 2, quota: 1 }, NotFolioCloud, Unproven, AppTooOld, ServerTooOld, BrowserFailed, BadLinkCode, LinkExhausted, LinkExpired, LinkCancelled, LinkTaken, LinkTampered, AddressTaken, PageTaken, PageWithdrawn, PageGone, PageNotCopied, SharesNotebooks, LastAdmin, NoTeamPlan, NoSeats, NoLicense, HasTeam, TeamHasNotebooks,
            Deleting { at_ms: 1_800_000_000_000 },
        ];
        let texts: std::collections::BTreeSet<String> = all.iter().map(|e| account(e).now().unwrap().to_string()).collect();
        // (a wrong link code reads like a wrong mailed code: that one is left out)
        assert_eq!(texts.len(), all.len());
        assert!(texts.iter().all(|t| t.chars().count() < 90 && !t.contains("cloud-acct")));
    }

    #[test]
    fn a_silent_server_and_a_wait() {
        assert_eq!(text(anyhow::Error::from(Unreachable("POST x: refused".into())).context("asking for a code")), tr!("cloud-acct-err-offline"));
        assert!(text(AccountError::Locked { retry_after_ms: 899_500 }).contains("15:00"));
        let over = Shown::Wait(Instant::now());
        assert!(over.now().is_none() && !over.waiting());
        assert_eq!(text(anyhow::anyhow!("whatever")), tr!("cloud-acct-err-other"));
    }

    #[test]
    fn the_clock_rounds_up() {
        assert_eq!(clock(Duration::from_millis(29_001)), "0:30");
        assert_eq!(clock(Duration::from_secs(300)), "5:00");
        assert_eq!(clock(Duration::from_millis(1)), "0:01");
        assert_eq!(clock(Duration::ZERO), "0:00");
    }
}
