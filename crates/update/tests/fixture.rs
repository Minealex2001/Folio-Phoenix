//! The committed example index verifies with the committed TEST public key, and with nothing else.

use folio_update::index::{RELEASE_PUBLIC_KEY, TEST_PUBLIC_KEY, TrustedKeys, verify};
use folio_update::{Channel, SecretKey, UpdateError};

const FIXTURE: &[u8] = include_bytes!("fixtures/folio-update-nightly.json");

#[test]
fn the_fixture_verifies_with_the_test_key() {
    let idx = verify(FIXTURE, &TrustedKeys::from_constant(TEST_PUBLIC_KEY).unwrap()).unwrap();
    assert_eq!(idx.channel, Channel::Nightly);
    assert_eq!(idx.assets.len(), 3);
}

#[test]
fn the_fixture_is_refused_by_any_other_key() {
    let other = TrustedKeys::new(vec![SecretKey::generate().public()]);
    assert!(matches!(verify(FIXTURE, &other), Err(UpdateError::UnknownKey(_))));
    if let Ok(release) = TrustedKeys::from_constant(RELEASE_PUBLIC_KEY) {
        assert!(verify(FIXTURE, &release).is_err(), "the release key must not accept a test-signed index");
    }
}
