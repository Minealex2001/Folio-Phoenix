//! Updates, the app side: one [`Updater`] (crate `folio-update`) per data folder, checks (on demand
//! and automatic), downloads with progress, the busy flags and notebooks for the backup gate, and
//! quitting when the new version takes over. The pane of Ajustes › Actualizaciones and the status-bar
//! entry are in `update_ui.rs`. Nothing here depends on the operating system.
//!
//! Every engine call blocks (network, disk, hashing): they all run on the background executor with
//! the `Updater` in an `Arc`.
//!
//! Debug builds never update themselves (`UpdateError::DevBuild`). To exercise the whole flow anyway,
//! a debug-only test hook builds the updater against a local server (see [`test_updater`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use web_time::{Duration, Instant};

use folio_store::Dek;
use folio_update::download::VerifiedFile;
use folio_update::{
    Applied, ApplyStep, Busy, Channel, Decision, Edition, GateNotebook, InstallKind, Offer, Phase, Target, UpdateError, Updater,
};
use gpui::prelude::*;
use gpui::{Context, Task};

use crate::app::FolioApp;
use crate::clock::Clock;

/// The first automatic check (and the resume of a cut download) waits this long after start, so it
/// never competes with opening the notebook.
const FIRST_POLL_AFTER: Duration = Duration::from_secs(20);
/// How often the app asks the engine whether an automatic check is due (the engine decides: at most
/// every `AUTO_CHECK_EVERY_MS`). Cheap: a lock and a comparison.
const POLL_EVERY: Duration = Duration::from_secs(60);

// ------------------------------------------------------------------ pure helpers (tested)

/// A release as the interface shows it (from an offer or from the download in the state).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// RFC 3339 as published.
    pub date: String,
    pub notes: String,
    pub channel: Channel,
    /// Installs the other app apart instead of updating this one.
    pub side_install: bool,
}

impl Release {
    fn of_offer(o: &Offer) -> Release {
        Release {
            version: o.version.to_string(),
            date: o.index.date.clone(),
            notes: o.index.notes.clone(),
            channel: o.index.channel,
            side_install: o.side_install,
        }
    }

    fn of_target(t: &Target) -> Release {
        Release { version: t.version.clone(), date: t.date.clone(), notes: t.notes.clone(), channel: t.channel, side_install: t.side_install }
    }

    /// «Folio Nightly» for a side install from Folio, «Folio» from Folio Nightly.
    pub fn other_app(&self) -> &'static str {
        folio_update::channel::identity_of(self.channel.edition()).display_name
    }
}

/// Where an update stands, for the pane and the status bar.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Nothing to install (or not checked yet).
    Nothing,
    /// A check found it; not downloaded.
    Offered(Release),
    /// Downloading now (`running`) or cut and waiting for a resume.
    Downloading { rel: Release, done: u64, total: u64, running: bool },
    /// Downloaded and verified: «Reiniciar para actualizar».
    Ready { rel: Release, needs_backup: bool },
    /// Backing up the notebooks or handing over to the installer.
    Applying { rel: Release, step: Option<ApplyStep> },
}

impl Stage {
    /// A number per kind of stage (replays the entrance when it changes).
    pub fn key(&self) -> usize {
        match self {
            Stage::Nothing => 0,
            Stage::Offered(_) => 1,
            Stage::Downloading { running: true, .. } => 2,
            Stage::Downloading { running: false, .. } => 3,
            Stage::Ready { .. } => 4,
            Stage::Applying { .. } => 5,
        }
    }
}

/// The stage from the engine's phase, the last decision of this session and what runs now.
/// `download`: (done, total) while a download job runs; `applying`: Some(step so far) while applying.
pub fn stage_of(
    phase: &Phase,
    decision: Option<&Decision>,
    download: Option<(u64, u64)>,
    applying: Option<Option<ApplyStep>>,
    needs_backup: bool,
) -> Stage {
    let from_phase = match phase {
        Phase::Downloading { target, .. } | Phase::Ready { target, .. } | Phase::Applying { target, .. } => Some(target),
        Phase::Idle => None,
    };
    let offered = match decision {
        Some(Decision::Available(o)) => Some(o),
        _ => None,
    };
    if let Some(step) = applying {
        if let Some(rel) = from_phase.map(Release::of_target).or_else(|| offered.map(Release::of_offer)) {
            return Stage::Applying { rel, step };
        }
    }
    match phase {
        Phase::Downloading { target, .. } => {
            let (done, total) = download.unwrap_or((0, target.asset.size));
            Stage::Downloading { rel: Release::of_target(target), done, total: if total == 0 { target.asset.size } else { total }, running: download.is_some() }
        }
        Phase::Ready { target, .. } => Stage::Ready { rel: Release::of_target(target), needs_backup },
        _ => match (offered, download) {
            // A download that has not written its state yet.
            (Some(o), Some((done, total))) => Stage::Downloading { rel: Release::of_offer(o), done, total: if total == 0 { o.asset.size } else { total }, running: true },
            (Some(o), None) => Stage::Offered(Release::of_offer(o)),
            _ => Stage::Nothing,
        },
    }
}

/// What the status bar shows (nothing when there is nothing that matters).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Downloading(u32),
    Ready,
    Applying,
    Error,
}

/// `error_shown`: the last error is set and is not just «this build cannot update itself».
pub fn status_kind(stage: &Stage, error_shown: bool) -> Option<StatusKind> {
    match stage {
        Stage::Applying { .. } => Some(StatusKind::Applying),
        Stage::Downloading { done, total, running: true, .. } => Some(StatusKind::Downloading(percent(*done, *total))),
        Stage::Ready { .. } => Some(StatusKind::Ready),
        _ if error_shown => Some(StatusKind::Error),
        _ => None,
    }
}

