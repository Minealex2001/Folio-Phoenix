//! Password strength meter and the rules for accepting a new password. Pure functions
//! (the same scoring as the approved mockup), no dependency.

/// Minimum number of characters of a new password.
pub const MIN_LEN: usize = 10;

/// How good a password looks, from nothing typed to strong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    Empty,
    VeryWeak,
    Weak,
    Good,
    Strong,
}

impl Strength {
    /// 0..=4, the number of filled meter segments.
    pub fn level(self) -> usize {
        self as usize
    }

    /// Caption under the meter.
    pub fn label(self) -> &'static str {
        match self {
            Strength::Empty => folio_i18n::tr_static!("data-security-strength-empty"),
            Strength::VeryWeak => folio_i18n::tr_static!("data-security-strength-very-weak"),
            Strength::Weak => folio_i18n::tr_static!("data-security-strength-weak"),
            Strength::Good => folio_i18n::tr_static!("data-security-strength-good"),
            Strength::Strong => folio_i18n::tr_static!("data-security-strength-strong"),
        }
    }
}

/// Points for length (10 and 14 characters), mixed case, digits and symbols: 0..=5.
fn score(p: &str) -> u32 {
    let n = p.chars().count();
    let mut s = 0;
    if n >= 10 {
        s += 1;
    }
    if n >= 14 {
        s += 1;
    }
    if p.chars().any(|c| c.is_lowercase()) && p.chars().any(|c| c.is_uppercase()) {
        s += 1;
    }
    if p.chars().any(|c| c.is_ascii_digit()) {
        s += 1;
    }
    if p.chars().any(|c| !c.is_alphanumeric()) {
        s += 1;
    }
    s
}

/// Strength of `p`.
pub fn strength(p: &str) -> Strength {
    if p.is_empty() {
        return Strength::Empty;
    }
    match score(p) {
        0 | 1 => Strength::VeryWeak,
        2 => Strength::Weak,
        3 | 4 => Strength::Good,
        _ => Strength::Strong,
    }
}

/// The three requirements shown as a checklist while choosing a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requirements {
    pub long_enough: bool,
    pub good_enough: bool,
    pub matches: bool,
}

impl Requirements {
    /// All three are met.
    pub fn ok(self) -> bool {
        self.long_enough && self.good_enough && self.matches
    }
}

/// Check a new password and its repetition.
pub fn requirements(p1: &str, p2: &str) -> Requirements {
    Requirements {
        long_enough: p1.chars().count() >= MIN_LEN,
        good_enough: strength(p1) >= Strength::Good,
        matches: !p2.is_empty() && p1 == p2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_follow_the_mockup_scale() {
        assert_eq!(strength(""), Strength::Empty);
        assert_eq!(strength("abc"), Strength::VeryWeak);
        assert_eq!(strength("abcdefghij"), Strength::VeryWeak); // length only
        assert_eq!(strength("abcdefghi"), Strength::VeryWeak);
        assert_eq!(strength("abcdefghij1"), Strength::Weak); // length + digit
        assert_eq!(strength("Abcdefghij1"), Strength::Good); // + mixed case
        assert_eq!(strength("Abcdefghijklm1!"), Strength::Strong);
    }

    #[test]
    fn requirements_need_length_level_and_a_matching_repeat() {
        let r = requirements("Correcto-Caballo-9", "Correcto-Caballo-9");
        assert!(r.ok());
        assert!(!requirements("Correcto-Caballo-9", "Correcto-Caballo-8").ok());
        assert!(!requirements("Correcto-Caballo-9", "").matches);
        let short = requirements("Ab1!", "Ab1!");
        assert!(!short.long_enough && short.matches && !short.ok());
        // Long but one-note passwords are not accepted.
        assert!(!requirements("aaaaaaaaaaaa", "aaaaaaaaaaaa").good_enough);
    }

    #[test]
    fn counts_characters_not_bytes() {
        // 9 accented characters are 18 bytes but still fewer than the minimum.
        assert!(!requirements("ñññññññññ", "ñññññññññ").long_enough);
        assert!(requirements("ñññññññññé", "ñññññññññé").long_enough);
    }

    #[test]
    fn labels_are_spanish_and_distinct() {
        let all = [Strength::Empty, Strength::VeryWeak, Strength::Weak, Strength::Good, Strength::Strong];
        for (i, s) in all.iter().enumerate() {
            assert_eq!(s.level(), i);
        }
        assert_eq!(Strength::Good.label(), "Buena");
    }
}
