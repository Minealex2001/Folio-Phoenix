//! Roles and permission checks in the core (docs/PLAN_FOLIO_CLOUD.md, 4.4; issue #59).
//!
//! Every public `Store` method that changes the notebook file starts with one line,
//! `self.require(Action::X)?;`, and [`allows`] decides. The store resolves the role of its
//! member (`StoreOptions::member`, `"local"` today, the implicit owner) from the `members` table;
//! a member that is not there, or was removed, has no write rights (it may still read, and use
//! everything that is always allowed). A refusal is a [`PermissionDenied`] inside the
//! `anyhow::Error` (`e.downcast_ref::<PermissionDenied>()`), returned before anything is written.
//!
//! # Matrix
//!
//! | Action                   | Owner | Editor | Reader | No role |
//! |--------------------------|-------|--------|--------|---------|
//! | `Read`, `Comment`        | yes   | yes    | yes    | yes (read) / no (comment) |
//! | `QuillData`              | yes   | yes    | yes    | yes     |
//! | `DerivedIndex`           | yes   | yes    | yes    | yes     |
//! | `LocalDevice`            | yes   | yes    | yes    | yes     |
//! | `Edit`                   | yes   | yes    | no     | no      |
//! | `DeleteForever`          | yes   | yes    | no     | no      |
//! | `PublishWeb`             | yes   | yes    | no     | no      |
//! | `ManageMembers`          | yes   | no     | no     | no      |
//! | `ManageNotebookSettings` | yes   | no     | no     | no      |
//! | `OwnCalendars`           | yes   | no     | no     | no      |
//! | `RestoreOverShared`      | yes   | no     | no     | no      |
//! | `DeleteNotebookForAll`   | yes   | no     | no     | no      |
//! | `Leave`                  | no    | yes    | yes    | no      |
//!
//! (The editor's "asks every time" for `DeleteForever` and "if the owner allows" for `PublishWeb`
//! are interface rules, not core ones.)
//!
//! # Method → action
//!
//! The single place where every public `&mut self` (or writing `&self`) method of the store is
//! classified. `roles::tests::every_writing_method_checks` fails if a public `&mut self` method of
//! `impl Store` has no `self.require(Action::…)` line.
//!
//! **Edit** (owner, editor): pages, blocks, sections, folders, links, attachments, own calendars and
//! events, voices, imports, history snapshots and restore.
//! - store.rs: `create_page`, `trash_page`, `update_block_text`, `update_block_text_row`,
//!   `update_block_fields`, `update_block_fields_row`, `rename_page`, `move_page`, `set_page_icon`,
//!   `insert_block_between`, `insert_block`, `delete_block`, `delete_block_row`, `move_block`,
//!   `run_in_tx` (test hook), `kv_set` (see below)
//! - merge.rs: `edit_block_text`, `edit_block_fields`
//! - crdt/remote.rs: `resolve_conflict`, `resolve_value_conflict`, `set_device_name`
//! - bulk.rs: `insert_pages`, `insert_pages_gathering`
//! - pagemeta.rs: `set_page_field`, `create_folder`, `dissolve_folder`
//! - sections.rs: `ensure_sections` (only when it has something to do), `create_section`, `delete_section`
//! - links.rs: `link_unlinked_mention`
//! - templates.rs: `put_template`, `rename_template`, `delete_template`, `use_template`
//! - attachments.rs: `add_attachment_bytes`, `add_attachment_file`, `add_attachment_ref`,
//!   `remove_attachment_ref`, `remove_block_attachment_refs`, `import_v1_attachments`
//! - trashops.rs: `restore_trashed_page`
//! - history.rs: `create_snapshot`, `create_snapshot_at`, `maybe_auto_snapshot`,
//!   `maybe_auto_snapshot_at`, `set_snapshot_pinned`, `set_snapshot_label`, `restore_snapshot`,
//!   `restore_snapshot_at`
//! - calendar.rs: `cal_ensure_defaults` (only when it has something to do), `cal_put_calendar`,
//!   `cal_delete_calendar`, `cal_put_event`, `cal_delete_event`
//! - calendar/accounts.rs: `cal_local_change`, `cal_conflict_dismiss`, `cal_conflict_reapply`
//!   (a person's edit of an account event, queued for the account)
//! - voices.rs: `voices_record_meeting`, `voice_meeting_name`, `voice_meeting_reject`,
//!   `voice_meeting_undo`, `voices_merge`, `voices_forget`, `voices_restore`, `voices_forget_all`,
//!   and the writing `&self` methods `voice_meeting_relabel`, `voices_delete_meeting`,
//!   `voices_audio_gone`, `voices_rename`
//! - v1io.rs: `import_v1`, `import_v1_with`; oldvault.rs: `import_old_vault`
//!
//! **DeleteForever** (owner, editor): `trash.rs` `purge_trash`, `purge_trash_at`; `trashops.rs`
//! `purge_trashed_page`, `empty_trash`; `history.rs` `delete_snapshot`, `prune_snapshots`,
//! `prune_snapshots_at`; `attachments.rs` `gc_attachments`, `gc_attachments_at`.
//!
//! **ManageNotebookSettings** (owner, and who administrates the team it is of): `cal_joint_allow` (calendar/joint.rs)
//!
//! **OwnCalendars** (the same, and editors where people may show their calendars): calendar sources and accounts and their sync bookkeeping
//! (the account secrets live in the owner's keyring, so only the owner's devices sync them):
//! - calendar.rs: `cal_put_source`, `cal_delete_source`, `cal_set_source_status`, `cal_replace_items`
//! - calendar/accounts.rs: `cal_put_account`, `cal_set_account_status`, `cal_delete_account`, `cal_account_share` (shared.rs),
//!   `cal_put_account_source`, `cal_reset_sync_state`, `cal_apply_delta`, `cal_outbox_done`,
//!   `cal_outbox_failed`, `cal_outbox_conflict`
//! - calendar/joint.rs: `cal_joint_show`
//! - secrets.rs: `secret_put`, `secret_delete`
//!
//! **ManageMembers** (owner): `add_member`, `set_role`, `remove_member`, `transfer_ownership`
//! (members.rs). **Leave** (editor, reader): `leave`.
//!
//! **Comment** (every member): `talk_say`, `talk_edit`, `talk_delete`, `talk_put_back`, `talk_settle` (talk.rs)
//!
//! **QuillData** (everyone: a reader may ask Quill; changes Quill makes to pages go through the
//! page methods above and are checked there):
//! - quill.rs: `quill_create_conversation`, `quill_rename_conversation`, `quill_update_conversation`,
//!   `quill_add_chat_image`, `quill_delete_conversation`, `quill_append_message`,
//!   `quill_update_message`, `quill_fail_streaming`
//! - quill_memory.rs: every method (`quill_memory_*`, `quill_learnt_*`, `quill_change_*`,
//!   `quill_changes_set_message`, `quill_mcp_readable_*`)
//!
//! **DerivedIndex** (everyone: rebuilt on each device from the notebook, never synced):
//! - quill.rs: `quill_meta_set`, `quill_mark_dirty`, `quill_mark_all_dirty`, `quill_replace_source`,
//!   `quill_delete_source`, `quill_clear_index`, `quill_put_vectors`, `quill_mark_unembeddable`,
//!   `quill_drop_other_vectors`
//! - calendar/shared.rs: `sync_events_send`, `sync_events_sent`, `sync_events_take`, `sync_events_gone`
//! - links.rs: `links_sync`, `links_build_step`, `rebuild_link_index`
//!
//! **LocalDevice** (everyone: this file on this device, not notebook content):
//! - encrypted.rs: `change_password`, `change_password_with`, `reset_password`,
//!   `upgrade_password_kdf`, `add_recovery_key`, `remove_recovery_key`, `add_external_slot`,
//!   `remove_slot`
//! - store.rs: `repair_block_ids`, `kv_set` of a key starting with `local.` or `ui.`, `hlc_now`, `hlc_observe`
//! - crdt/sync.rs (Folio Cloud C2): `sync_outbox_acked` (this device's outbox mark),
//!   `sync_unlink` (this copy leaves the cloud: whoever has the file owns it),
//!   `sync_apply_roster` (the server's members list; C3 checks the owner's signature on it),
//!   `sync_put_attachment`, `sync_put_part`, `sync_join_parts` (keeping an attachment a synced block already
//!   points at)
//! - history_share.rs: every method (`sync_version*`: what the cloud has of the pages' versions)
//!
//! **Read** (everyone, though they write CRDT bookkeeping, like `crdt_export`): crdt/sync.rs
//! `sync_build_missing`, `sync_snapshot`; crdt/remote.rs `crdt_export`, `crdt_export_all`,
//! `crdt_import` (remote changes by authors without write rights are refused inside).
//!
//! **No check** (change nothing in the file): `set_actor`, `set_key_jitter` (this handle only);
//! `checkpoint`, `set_synchronous` (`&self`, storage only). Not `Store` methods, so not checked:
//! `crypto.rs` (`Header`, `LockoutState`) and `synth.rs` (`Rng`).
//!
//! # `kv_set`
//!
//! `kv` mixes notebook data and device state. A key starting with `local.` is device-local (device
//! id, clock) and always allowed, and so is one starting with `ui.` (the app's view state: open tree
//! rows, side panel, first-week tips, tasks board layout), and
//! `settings.notebook` (each person's own settings of the notebook); anything else is notebook content and needs `Edit`.

