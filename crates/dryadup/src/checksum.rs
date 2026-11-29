//! SHA-256 checks against a release's `SHA256SUMS`.

use sha2::{Digest, Sha256};

use crate::Error;

/// The hex SHA-256 of `data`.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The digest listed for `name` in `sums` (`sha256sum` output: a digest, a
/// space, an optional `*` for binary mode, then the file name).
fn listed<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (digest, file) = line.split_once(' ')?;
        let file = file.trim_start_matches([' ', '*']);
        (file == name && digest.len() == 64).then_some(digest)
    })
}

/// Checks that `data` is the file `name` the checksum list describes.
pub fn verify(data: &[u8], name: &str, sums: &str) -> Result<(), Error> {
    let expected = listed(sums, name).ok_or_else(|| Error::NoChecksum(name.to_owned()))?;
    let actual = sha256_hex(data);
    match actual.eq_ignore_ascii_case(expected) {
        true => Ok(()),
        false => Err(Error::ChecksumMismatch {
            name: name.to_owned(),
            expected: expected.to_owned(),
            actual,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn digests_are_lowercase_hex() {
        assert_eq!(sha256_hex(b"hello"), HELLO);
        assert_eq!(sha256_hex(b"").len(), 64);
    }

    #[test]
    fn a_matching_digest_passes_in_text_and_binary_mode() {
        let sums = format!("{HELLO}  a.tar.gz\n{HELLO} *b.zip\n");
        assert!(verify(b"hello", "a.tar.gz", &sums).is_ok());
        assert!(verify(b"hello", "b.zip", &sums).is_ok());
        assert!(verify(
            b"hello",
            "a.tar.gz",
            &sums.to_uppercase().replace("A.TAR.GZ", "a.tar.gz")
        )
        .is_ok());
    }

    #[test]
    fn a_different_file_is_a_mismatch_that_shows_both_digests() {
        let sums = format!("{HELLO}  a.tar.gz\n");
        let error = verify(b"tampered", "a.tar.gz", &sums).unwrap_err();
        assert!(matches!(&error, Error::ChecksumMismatch { expected, .. } if expected == HELLO));
        assert!(error.to_string().contains(&sha256_hex(b"tampered")));
    }

    #[test]
    fn no_listed_digest_means_no_install() {
        let sums = format!("{HELLO}  other.tar.gz\n");
        for (list, name) in [
            (&sums[..], "a.tar.gz"),
            ("", "a.tar.gz"),
            ("garbage\n\n", "a"),
        ] {
            assert!(
                matches!(verify(b"hello", name, list), Err(Error::NoChecksum(_))),
                "{list:?}"
            );
        }
        // A short or malformed digest is not a digest.
        assert!(matches!(
            verify(b"hello", "a", "abc  a\n"),
            Err(Error::NoChecksum(_))
        ));
        // The name must match exactly, not as a suffix.
        let tricky = format!("{HELLO}  xa.tar.gz\n");
        assert!(matches!(
            verify(b"hello", "a.tar.gz", &tricky),
            Err(Error::NoChecksum(_))
        ));
    }
}
