//! Helpers shared by the unit tests: archives built in memory, and a
//! [`Source`] that serves them without a network.

use std::collections::HashMap;
use std::io::Write;

use flate2::write::GzEncoder;
use flate2::Compression;

use crate::checksum::sha256_hex;
use crate::release::{Asset, Release, CHECKSUMS_ASSET};
use crate::{Component, Error, Source, Target};

/// Entries are `(path, kind, content, mode)`; `kind` is `b'0'` file, `b'5'`
/// directory, `b'2'` symlink (content is the target), `b'1'` hard link.
pub fn tarball(entries: &[(&str, u8, &str, u32)]) -> Vec<u8> {
    let mut raw = Vec::new();
    for (path, kind, content, mode) in entries {
        let mut header = [0u8; 512];
        header[..path.len()].copy_from_slice(path.as_bytes());
        header[100..108].copy_from_slice(format!("{mode:07o}\0").as_bytes());
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        let size = if matches!(kind, b'0') {
            content.len()
        } else {
            0
        };
        header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[156] = *kind;
        if matches!(kind, b'1' | b'2') {
            header[157..157 + content.len()].copy_from_slice(content.as_bytes());
        }
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        raw.extend_from_slice(&header);
        if size > 0 {
            raw.extend_from_slice(content.as_bytes());
            raw.resize(raw.len().div_ceil(512) * 512, 0);
        }
    }
    raw.extend_from_slice(&[0u8; 1024]);
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

/// A release archive of `component` at `version` for `target`: a top-level
/// directory with `bin/<executable>` (whose content says which it is) and the
/// standard-library marker for Dryad.
pub fn release_archive(component: Component, version: &str, target: &Target) -> Vec<u8> {
    let top = format!("{}-{version}-{}", component.spec().binary, target.name());
    let exe = format!("{top}/bin/{}", component.executable());
    let content = format!("{component} {version}");
    tarball(&[
        (&format!("{top}/"), b'5', "", 0o755),
        (&format!("{top}/bin/"), b'5', "", 0o755),
        (&exe, b'0', &content, 0o755),
        (&format!("{top}/LICENSE"), b'0', "MIT", 0o644),
    ])
}

/// What a fake release server holds.
#[derive(Default)]
pub struct FakeSource {
    releases: HashMap<Component, Vec<Release>>,
    files: HashMap<String, Vec<u8>>,
    /// Every URL asked for, in order.
    pub requested: std::cell::RefCell<Vec<String>>,
}

impl FakeSource {
    /// Publishes `component` at `version`, with a valid archive for `target`
    /// and a correct `SHA256SUMS`.
    pub fn publish(&mut self, component: Component, version: &str, target: &Target) -> &mut Self {
        let archive = release_archive(component, version, target);
        self.publish_files(component, version, target, archive, true)
    }

    /// Publishes with the given archive bytes, and a checksum list that is
    /// correct for them (`honest`) or for something else.
    pub fn publish_files(
        &mut self,
        component: Component,
        version: &str,
        target: &Target,
        archive: Vec<u8>,
        honest: bool,
    ) -> &mut Self {
        let parsed = version.parse().unwrap();
        let mut release = Release {
            version: parsed,
            assets: Vec::new(),
        };
        let name = release.archive_name(component, target);
        let digest = match honest {
            true => sha256_hex(&archive),
            false => sha256_hex(b"something else"),
        };
        let sums = format!("{digest}  {name}\n");
        for (file, bytes) in [
            (name, archive),
            (CHECKSUMS_ASSET.to_owned(), sums.into_bytes()),
        ] {
            let url = format!("https://fake.test/{component}/{version}/{file}");
            release.assets.push(Asset {
                name: file,
                url: url.clone(),
            });
            self.files.insert(url, bytes);
        }
        let list = self.releases.entry(component).or_default();
        list.push(release);
        list.sort_by(|a, b| b.version.cmp(&a.version));
        self
    }

    /// Drops the checksum file of a published release.
    pub fn without_checksums(&mut self, component: Component, version: &str) -> &mut Self {
        let release = self
            .releases
            .get_mut(&component)
            .and_then(|list| list.iter_mut().find(|r| r.version.to_string() == version))
            .unwrap();
        release.assets.retain(|asset| asset.name != CHECKSUMS_ASSET);
        self
    }
}

impl Source for FakeSource {
    fn releases(&self, component: Component) -> Result<Vec<Release>, Error> {
        Ok(self.releases.get(&component).cloned().unwrap_or_default())
    }

    fn download(
        &self,
        url: &str,
        limit: u64,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, Error> {
        self.requested.borrow_mut().push(url.to_owned());
        let bytes = self.files.get(url).ok_or_else(|| Error::Network {
            what: format!("cannot download {url}"),
            reason: "404".to_owned(),
        })?;
        if bytes.len() as u64 > limit {
            return Err(Error::Network {
                what: format!("cannot download {url}"),
                reason: format!("larger than {limit} bytes"),
            });
        }
        progress(bytes.len() as u64);
        Ok(bytes.clone())
    }
}
