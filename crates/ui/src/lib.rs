//! Folio design system: tokens, icons and components for GPUI.
//!
//! Rules for everything in this crate (see DESIGN.md):
//! - colours, fonts, sizes, radii and spacing come from [`Tokens`] only;
//! - components are builder structs with `#[derive(IntoElement)]` + `RenderOnce`,
//!   stateless unless they must own state (then an `Entity` with `Render`);
//! - no dependency on folio-core/store/app: plain data in, callbacks out.

mod assets;
mod icon;
mod interact;
pub mod motion;
mod motion_fx;
mod tokens;

pub mod data;
pub mod dropdown;
pub mod emoji;
pub mod forms;
pub mod guide;
pub mod hero;
pub mod mascot;
pub mod navigation;
pub mod sidebar_nav;
pub mod overlays;
pub mod primitives;
pub mod surfaces;
pub mod touch;

pub use dropdown::Dropdown;
pub use emoji::Glyph;
pub use assets::{Assets, register_fonts, service_tile};
pub use icon::{Icon, IconName};
pub use interact::{Tap, tap};
pub use tokens::{Appearance, Density, PANEL_RANGE, SIDEBAR_RANGE, TitleFont, Tokens, contrast, init, mix, set_appearance, set_reduce_motion, tokens};

/// The components most screens need, in one import: `use folio_ui::prelude::*;`.
pub mod prelude {
    pub use crate::data::{
        IntegrationRow, IntegrationState, IssueRow, IssueStatus, MediaPlayer, MeetingBar, MiniCalendar,
        PlaybackState, RecordingIndicator, RecordingState, SyncState, SyncStatus,
    };
    pub use crate::navigation::{
        AccountRow, BlockTypeSelect, BrandRow, Breadcrumb, Disclosure, NavItem, NotebookSwitcher, SearchButton,
        SectionHeader, SidebarSeparator, SidebarShell, StatusBar, StatusItem, Tab, TabStrip, Toolbar, ToolbarButton,
        ToolbarSeparator, TreeRow, TreeSectionRow,
    };
    pub use crate::overlays::{
        ChatBubble, ChatComposer, ChatPoint, ChatReply, CommandPalette, ConfirmDialog, Dialog, Menu, MenuItem,
        OutlineItem, OutlineList, PanelHeader, PanelRail, Popover, RailItem, SidePanel, Toast, ToastStack, floating,
    };
    pub use crate::primitives::{
        Avatar, AvatarStack, Button, ButtonVariant, Checkbox, Chip, ControlSize, Counter, Divider, IconButton,
        InputShell, Kbd, Pill, ProgressBar, Radio, SectionLabel, StatusChip, StatusDot, Switch, Tone, Tooltip,
    };
    pub use crate::sidebar_nav::{NavEntry, NavLayout, SidebarFooter, SidebarNav};
    pub use crate::surfaces::{
        Callout, Card, FeatureCard, ListRow, PageHeader, Property, PropertyBar, Quote, RichText, SectionHeading,
        TaskRow,
    };
    pub use crate::{Icon, IconName, Tokens, tokens};
}