use std::fmt;

/// A member's role in a notebook. Exactly one active owner at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Owner,
    Editor,
    Reader,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Editor => "editor",
            Role::Reader => "reader",
        }
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "owner" => Some(Role::Owner),
            "editor" => Some(Role::Editor),
            "reader" => Some(Role::Reader),
            _ => None,
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a store method is about to do (plan 4.4's matrix, plus the always-allowed kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Read pages, search, export.
    Read,
    /// Comment and write in the chat.
    Comment,
    /// Create, edit, move and trash pages and blocks (and the rest of the notebook's content).
    Edit,
    /// Empty the trash, delete for ever.
    DeleteForever,
    /// Invite, remove members and change roles; transfer ownership.
    ManageMembers,
    /// Notebook-wide settings («Solo esta libreta»), calendar accounts and sources, secrets.
    ManageNotebookSettings,
    /// The accounts and subscriptions of calendars of this person, in this notebook. In one that is shared, who does not own
    /// or administrate it only if people may show theirs (`Store::may`).
    OwnCalendars,
    /// Publish a page on the web.
    PublishWeb,
    /// Restore a backup over the shared notebook.
    RestoreOverShared,
    /// Delete the notebook for everyone.
    DeleteNotebookForAll,
    /// Leave the notebook (the owner must transfer ownership first).
    Leave,
    /// Quill conversations, messages and memory (a reader may ask Quill).
    QuillData,
    /// Derived local indexes (Quill index, link index): rebuilt on each device.
    DerivedIndex,
    /// State of this file on this device (passwords and slots, device id, clock, repairs).
    LocalDevice,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Read => "read",
            Action::Comment => "comment",
            Action::Edit => "edit",
            Action::DeleteForever => "delete_forever",
            Action::ManageMembers => "manage_members",
            Action::ManageNotebookSettings => "manage_notebook_settings",
            Action::OwnCalendars => "own_calendars",
            Action::PublishWeb => "publish_web",
            Action::RestoreOverShared => "restore_over_shared",
            Action::DeleteNotebookForAll => "delete_notebook_for_all",
            Action::Leave => "leave",
            Action::QuillData => "quill_data",
            Action::DerivedIndex => "derived_index",
            Action::LocalDevice => "local_device",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The matrix. `role = None`: a member not in the table or removed.
pub fn allows_opt(role: Option<Role>, action: Action) -> bool {
    use Action::*;
    match action {
        Read | QuillData | DerivedIndex | LocalDevice => true,
        _ => role.is_some_and(|r| allows(r, action)),
    }
}

/// The matrix for an active member.
pub fn allows(role: Role, action: Action) -> bool {
    use Action::*;
    use Role::*;
    match action {
        Read | Comment | QuillData | DerivedIndex | LocalDevice => true,
        Edit | DeleteForever | PublishWeb => matches!(role, Owner | Editor),
        ManageMembers | ManageNotebookSettings | OwnCalendars | RestoreOverShared | DeleteNotebookForAll => role == Owner,
        Leave => matches!(role, Editor | Reader),
    }
}

/// The action `kv_set(key, …)` needs (see the module docs).
pub fn kv_action(key: &str) -> Action {
    // (each person has their own settings of a notebook: a reader's are theirs too)
    if key.starts_with("local.") || key.starts_with("ui.") || key == crate::crdt::rec::KV_PREFS {
        Action::LocalDevice
    } else {
        Action::Edit
    }
}

/// A member tried something its role does not allow. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PermissionDenied {
    pub member: String,
    pub action: Action,
    /// The member's role (`None`: not a member, or removed).
    pub role: Option<Role>,
}

