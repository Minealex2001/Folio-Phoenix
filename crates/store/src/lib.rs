//! Folio store: prototype of the SQLite-based notebook format ("v2").
//!
//! One SQLite file (WAL) per notebook; `folio-core` supplies the model
//! (`Block`, `PageMeta`) and the v1 reader/writer used for import/export.

pub mod attachments;
pub mod backup;
pub mod backup_far;
pub mod backup_prefs;
mod bulk;
mod calendar;
mod crdt;
pub mod crypto;
pub mod dateparse;
pub mod fs;
pub mod history;
pub mod history_diff;
pub mod graph_layout;
pub mod graph_model;
pub mod hlc;
pub mod links;
pub mod maintenance;
pub mod order;
pub mod queries;
pub mod schema;
pub mod search;
pub mod readable;
pub mod rescue;
pub mod roles;
pub mod synth;

mod encrypted;
mod meetings;
mod members;
pub mod merge;
pub mod notebooks;
mod pagemeta;
mod quill;
mod quill_memory;
mod quill_share;
mod history_share;
mod secrets;
mod sections;
mod synced;
pub mod related;
mod talk;
mod templates;
pub use synced::{SYNC_GROUP, new_sync_group};
pub use talk::{About, QUOTE_MAX, Said, TALK_MAX, Thread, Unread};
pub use templates::{TEMPLATE_PAGES_MAX, TemplateBody, TemplateInfo, TemplatePage, template_from_file, template_to_file};
pub use sections::{FIRST_SECTION, first_section_name};
mod store;
mod trash;
mod trashops;
mod voices;
#[cfg(target_arch = "wasm32")]
pub mod web;
pub mod oldvault;
mod v1io;

pub use attachments::{AttachmentInfo, AttachmentRef, GcReport, ReadSeek, V1AttachmentReport, VerifyReport, attachment_hash_from_path, attachments_dir_for};
pub use crypto::{
    CryptoError, Dek, KdfParams, LockoutPolicy, LockoutState, LockoutStore, NotebookKind, RecoveryKey, SlotInfo, SlotKind,
};
pub use encrypted::{InjectedFailure, recover_conversion};
pub use calendar::{CAL_JOINT, CAL_SYSTEM_FAR, JointEvents, DeltaApplied, EVENTS_MAX, OutboxEntry, SharedEvents, SourceLink, StoredAccount};
pub use meetings::{MeetingRow, PickPage};
pub use members::Member;
pub use crdt::{ConflictKind, ConflictSide, ConflictValue, CrdtConflict, CrdtImportReport, ImportAuth, KEY_MEETING_AUDIO, OutboxBatch, OutboxPending, Resolution, RosterEntry, crdt_envelope_parts, crdt_envelope_sender};
pub use roles::{Action, PermissionDenied, Role};
pub use hlc::{Hlc, HlcStamp};
pub use quill::{
    QUILL_ITEM_SEP, QUILL_MSG_CANCELLED, QUILL_MSG_DONE, QUILL_MSG_FAILED, QUILL_MSG_STREAMING, QUILL_SRC_EVENT, QUILL_SRC_ITEM, QUILL_SRC_PAGE,
    QuillChunk, QuillChunkRow, QuillConversation, QuillDirty, QuillEventSource, QuillHit, QuillMessage, QuillMessagePatch, QuillNewMessage,
    QuillPageSource, QuillReplaced, QuillStats, quill_blob_to_vec, quill_fold, quill_fts_query,
};
pub use history_share::{CloudVersion, CloudVersionChange, KV_VERSION_DAYS};
pub use quill_share::{INDEX_HOLD_MS, IndexPage};
pub use quill_memory::{
    CHANGE_APPLIED, CHANGE_CONFLICT, CHANGE_UNDONE, MEMORY_DELETED_KEEP_MS, MEMORY_SRC_CHAT, MEMORY_SRC_IMPORT, MEMORY_SRC_MANUAL, MEMORY_SRC_MEETING, MEMORY_SRC_PAGE, QuillChange,
    QuillMemory, QuillMemoryFilter, QuillNewChange, QuillNewMemory, QuillPageInfo,
};
pub use voices::{LEARNING_MEETINGS, MeetingVoice, NameAs, Named, NewMeetingVoice, VOICE_KNOWN, VOICE_NAMED, VOICE_NEW, VOICE_PROPOSED, VOICE_SHORT, Voice, VoicesUndo};
pub use search::{SearchHit, fts_query};
pub use store::{Actor, KV_SYNC_MEMBER, LOCAL_MEMBER, MigrationBackupHook, set_migration_backup_hook, BlockPatch, Counts, Inserted, InsertedBlock, OpRecord, Store, StoreOptions, Synchronous, file_sizes};
pub use history::{
    BlockChange, PageDiff, PageSnapshot, PruneItem, PruneReport, Retention, RestoreReport, SnapshotInfo, SnapshotMeta,
    SnapshotReason, auto_snapshot_due, diff_blocks, plan_prune,
};
pub use links::{
    BacklinkGroup, BacklinkRef, BrokenLink, ExternalUrl, Extracted, Graph, GraphEdge, GraphNode, LinkBuildReport, LinkIndexStatus,
    LinkKind, OutgoingLink, PageLink, TargetState, UnlinkedMention, extract_links, folio_page_uri, parse_folio_uri,
};
pub use trash::{PurgeReport, parse_iso8601_ms};
pub use trashops::{TrashRestore, TrashedPage};
pub use v1io::{Cancelled, ExportReport, ImportReport, PageProgress};
pub use bulk::NewPage;
pub use pagemeta::{DEFAULT_STATUS, default_status, PAGE_FIELDS, PROPERTY_TYPES, PROPERTY_VISIBILITY};
pub use queries::{Activity, ActivityKind, RecentPage, TaskFilter, TaskItem, TaskKind, TaskPriority};