/// 0..=100.
pub fn percent(done: u64, total: u64) -> u32 {
    if total == 0 { 0 } else { ((done.min(total) as f64 / total as f64) * 100.).floor() as u32 }
}

/// «12,4 MB de 80,1 MB · 15 %».
pub fn bytes_progress(done: u64, total: u64) -> String {
    if total == 0 {
        return crate::backups::size_label(done);
    }
    folio_i18n::tr!("data-update-bytes-progress", done = crate::backups::size_label(done.min(total)).as_str(), total = crate::backups::size_label(total).as_str(), pct = percent(done, total) as i64)
}

/// «Folio 0.1.0 · Beta» (the channel this Folio follows), «Folio Nightly 0.1.0-nightly.…»,
/// «Folio (desarrollo) 0.1.0». While Folio follows Nightly (which installs apart), the channel of
/// this copy is told by its version: a pre-release is a Beta.
pub fn version_title(display_name: &str, edition: Edition, version: &str, followed: Channel) -> String {
    match edition {
        Edition::Main => {
            let kind = match followed {
                Channel::Stable | Channel::Beta => followed.label(),
                Channel::Nightly if version.contains('-') => Channel::Beta.label(),
                Channel::Nightly => Channel::Stable.label(),
            };
            format!("{display_name} {version} · {kind}")
        }
        Edition::Nightly | Edition::Dev => format!("{display_name} {version}"),
    }
}

/// The plain warning under the channel selector, when the channel chosen is another installation.
pub fn channel_note(edition: Edition, channel: Channel) -> Option<&'static str> {
    match (edition, channel) {
        (Edition::Main | Edition::Dev, Channel::Nightly) => Some(folio_i18n::tr_static!("data-update-note-nightly")),
        (Edition::Nightly, Channel::Stable | Channel::Beta) => Some(folio_i18n::tr_static!("data-update-note-stable")),
        _ => None,
    }
}

/// The result of the last check, in a sentence (None when it found something to install).
pub fn decision_text(d: &Decision, channel: Channel) -> Option<String> {
    match d {
        Decision::UpToDate => Some(folio_i18n::tr!("data-update-up-to-date", channel = channel.label())),
        Decision::NothingPublished => Some(folio_i18n::tr!("data-update-nothing-published", channel = channel.label())),
        Decision::WaitForChannel { installed, channel_latest } => Some(folio_i18n::tr!("data-update-wait", installed = installed.to_string().as_str(), channel = channel.label(), latest = channel_latest.to_string().as_str())),
        Decision::NoAssetForPlatform { version } => Some(folio_i18n::tr!("data-update-no-asset", version = version.to_string().as_str())),
        Decision::Available(_) => None,
    }
}

/// «11 dic 2026» from an RFC 3339 date; the text as it is if it is not one.
pub fn release_date(s: &str) -> String {
    let parts: Vec<&str> = s.get(..10).unwrap_or("").split('-').collect();
    if let [y, m, d] = parts[..]
        && let (Ok(y), Ok(m), Ok(d)) = (y.parse::<u32>(), m.parse::<usize>(), d.parse::<u32>())
        && (1..=12).contains(&m)
    {
        let month = folio_i18n::tr(&format!("common-month-short-{m}"));
        return folio_i18n::tr!("data-update-release-date", day = d as i64, month = month.as_str(), year = y as i64);
    }
    s.to_string()
}

/// The progress of applying: (sentence, fraction).
pub fn apply_label(step: Option<ApplyStep>) -> (String, f32) {
    match step {
        None => (folio_i18n::tr!("data-update-preparing"), 0.),
        Some(ApplyStep::BackingUp { done, of }) => {
            let n = of.max(1);
            (folio_i18n::tr!("data-update-backing-up", n = (done + 1).min(n) as i64, total = n as i64), done as f32 / n as f32)
        }
        Some(ApplyStep::Installing) => (folio_i18n::tr!("data-update-installing"), 1.),
    }
}

/// One line of the release notes: (is a heading, text). Light Markdown: `#` headings, `-`/`*` lists,
/// `**` emphasis markers dropped.
pub fn note_lines(notes: &str) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = Vec::new();
    for raw in notes.lines() {
        let line = raw.trim_end().replace("**", "");
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            // One blank line at most, never first.
            if out.last().is_some_and(|(_, l)| !l.is_empty()) {
                out.push((false, String::new()));
            }
            continue;
        }
        if trimmed.starts_with('#') {
            out.push((true, trimmed.trim_start_matches('#').trim().to_string()));
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            out.push((false, format!("• {}", rest.trim())));
        } else {
            out.push((false, trimmed.to_string()));
        }
    }
    while out.last().is_some_and(|(_, l)| l.is_empty()) {
        out.pop();
    }
    out
}

/// What must finish before an update can be applied.
pub fn busy_from(meeting: bool, backup_or_restore: bool, import_export: bool) -> Busy {
    Busy { meeting, backup: backup_or_restore, import: import_export }
}

// ------------------------------------------------------------------ state

/// Download progress shared with the background job.
#[derive(Default)]
struct DlProg {
    done: AtomicU64,
    total: AtomicU64,
}

/// Apply progress: step 0 nothing yet, 1 backing up, 2 installing.
#[derive(Default)]
struct ApplyProg {
    step: AtomicU8,
    done: AtomicU64,
    of: AtomicU64,
}

impl ApplyProg {
    fn set(&self, s: ApplyStep) {
        match s {
            ApplyStep::BackingUp { done, of } => {
                self.done.store(done as u64, Ordering::Relaxed);
                self.of.store(of as u64, Ordering::Relaxed);
                self.step.store(1, Ordering::Relaxed);
            }
            ApplyStep::Installing => self.step.store(2, Ordering::Relaxed),
        }
    }

