use super::{Order, Other};

pub fn all(_: Option<&Other>) -> Vec<Other> {
    Vec::new()
}

pub fn order(_: &Other, _: Order) -> Result<(), String> {
    Ok(())
}