impl fmt::Display for PermissionDenied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.role {
            Some(r) => write!(f, "permission denied: member {} ({r}) may not {}", self.member, self.action),
            None => write!(f, "permission denied: {} is not a member of this notebook (may not {})", self.member, self.action),
        }
    }
}

impl std::error::Error for PermissionDenied {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matrix() {
        use Action::*;
        for a in [Read, Comment, QuillData, DerivedIndex, LocalDevice] {
            assert!(allows(Role::Owner, a) && allows(Role::Editor, a) && allows(Role::Reader, a));
        }
        for a in [Edit, DeleteForever, PublishWeb] {
            assert!(allows(Role::Owner, a) && allows(Role::Editor, a) && !allows(Role::Reader, a));
        }
        for a in [ManageMembers, ManageNotebookSettings, OwnCalendars, RestoreOverShared, DeleteNotebookForAll] {
            assert!(allows(Role::Owner, a) && !allows(Role::Editor, a) && !allows(Role::Reader, a));
        }
        assert!(!allows(Role::Owner, Leave) && allows(Role::Editor, Leave) && allows(Role::Reader, Leave));
        // No role: only what is always allowed.
        assert!(allows_opt(None, Read) && allows_opt(None, QuillData) && allows_opt(None, LocalDevice));
        assert!(!allows_opt(None, Edit) && !allows_opt(None, Leave) && !allows_opt(None, Comment));
    }

