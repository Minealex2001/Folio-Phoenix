//! The properties of a page are in `folio_interop::props`, for the phone too; here, how they are drawn.

pub use folio_interop::props::*;
use folio_ui::IconName as I;

pub trait Drawn {
    fn icon(self) -> I;
}

impl Drawn for PropType {
    fn icon(self) -> I {
        match self {
            PropType::Text => I::AlignLeft,
            PropType::Number => I::Hash,
            PropType::Date => I::Calendar,
            PropType::Select => I::ChevronDown,
            PropType::Status => I::CircleCheck,
            PropType::Url => I::Link,
            PropType::Checkbox => I::SquareCheck,
            PropType::MultiSelect => I::ListChecks,
        }
    }
}

impl Drawn for Visibility {
    fn icon(self) -> I {
        match self {
            Visibility::Always => I::Eye,
            Visibility::HideEmpty => I::Filter,
            Visibility::Hidden => I::EyeOff,
        }
    }
}
