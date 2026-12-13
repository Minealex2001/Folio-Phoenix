//! TEMPORARY STUB (replaced by the real module from the agent's branch).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicUser {
    pub pid: u32,
    pub exe: String,
    pub name: String,
}

pub fn mic_users() -> Result<Vec<MicUser>, String> {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os("FOLIO_FAKE_MIC_USERS") {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        return Ok(text
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let exe = it.next()?.to_string();
                let pid = it.next()?.parse().ok()?;
                Some(MicUser { pid, exe, name: it.collect::<Vec<_>>().join(" ") })
            })
            .collect());
    }
    Err("sin hacer".into())
}