    fn get(&self) -> Option<ApplyStep> {
        match self.step.load(Ordering::Relaxed) {
            1 => Some(ApplyStep::BackingUp { done: self.done.load(Ordering::Relaxed) as usize, of: self.of.load(Ordering::Relaxed) as usize }),
            2 => Some(ApplyStep::Installing),
            _ => None,
        }
    }
}

struct DlJob {
    prog: Arc<DlProg>,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

struct ApplyJob {
    prog: Arc<ApplyProg>,
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

/// The app's update state (a field of `FolioApp`).
pub(crate) struct UpdateGlue {
    pub(crate) updater: Option<Arc<Updater>>,
    started: Instant,
    last_poll: Option<Instant>,
    checking: Option<Task<()>>,
    /// The last check of this session (cleared when it fails or the channel changes).
    decision: Option<Decision>,
    download: Option<DlJob>,
    apply: Option<ApplyJob>,
    /// A channel chosen while a download ran: applied once the cancelled download has stopped.
    pending_channel: Option<Channel>,
    /// «Folio se ha actualizado a X», shown in the pane for this session.
    just_updated: Option<String>,
}

impl UpdateGlue {
    /// The updater for this data folder (None: no data folder could be found).
    pub(crate) fn new(data_dir: Option<&Path>) -> Self {
        let updater = data_dir.map(|d| Arc::new(open_updater(d)));
        if let Some(u) = &updater {
            crate::crash::set_channel(u.channel().id());
            crate::diag::info(
                "update: updater ready",
                &[
                    ("app", crate::diag::text(u.identity().display_name)),
                    ("version", crate::diag::text(u.installed().to_string())),
                    ("channel", crate::diag::text(u.channel().id())),
                    ("cannot_update", crate::diag::text(u.blocker().map(|b| b.to_string()).unwrap_or_else(|| "-".into()))),
                ],
            );
        }
        Self {
            updater,
            started: Instant::now(),
            last_poll: None,
            checking: None,
            decision: None,
            download: None,
            apply: None,
            pending_channel: None,
            just_updated: None,
        }
    }
}

fn open_updater(data: &Path) -> Updater {
    #[cfg(debug_assertions)]
    if let Some(u) = test_updater(data) {
        return u;
    }
    Updater::open(data)
}

/// Debug builds only: an updater against a local test server, so the whole flow (check, download,
/// backup gate, apply, restart) can be tried with `folio-sign` and any static HTTP server on
/// 127.0.0.1. Variables:
/// - `FOLIO_UPDATE_TEST_BASE`: base URL of the indexes, e.g. `http://127.0.0.1:8000` (serves
///   `folio-update-<channel>.json`). The file URLs inside may be `http://127.0.0.1:<port>/…` (accepted
///   by debug builds only) or HTTPS on GitHub's release hosts.
/// - `FOLIO_UPDATE_TEST_KEY`: base64 public key the indexes are signed with.
/// - `FOLIO_UPDATE_TEST_VERSION` (optional): the installed version to pretend (default: this build's).
/// - `FOLIO_UPDATE_TEST_EDITION` (optional): `main` (default) or `nightly`.
/// - `FOLIO_UPDATE_TEST_INSTALL` (optional): a dummy file standing in for the installed program; it is
///   replaced like an AppImage (on Unix the new file is then started with `--updated`). Without it the
///   build folder cannot replace itself and applying says so.
#[cfg(debug_assertions)]
fn test_updater(data: &Path) -> Option<Updater> {
    test_updater_with(data, &|k| std::env::var(k).ok())
}

#[cfg(debug_assertions)]
fn test_updater_with(data: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<Updater> {
    use folio_update::download::Fetcher;
    use folio_update::index::{PublicKey, TrustedKeys, current_platform};
    use folio_update::{Version, current_version};
    let var = |k: &str| env(k).filter(|v| !v.trim().is_empty());
    let base = var("FOLIO_UPDATE_TEST_BASE")?;
    let key = var("FOLIO_UPDATE_TEST_KEY").and_then(|k| PublicKey::from_base64(&k));
    if key.is_none() {
        crate::diag::warn("update: FOLIO_UPDATE_TEST_BASE needs a valid FOLIO_UPDATE_TEST_KEY (base64 public key)", &[]);
    }
    let installed = var("FOLIO_UPDATE_TEST_VERSION").and_then(|v| Version::parse(&v)).unwrap_or_else(current_version);
    let edition = if var("FOLIO_UPDATE_TEST_EDITION").is_some_and(|e| e.eq_ignore_ascii_case("nightly")) { Edition::Nightly } else { Edition::Main };
    let install = match var("FOLIO_UPDATE_TEST_INSTALL") {
        Some(p) => InstallKind::AppImage { path: PathBuf::from(p) },
        None => folio_update::apply::detect_install(),
    };
    crate::diag::info("update: test updater", &[("base", crate::diag::text(&base)), ("installed", crate::diag::text(installed.to_string())), ("edition", crate::diag::text(format!("{edition:?}")))]);
    Some(Updater::with(
        data,
        folio_update::channel::identity_of(edition),
        installed,
        key.map(|k| TrustedKeys::new(vec![k])),
        // Index and files over plain HTTP from the loopback (debug builds only), or files from
        // GitHub's release hosts over HTTPS.
        Fetcher::for_tests(&[&["127.0.0.1", "localhost"][..], folio_update::download::GITHUB_HOSTS].concat()),
        base.trim_end_matches('/').to_string(),
        current_platform(),
        install,
    ))
}

/// What Ajustes › Actualizaciones asks for.
#[derive(Clone, Debug)]
pub enum UpdateAction {
    SetChannel(Channel),
    SetAuto(bool),
    CheckNow,
    Download,
    /// Resume a cut download.
    Resume,
    /// Cancel the download, or the backups before applying.
    Cancel,
    /// «Reiniciar para actualizar» / «Instalar Folio Nightly».
    Apply,
    /// «Mover a Aplicaciones» / «Añadir a las aplicaciones» (`relocate_ui.rs`).
    MoveToPlace,
}

/// A snapshot of everything the pane shows.
#[derive(Clone, Debug)]
pub struct UpdatePane {
    /// «Folio 0.1.0 · Beta».
    pub title: String,
    pub edition: Edition,
    pub channel: Channel,
    pub auto_check: bool,
    /// Why this build cannot update itself (the check is disabled).
    pub blocker: Option<String>,
    /// Offer «Abrir la página de descargas» (a release build that cannot update itself).
    pub download_page: bool,
    pub checking: bool,
    /// «10 dic 2026, 14:30».
    pub last_check: Option<String>,
    pub last_check_ms: i64,
    pub last_error: Option<String>,
    /// The result of the last check of this session, when it found nothing to install.
    pub result: Option<String>,
    pub stage: Stage,
    /// This copy cannot replace itself (not installed by the installer…), with the reason.
    pub install_problem: Option<String>,
    /// What must finish before applying.
    pub busy_reason: Option<&'static str>,
    pub just_updated: Option<String>,
    /// This copy is out of its place (macOS: not in Applications; Linux: a loose AppImage): the title and the
    /// detail of the row that offers to move it (`relocate_ui.rs`).
    pub relocate: Option<(String, String)>,
}

// ------------------------------------------------------------------ the app

impl FolioApp {
    fn updater(&self) -> Option<Arc<Updater>> {
        self.upd.updater.clone()
    }

    /// Once, when the app starts: «Folio se ha actualizado a X» (an update that did not take is
    /// already the last error, set by the engine).
    pub(crate) fn update_started(&mut self, cx: &mut Context<Self>) {
        let Some(u) = self.updater() else { return };
        if let Some((_, to)) = u.state().just_updated {
            crate::diag::info("update: Folio has been updated", &[("to_version", crate::diag::text(&to))]);
            self.toast_info(folio_i18n::tr!("data-update-updated-to", version = to.as_str()), cx);
            self.upd.just_updated = Some(to);
            u.dismiss_just_updated();
        }
    }

    /// From `tick` (every 120 ms): progress while something runs; now and then the automatic check.
    pub(crate) fn update_tick(&mut self, cx: &mut Context<Self>) {
        // The page is always the server's last one.
        if cfg!(target_arch = "wasm32") {
            return;
        }
        if self.upd.download.is_some() || self.upd.apply.is_some() {
            self.push_update_pane(cx);
            cx.notify();
        }
        let first = self.upd.last_poll.is_none();
        let due = match self.upd.last_poll {
            None => self.upd.started.elapsed() >= FIRST_POLL_AFTER,
            Some(t) => t.elapsed() >= POLL_EVERY,
        };
        // In-memory runs (--stress, --bench-open) never touch the network.
        if !due || self.in_memory {
            return;
        }
        self.upd.last_poll = Some(Instant::now());
        let Some(u) = self.updater() else { return };
        if u.blocker().is_some() {
            return;
        }
        let idle = self.upd.checking.is_none() && self.upd.download.is_none() && self.upd.apply.is_none();
        if first && idle && matches!(u.state().phase, Phase::Downloading { .. }) {
            crate::diag::info("update: resuming the pending download", &[]);
            self.update_download(None, cx);
            return;
        }
        if idle && u.auto_check_due(crate::keys::now_ms()) {
            self.update_check(cx);
        }
    }

    /// What must finish before applying.
    pub(crate) fn update_busy(&self, cx: &gpui::App) -> Busy {
        let restoring = matches!(
            self.bk.restore.as_ref().map(|r| &r.step),
            Some(crate::backups::RestoreStep::Checking | crate::backups::RestoreStep::Restoring { .. } | crate::backups::RestoreStep::Rescuing { .. })
        );
        busy_from(self.meet.busy(), self.bk.job.is_some() || restoring, self.impex_running(cx))
    }

    /// The pane's snapshot (None: no data folder, so no updater).
    pub(crate) fn update_pane(&self, cx: &gpui::App) -> Option<UpdatePane> {
        let u = self.updater()?;
        let st = u.state();
        let blocker = u.blocker().map(|b| b.to_string());
        let download = self.upd.download.as_ref().map(|j| (j.prog.done.load(Ordering::Relaxed), j.prog.total.load(Ordering::Relaxed)));
        let applying = self.upd.apply.as_ref().map(|j| j.prog.get());
        let stage = stage_of(&st.phase, self.upd.decision.as_ref(), download, applying, u.ready_needs_backup());
        let channel = self.upd.pending_channel.unwrap_or_else(|| u.channel());
        let offset = Clock::now().offset_ms;
        Some(UpdatePane {
            title: version_title(u.identity().display_name, u.identity().edition, &u.installed().to_string(), u.channel()),
            edition: u.identity().edition,
            channel,
            auto_check: st.auto_check,
            checking: self.upd.checking.is_some(),
            last_check: st.last_check_ms.map(|ms| crate::backups::date_time_label(ms, offset)),
            last_check_ms: st.last_check_ms.unwrap_or(0),
            // The blocker has its own notice; the same sentence is not repeated as an error.
            last_error: st.last_error.filter(|e| Some(e) != blocker.as_ref()),
            result: self.upd.decision.as_ref().and_then(|d| decision_text(d, channel)),
            stage,
            install_problem: match u.install_kind() {
                InstallKind::Unsupported(why) => Some(folio_i18n::tr!("data-update-cant-self-update", why = why.to_string().as_str())),
                _ => None,
            },
            busy_reason: self.update_busy(cx).reason(),
            just_updated: self.upd.just_updated.clone(),
            relocate: self.relocate_entry(),
            download_page: matches!(u.blocker(), Some(UpdateError::NoReleaseKey)),
            blocker,
        })
    }

    pub(crate) fn push_update_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.sec.settings.clone() {
            let pane = self.update_pane(cx);
            v.update(cx, |v, cx| v.set_updates(pane, cx));
        }
    }

    /// The status-bar entry (None when nothing matters).
    pub(crate) fn update_status(&self, cx: &gpui::App) -> Option<StatusKind> {
        let u = self.updater()?;
        let st = u.state();
        let download = self.upd.download.as_ref().map(|j| (j.prog.done.load(Ordering::Relaxed), j.prog.total.load(Ordering::Relaxed)));
        let applying = self.upd.apply.as_ref().map(|j| j.prog.get());
        let _ = cx;
        let stage = stage_of(&st.phase, self.upd.decision.as_ref(), download, applying, false);
        status_kind(&stage, st.last_error.is_some() && u.blocker().is_none())
    }

    pub(crate) fn update_action(&mut self, a: UpdateAction, cx: &mut Context<Self>) {
        if matches!(a, UpdateAction::MoveToPlace) {
            self.relocate_from_settings(cx);
            return;
        }
        let Some(u) = self.updater() else { return };
        match a {
            UpdateAction::SetChannel(c) => {
                crate::crash::set_channel(c.id());
                self.update_set_channel(c, cx)
            }
            UpdateAction::SetAuto(on) => {
                u.set_auto_check(on);
                // Turned on: the next poll checks if one is due.
                self.upd.last_poll = self.upd.last_poll.and_then(|_| Instant::now().checked_sub(POLL_EVERY));
            }
            UpdateAction::CheckNow => self.update_check(cx),
            UpdateAction::Download => {
                if let Some(Decision::Available(o)) = self.upd.decision.clone() {
                    self.update_download(Some(o), cx);
                }
            }
            UpdateAction::Resume => self.update_download(None, cx),
            UpdateAction::Cancel => {
                if let Some(j) = &self.upd.download {
                    j.cancel.store(true, Ordering::Relaxed);
                }
                if let Some(j) = &self.upd.apply {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
            UpdateAction::Apply => self.update_apply(cx),
            UpdateAction::MoveToPlace => {}
        }
        self.push_update_pane(cx);
        cx.notify();
    }

    fn update_set_channel(&mut self, c: Channel, cx: &mut Context<Self>) {
        let Some(u) = self.updater() else { return };
        if self.upd.apply.is_some() {
            return;
        }
        if self.upd.pending_channel.unwrap_or_else(|| u.channel()) == c {
            return;
        }
        if let Some(j) = &self.upd.download {
            // The engine drops a download of a channel no longer followed; stop writing it first.
            j.cancel.store(true, Ordering::Relaxed);
            self.upd.pending_channel = Some(c);
            return;
        }
        u.set_channel(c);
        self.upd.decision = None;
        if u.blocker().is_none() {
            self.update_check(cx);
        }
    }

    /// Check now (manual or automatic). When automatic checks are on, an update for this installation
    /// that is found is downloaded right away; installing it is always the person's choice.
    fn update_check(&mut self, cx: &mut Context<Self>) {
        let Some(u) = self.updater() else { return };
        if self.upd.checking.is_some() || self.upd.download.is_some() || self.upd.apply.is_some() || u.blocker().is_some() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let u2 = u.clone();
            let r = cx.background_spawn(async move { u2.check(crate::keys::now_ms()) }).await;
            this.update(cx, |this, cx| {
                this.upd.checking = None;
                match r {
                    Ok(d) => {
                        if let Decision::Available(o) = &d {
                            crate::diag::info("update: a new version is available", &[("version", crate::diag::text(o.version.to_string())), ("side_by_side", o.side_install.into()), ("bytes", o.asset.size.into())]);
                        }
                        let st = u.state();
                        let auto = match &d {
                            Decision::Available(o) if !o.side_install && st.auto_check && !matches!(u.install_kind(), InstallKind::Unsupported(_)) => {
                                let same_ready = matches!(&st.phase, Phase::Ready { target, .. } if target.version == o.version.to_string());
                                (!same_ready).then(|| o.clone())
                            }
                            _ => None,
                        };
                        this.upd.decision = Some(d);
                        if let Some(o) = auto {
                            this.update_download(Some(o), cx);
                        }
                    }
                    Err(e) => {
                        crate::diag::warn("update: check failed (the user sees it in Settings)", &[("error", crate::diag::err(&e))]);
                        this.upd.decision = None;
                    }
                }
                this.push_update_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.upd.checking = Some(task);
        self.push_update_pane(cx);
        cx.notify();
    }

    /// Download an offer, or resume the cut download in the state (`None`).
    fn update_download(&mut self, offer: Option<Offer>, cx: &mut Context<Self>) {
        let Some(u) = self.updater() else { return };
        if self.upd.download.is_some() || self.upd.apply.is_some() {
            return;
        }
        let prog = Arc::new(DlProg::default());
        if let Some(o) = &offer {
            prog.total.store(o.asset.size, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2) = (prog.clone(), cancel.clone());
        let task = cx.spawn(async move |this, cx| {
            let r: Option<Result<VerifiedFile, UpdateError>> = cx
                .background_spawn(async move {
                    let p = move |done: u64, total: u64| {
                        p2.done.store(done, Ordering::Relaxed);
                        p2.total.store(total, Ordering::Relaxed);
                    };
                    match offer {
                        Some(o) => Some(u.download(&o, &p, &c2)),
                        None => u.resume_download(&p, &c2),
                    }
                })
                .await;
            this.update(cx, |this, cx| {
                this.upd.download = None;
                match r {
                    Some(Ok(v)) => crate::diag::info("update: download ready to install", &[("bytes", v.size.into())]),
                    // The engine already logged the cause.
                    Some(Err(UpdateError::Cancelled)) | Some(Err(_)) | None => {}
                }
                if let Some(c) = this.upd.pending_channel.take() {
                    this.update_set_channel(c, cx);
                }
                this.push_update_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.upd.download = Some(DlJob { prog, cancel, _task: task });
        self.push_update_pane(cx);
        cx.notify();
    }

    /// «Reiniciar para actualizar»: the engine refuses while something is busy, backs up every notebook
    /// first when the new version writes a newer notebook format, and hands over to the installer.
    fn update_apply(&mut self, cx: &mut Context<Self>) {
        let Some(u) = self.updater() else { return };
        if self.upd.apply.is_some() || self.upd.download.is_some() {
            return;
        }
        let busy = self.update_busy(cx);
        if let Some(why) = busy.reason() {
            self.toast_error(folio_i18n::tr!("data-update-cant-now", why = why), cx);
            return;
        }
        let needs_backup = u.ready_needs_backup();
        // Every notebook of this data folder; an open (unlocked) encrypted one with its key, the others
        // sealed (the engine copies a locked encrypted notebook as it is on disk, still encrypted).
        let notebooks: Vec<(PathBuf, String, String, Option<Dek>)> = self
            .data_dir_for_menu()
            .map(|d| crate::notebooks::list(&d))
            .unwrap_or_default()
            .into_iter()
            .map(|n| {
                let dek = crate::keys::key_of(&n.db);
                (n.db, n.id, n.name, dek)
            })
            .collect();
        let root = self.bk.prefs.as_ref().and_then(|(_, p)| crate::backups::folder_in_use(p)).or_else(crate::backups::default_folder);
        let root = match root {
            Some(r) => r,
            None if needs_backup => {
                self.toast_error(folio_i18n::tr!("data-update-no-backup-folder"), cx);
                return;
            }
            // Not used: nothing is backed up.
            None => PathBuf::new(),
        };
        let clock = Clock::now();
        let stamp = crate::backups::file_stamp(clock.now_ms, clock.offset_ms);
        let prog = Arc::new(ApplyProg::default());
        let cancel = Arc::new(AtomicBool::new(false));
        let (p2, c2) = (prog.clone(), cancel.clone());
        let side_name = match &u.state().phase {
            Phase::Ready { target, .. } => Release::of_target(target).other_app(),
            _ => "",
        };
        let task = cx.spawn(async move |this, cx| {
            let r = cx
                .background_spawn(async move {
                    let gate: Vec<GateNotebook> = notebooks
                        .iter()
                        .map(|(db, id, name, dek)| GateNotebook { db: db.as_path(), id: id.as_str(), name: name.as_str(), dek: dek.as_ref() })
                        .collect();
                    u.apply(busy, &gate, &root, clock.now_ms, &stamp, &move |s| p2.set(s), &c2)
                })
                .await;
            this.update(cx, |this, cx| {
                this.upd.apply = None;
                match r {
                    Ok(Applied::QuitNow) => {
                        // The new version takes over (the installer or the relaunch helper starts it):
                        // quit for real, never to the tray. Queued writes are flushed on quit.
                        crate::diag::info("update: quitting so the update installs", &[]);
                        cx.defer(crate::shell::quit_now);
                    }
                    Ok(Applied::SideInstalled(_)) => {
                        crate::diag::info("update: the other install was left side by side", &[]);
                        this.toast_info(folio_i18n::tr!("data-update-side-installed", name = side_name), cx);
                    }
                    Err(UpdateError::Cancelled) => this.toast_info(folio_i18n::tr!("data-update-cancelled"), cx),
                    Err(e) => {
                        // The engine logged the cause; this is what the person was told.
                        crate::diag::warn("update: apply error notice shown to the user", &[("error", crate::diag::err(&e))]);
                        this.toast_error(e.to_string(), cx);
                    }
                }
                this.push_update_pane(cx);
                cx.notify();
            })
            .ok();
        });
        self.upd.apply = Some(ApplyJob { prog, cancel, _task: task });
    }

    /// Open Ajustes on «Actualizaciones» (the status-bar entry).
    pub(crate) fn open_update_settings(&mut self, cx: &mut Context<Self>) {
        self.open_settings(cx);
        if let Some(v) = self.sec.settings.clone() {
            v.update(cx, |v, cx| v.open_updates(cx));
        }
        self.push_update_pane(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use folio_update::index::{Asset, ReleaseIndex};
    use folio_update::Version;
    use std::collections::BTreeMap;

    fn target(v: &str, side: bool) -> Target {
        Target {
            channel: Channel::Beta,
            version: v.into(),
            date: "2026-12-11T04:00:00Z".into(),
            notes: "- Arreglos".into(),
            notebook_format: 1,
            platform: "linux-x86_64".into(),
            asset: Asset { url: "https://github.com/x".into(), size: 1000, sha256: "00".repeat(32) },
            side_install: side,
        }
    }

    fn offer(v: &str) -> Offer {
        let asset = Asset { url: "https://github.com/x".into(), size: 500, sha256: "00".repeat(32) };
        Offer {
            index: ReleaseIndex {
                format: "folio-update-index".into(),
                format_version: 1,
                channel: Channel::Nightly,
                version: v.into(),
                date: "2026-12-11T04:00:00Z".into(),
                published_ms: 1,
                notes: String::new(),
                notebook_format: 1,
                assets: BTreeMap::new(),
            },
            version: Version::parse(v).unwrap(),
            asset,
            platform: "linux-x86_64".into(),
            side_install: true,
        }
    }

    #[test]
    fn stage_follows_the_phase_then_the_decision() {
        let f = PathBuf::from("f");
        assert_eq!(stage_of(&Phase::Idle, None, None, None, false), Stage::Nothing);
        assert_eq!(stage_of(&Phase::Idle, Some(&Decision::UpToDate), None, None, false), Stage::Nothing);
        let d = Decision::Available(offer("0.2.0-nightly.1"));
        let s = stage_of(&Phase::Idle, Some(&d), None, None, false);
        assert!(matches!(&s, Stage::Offered(r) if r.side_install && r.other_app() == "Folio Nightly"));
        // A download job that has not written its state yet still shows as downloading.
        assert!(matches!(stage_of(&Phase::Idle, Some(&d), Some((10, 0)), None, false), Stage::Downloading { total: 500, running: true, .. }));
        let dl = Phase::Downloading { target: target("0.2.0", false), file: f.clone() };
        assert!(matches!(stage_of(&dl, None, None, None, false), Stage::Downloading { done: 0, total: 1000, running: false, .. }));
        assert!(matches!(stage_of(&dl, None, Some((250, 1000)), None, false), Stage::Downloading { done: 250, running: true, .. }));
        let ready = Phase::Ready { target: target("0.2.0", false), file: f };
        assert!(matches!(stage_of(&ready, Some(&d), None, None, true), Stage::Ready { needs_backup: true, .. }));
        let s = stage_of(&ready, None, None, Some(Some(ApplyStep::Installing)), true);
        assert!(matches!(s, Stage::Applying { step: Some(ApplyStep::Installing), ref rel } if rel.version == "0.2.0"));
    }

    #[test]
    fn the_status_bar_speaks_only_when_it_matters() {
        let rel = Release::of_target(&target("0.2.0", false));
        assert_eq!(status_kind(&Stage::Nothing, false), None);
        assert_eq!(status_kind(&Stage::Offered(rel.clone()), false), None);
        assert_eq!(status_kind(&Stage::Nothing, true), Some(StatusKind::Error));
        let dl = Stage::Downloading { rel: rel.clone(), done: 420, total: 1000, running: true };
        assert_eq!(status_kind(&dl, true), Some(StatusKind::Downloading(42)));
        let cut = Stage::Downloading { rel: rel.clone(), done: 420, total: 1000, running: false };
        assert_eq!(status_kind(&cut, false), None);
        assert_eq!(status_kind(&cut, true), Some(StatusKind::Error));
        assert_eq!(status_kind(&Stage::Ready { rel: rel.clone(), needs_backup: false }, true), Some(StatusKind::Ready));
        assert_eq!(status_kind(&Stage::Applying { rel, step: None }, false), Some(StatusKind::Applying));
    }

    #[test]
    fn sizes_progress_and_dates_read_well() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(999, 1000), 99);
        assert_eq!(percent(2000, 1000), 100);
        assert_eq!(bytes_progress(12_400_000, 80_100_000), "12,4 MB de 80,1 MB · 15 %");
        assert_eq!(bytes_progress(512, 0), "512 bytes");
        assert_eq!(release_date("2026-12-11T04:00:00Z"), "11 dic 2026");
        assert_eq!(release_date("2026-01-05"), "5 ene 2026");
        assert_eq!(release_date("ayer"), "ayer");
        assert_eq!(release_date("2026-13-01"), "2026-13-01");
    }

    #[test]
    fn titles_and_channel_notes() {
        // The channel followed, not a guess from the version (0.1.0 on Beta is a Beta).
        assert_eq!(version_title("Folio", Edition::Main, "0.1.0", Channel::Beta), "Folio 0.1.0 · Beta");
        assert_eq!(version_title("Folio", Edition::Main, "0.2.0", Channel::Stable), "Folio 0.2.0 · Estable");
        assert_eq!(version_title("Folio", Edition::Main, "0.3.0-beta.2", Channel::Nightly), "Folio 0.3.0-beta.2 · Beta");
        assert_eq!(version_title("Folio Nightly", Edition::Nightly, "0.1.0-nightly.1", Channel::Nightly), "Folio Nightly 0.1.0-nightly.1");
        assert!(channel_note(Edition::Main, Channel::Nightly).unwrap().contains("Folio Nightly"));
        assert!(channel_note(Edition::Nightly, Channel::Beta).unwrap().contains("aparte"));
        assert_eq!(channel_note(Edition::Main, Channel::Beta), None);
        assert_eq!(channel_note(Edition::Nightly, Channel::Nightly), None);
    }

    #[test]
    fn decisions_in_words() {
        let v = |s: &str| Version::parse(s).unwrap();
        let wait = Decision::WaitForChannel { installed: v("0.3.0-beta.2"), channel_latest: v("0.2.0") };
        assert_eq!(
            decision_text(&wait, Channel::Stable).unwrap(),
            "Tienes la 0.3.0-beta.2; Estable está en 0.2.0. Folio esperará a que Estable llegue a tu versión; no se instala una más antigua."
        );
        assert!(decision_text(&Decision::UpToDate, Channel::Beta).unwrap().contains("Beta"));
        assert!(decision_text(&Decision::Available(offer("0.2.0")), Channel::Beta).is_none());
    }

    #[test]
    fn apply_progress_and_busy() {
        assert_eq!(apply_label(Some(ApplyStep::BackingUp { done: 1, of: 4 })), ("Copia de seguridad de las libretas: 2 de 4…".into(), 0.25));
        assert_eq!(apply_label(Some(ApplyStep::Installing)).1, 1.);
        assert_eq!(apply_label(Some(ApplyStep::BackingUp { done: 0, of: 0 })).0, "Copia de seguridad de las libretas: 1 de 1…");
        assert_eq!(busy_from(false, false, false).reason(), None);
        assert!(busy_from(true, true, true).reason().unwrap().contains("reunión"));
        assert!(busy_from(false, true, true).reason().unwrap().contains("copia"));
        assert!(busy_from(false, false, true).reason().unwrap().contains("importación"));
        let p = ApplyProg::default();
        assert_eq!(p.get(), None);
        p.set(ApplyStep::BackingUp { done: 2, of: 3 });
        assert_eq!(p.get(), Some(ApplyStep::BackingUp { done: 2, of: 3 }));
        p.set(ApplyStep::Installing);
        assert_eq!(p.get(), Some(ApplyStep::Installing));
    }

    #[cfg(debug_assertions)]
    /// A tiny HTTP server on 127.0.0.1 serving fixed bodies (no keep-alive, no ranges).
    fn serve(routes: Vec<(String, Vec<u8>)>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                let _ = r.read_line(&mut first);
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let mut s = s;
                match routes.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                        let _ = s.write_all(body);
                    }
                    None => {
                        let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                }
            }
        });
        base
    }

    /// The debug hook drives the real engine: signed index over loopback HTTP → offer; a download that
    /// cannot finish stays as a cut download (resumable) and the status bar shows the error. (The whole
    /// download → apply → restart path is covered by the engine's own tests, which may serve files over
    /// plain HTTP; the app may not.)
    #[cfg(debug_assertions)]
    #[test]
    fn the_test_hook_drives_the_real_engine() {
        use folio_update::index::{INDEX_FORMAT, INDEX_FORMAT_VERSION, SecretKey, current_platform, sign};
        let tmp = tempfile::tempdir().unwrap();
        let sk = SecretKey::generate();
        // Nothing answers TLS on this port: the download fails fast, offline.
        let files = serve(Vec::new()).replace("http://", "https://");
        let idx = ReleaseIndex {
            format: INDEX_FORMAT.into(),
            format_version: INDEX_FORMAT_VERSION,
            channel: Channel::Beta,
            version: "9.9.0-beta.1".into(),
            date: "2026-12-11T04:00:00Z".into(),
            published_ms: 1_781_150_400_000,
            notes: "## Novedades\n- Prueba".into(),
            notebook_format: folio_store::schema::latest_version(),
            assets: [(current_platform(), Asset { url: format!("{files}/f"), size: 10, sha256: "ab".repeat(32) })].into_iter().collect(),
        };
        let signed = sign(&idx.to_json(), &sk).unwrap();
        let indexes = serve(vec![("/folio-update-beta.json".to_string(), signed)]);
        let data = tmp.path().join("data");
        let env = |k: &str| match k {
            "FOLIO_UPDATE_TEST_BASE" => Some(format!("{indexes}/")),
            "FOLIO_UPDATE_TEST_KEY" => Some(sk.public().to_base64()),
            "FOLIO_UPDATE_TEST_VERSION" => Some("0.1.0".into()),
            "FOLIO_UPDATE_TEST_INSTALL" => Some(tmp.path().join("Folio.AppImage").display().to_string()),
            _ => None,
        };
        assert!(test_updater_with(&data, &|_| None).is_none(), "off without the variables");
        let u = test_updater_with(&data, &env).expect("hook on");
        assert!(u.blocker().is_none());
        assert_eq!(u.identity().edition, Edition::Main);
        assert!(u.auto_check_due(1));
        let d = u.check(1).unwrap();
        let Decision::Available(o) = &d else { panic!("{d:?}") };
        assert!(!o.side_install);
        assert!(matches!(stage_of(&u.state().phase, Some(&d), None, None, false), Stage::Offered(ref r) if r.version == "9.9.0-beta.1"));
        assert!(!u.auto_check_due(2), "just checked");
        let r = u.download(o, &|_, _| {}, &AtomicBool::new(false));
        assert!(r.is_err());
        let st = u.state();
        assert!(st.last_error.is_some());
        let stage = stage_of(&st.phase, Some(&d), None, None, false);
        assert!(matches!(stage, Stage::Downloading { running: false, total: 10, .. }), "{stage:?}");
        assert_eq!(status_kind(&stage, true), Some(StatusKind::Error));
        // Following Nightly from Folio offers the other app apart: nothing published there, and it says so.
        u.set_channel(Channel::Nightly);
        assert_eq!(u.check(3).unwrap(), Decision::NothingPublished);
        assert!(decision_text(&Decision::NothingPublished, Channel::Nightly).unwrap().contains("ninguna versión publicada"));
        assert!(matches!(u.state().phase, Phase::Idle), "the Beta download is dropped");
    }

    #[test]
    fn release_notes_in_light_markdown() {
        let n = "\n## Novedades\n\n- **Actualizaciones** en Ajustes\n* Arreglos\n\n\nTexto\n\n";
        assert_eq!(
            note_lines(n),
            vec![
                (true, "Novedades".to_string()),
                (false, String::new()),
                (false, "• Actualizaciones en Ajustes".to_string()),
                (false, "• Arreglos".to_string()),
                (false, String::new()),
                (false, "Texto".to_string()),
            ]
        );
        assert!(note_lines("").is_empty());
    }
}