    /// Every public `&mut self` method of the store (outside tests) has its check line, so a new writing
    /// method cannot be added without classifying it here.
    #[test]
    fn every_writing_method_checks() {
        // (`mend_search` only builds an index again from what the notebook holds)
        const EXEMPT: &[&str] = &["set_actor", "set_key_jitter", "mend_search", "take_synced"];
        let files: &[(&str, &str)] = &[
            ("attachments.rs", include_str!("attachments.rs")),
            ("backup.rs", include_str!("backup.rs")),
            ("bulk.rs", include_str!("bulk.rs")),
            ("calendar.rs", include_str!("calendar.rs")),
            ("calendar/accounts.rs", include_str!("calendar/accounts.rs")),
            ("calendar/joint.rs", include_str!("calendar/joint.rs")),
            ("crdt/remote.rs", include_str!("crdt/remote.rs")),
            ("crdt/sync.rs", include_str!("crdt/sync.rs")),
            ("encrypted.rs", include_str!("encrypted.rs")),
            ("history.rs", include_str!("history.rs")),
            ("history_share.rs", include_str!("history_share.rs")),
            ("links.rs", include_str!("links.rs")),
            ("meetings.rs", include_str!("meetings.rs")),
            ("merge.rs", include_str!("merge.rs")),
            ("members.rs", include_str!("members.rs")),
            ("oldvault.rs", include_str!("oldvault.rs")),
            ("order.rs", include_str!("order.rs")),
            ("pagemeta.rs", include_str!("pagemeta.rs")),
            ("queries.rs", include_str!("queries.rs")),
            ("quill.rs", include_str!("quill.rs")),
            ("quill_memory.rs", include_str!("quill_memory.rs")),
            ("readable.rs", include_str!("readable.rs")),
            ("search.rs", include_str!("search.rs")),
            ("secrets.rs", include_str!("secrets.rs")),
            ("synced.rs", include_str!("synced.rs")),
            ("templates.rs", include_str!("templates.rs")),
            ("sections.rs", include_str!("sections.rs")),
            ("store.rs", include_str!("store.rs")),
            ("trash.rs", include_str!("trash.rs")),
            ("trashops.rs", include_str!("trashops.rs")),
            ("v1io.rs", include_str!("v1io.rs")),
            ("voices.rs", include_str!("voices.rs")),
        ];
        let mut missing = Vec::new();
        let mut checked = 0;
        for (file, src) in files {
            let src = src.split("#[cfg(test)]").next().unwrap_or(src);
            let mut rest = src;
            while let Some(i) = rest.find("pub fn ") {
                rest = &rest[i + 7..];
                let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                let Some(open) = rest.find('{') else { break };
                let sig = &rest[..open];
                // The body runs to the next function of the impl.
                let body_end = ["\n    pub fn ", "\n    fn ", "\n    pub(crate) fn ", "\n}"]
                    .iter()
                    .filter_map(|m| rest[open..].find(m))
                    .min()
                    .map_or(rest.len(), |e| open + e);
                let body = &rest[open..body_end];
                if sig.contains("&mut self") && !EXEMPT.contains(&name.as_str()) {
                    checked += 1;
                    if !body.contains("self.require(") {
                        missing.push(format!("{file}: {name}"));
                    }
                }
            }
        }
        assert!(checked >= 135, "found only {checked} methods: is the scan still right?");
        assert!(missing.is_empty(), "writing methods without a permission check: {missing:?}");
    }

    #[test]
    fn kv_keys() {
        assert_eq!(kv_action("local.device_id"), Action::LocalDevice);
        assert_eq!(kv_action("settings.notebook"), Action::LocalDevice);
        assert_eq!(kv_action("ui.tree_expanded"), Action::LocalDevice);
        assert_eq!(kv_action("tree.open"), Action::Edit);
    }

    #[test]
    fn roles_round_trip_and_error_text() {
        for r in [Role::Owner, Role::Editor, Role::Reader] {
            assert_eq!(Role::parse(r.as_str()), Some(r));
        }
        assert_eq!(Role::parse("admin"), None);
        let e = anyhow::Error::new(PermissionDenied { member: "m1".into(), action: Action::Edit, role: Some(Role::Reader) });
        assert_eq!(e.to_string(), "permission denied: member m1 (reader) may not edit");
        assert!(e.downcast_ref::<PermissionDenied>().is_some());
    }
}
