//! `.avmpkg` development container.
//!
//! The container binds a manifest to bytecode modules. The digest here is a
//! 256-bit integrity check, not a signature; publisher signatures are a
//! separate package section and are not yet enabled in the QEMU fixture.

use crate::avm::manifest::{self, Manifest, ManifestError};
use alloc::string::String;
use alloc::vec::Vec;

pub const MAGIC: &[u8; 8] = b"AVMPKG1\0";
pub const VERSION: u16 = 1;
pub const FLAG_DEVELOPMENT: u16 = 1;
pub const HEADER_SIZE: usize = 72;
pub(crate) const MAX_FILES: usize = 4_096;
const DIGEST_START: usize = 40;
const DIGEST_END: usize = 72;

#[derive(Clone, Debug)]
pub struct PackageFile<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
}

#[derive(Debug)]
pub struct Package<'a> {
    pub manifest: Manifest,
    pub files: Vec<PackageFile<'a>>,
    pub development: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageError {
    TooSmall,
    BadMagic,
    BadVersion(u16),
    OutOfBounds,
    BadUtf8,
    DigestMismatch,
    BadManifest(ManifestError),
    MissingManifest,
    MissingEntryModule,
    DuplicateFile,
    TooManyFiles,
}

impl From<ManifestError> for PackageError {
    fn from(error: ManifestError) -> Self {
        Self::BadManifest(error)
    }
}

impl<'a> Package<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PackageError> {
        if bytes.len() < HEADER_SIZE {
            return Err(PackageError::TooSmall);
        }
        if &bytes[0..8] != MAGIC {
            return Err(PackageError::BadMagic);
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != VERSION {
            return Err(PackageError::BadVersion(version));
        }
        let flags = u16::from_le_bytes([bytes[10], bytes[11]]);
        let manifest_offset = read_u64(bytes, 12)? as usize;
        let manifest_size = read_u64(bytes, 20)? as usize;
        let file_count = read_u32(bytes, 28)? as usize;
        if file_count > MAX_FILES {
            return Err(PackageError::TooManyFiles);
        }
        // Every file-table entry needs at least 12 bytes. Reject an impossible
        // count before `Vec::with_capacity` trusts it.
        if file_count > bytes.len().saturating_sub(HEADER_SIZE) / 12 {
            return Err(PackageError::OutOfBounds);
        }
        let total_size = read_u64(bytes, 32)? as usize;
        if total_size != bytes.len() {
            return Err(PackageError::OutOfBounds);
        }
        let expected = compute_digest(bytes);
        if bytes[DIGEST_START..DIGEST_END] != expected {
            return Err(PackageError::DigestMismatch);
        }

        let mut cursor = HEADER_SIZE;
        let mut files = Vec::with_capacity(file_count);
        for _ in 0..file_count {
            let name_len = read_u32(bytes, cursor)? as usize;
            cursor += 4;
            let name_bytes = take(bytes, cursor, name_len)?;
            cursor += name_len;
            let name = core::str::from_utf8(name_bytes).map_err(|_| PackageError::BadUtf8)?;
            let offset = read_u32(bytes, cursor)? as usize;
            cursor += 4;
            let length = read_u32(bytes, cursor)? as usize;
            cursor += 4;
            let data = take(bytes, offset, length)?;
            if files.iter().any(|file: &PackageFile<'_>| file.name == name) {
                return Err(PackageError::DuplicateFile);
            }
            files.push(PackageFile { name, data });
        }

        let manifest_bytes = take(bytes, manifest_offset, manifest_size)?;
        let manifest_text =
            core::str::from_utf8(manifest_bytes).map_err(|_| PackageError::BadUtf8)?;
        let manifest = manifest::parse(manifest_text)?;
        let package = Self {
            manifest,
            files,
            development: flags & FLAG_DEVELOPMENT != 0,
        };
        if package.entry_module().is_none() {
            return Err(PackageError::MissingEntryModule);
        }
        Ok(package)
    }

    pub fn file(&self, name: &str) -> Option<&'a [u8]> {
        self.files
            .iter()
            .find(|file| file.name == name)
            .map(|file| file.data)
    }

    pub fn entry_module_name(&self) -> Option<String> {
        let (module, _) = self.manifest.entry.rsplit_once('.')?;
        let mut name = String::from("modules/");
        name.push_str(module);
        name.push_str(".avmb");
        Some(name)
    }

    pub fn entry_export_name(&self) -> Option<&str> {
        self.manifest
            .entry
            .rsplit_once('.')
            .map(|(_, export)| export)
    }

    pub fn entry_module(&self) -> Option<&'a [u8]> {
        let name = self.entry_module_name()?;
        self.file(&name)
    }
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, PackageError> {
    let slice = take(bytes, at, 4)?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], at: usize) -> Result<u64, PackageError> {
    let slice = take(bytes, at, 8)?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn take(bytes: &[u8], at: usize, length: usize) -> Result<&[u8], PackageError> {
    let end = at.checked_add(length).ok_or(PackageError::OutOfBounds)?;
    bytes.get(at..end).ok_or(PackageError::OutOfBounds)
}

fn compute_digest(bytes: &[u8]) -> [u8; 32] {
    let primes: [u64; 4] = [
        0x0000_0100_0000_01B3,
        0x0000_0100_0000_01B5,
        0x0000_0100_0000_01B7,
        0x0000_0100_0000_01B9,
    ];
    let mut hash = [
        0xcbf2_9ce4_8422_2325,
        0x9e37_79b9_7f4a_7c15,
        0x6a09_e667_f3bc_c908,
        0xbb67_ae85_84ca_a73b,
    ];
    for (index, byte) in bytes.iter().enumerate() {
        let value = if (DIGEST_START..DIGEST_END).contains(&index) {
            0
        } else {
            *byte
        } as u64;
        let lane = index & 3;
        hash[lane] = (hash[lane] ^ value).wrapping_mul(primes[lane]);
    }
    let mut out = [0u8; 32];
    for (index, lane) in hash.iter().enumerate() {
        out[index * 8..index * 8 + 8].copy_from_slice(&lane.to_le_bytes());
    }
    out
}

pub fn build(files: &[(&str, &[u8])], development: bool) -> Vec<u8> {
    let table_size: usize = files.iter().map(|(name, _)| 4 + name.len() + 8).sum();
    let data_start = HEADER_SIZE + table_size;
    let mut offsets = Vec::with_capacity(files.len());
    let mut blobs = Vec::new();
    for (_, data) in files {
        offsets.push((data_start + blobs.len(), data.len()));
        blobs.extend_from_slice(data);
    }

    let mut table = Vec::with_capacity(table_size);
    for (index, (name, _)) in files.iter().enumerate() {
        table.extend_from_slice(&(name.len() as u32).to_le_bytes());
        table.extend_from_slice(name.as_bytes());
        table.extend_from_slice(&(offsets[index].0 as u32).to_le_bytes());
        table.extend_from_slice(&(offsets[index].1 as u32).to_le_bytes());
    }

    let total_size = data_start + blobs.len();
    let manifest_index = files
        .iter()
        .position(|(name, _)| *name == "manifest.toml")
        .unwrap_or(0);
    let (manifest_offset, manifest_size) = offsets[manifest_index];

    let mut header = [0u8; HEADER_SIZE];
    header[0..8].copy_from_slice(MAGIC);
    header[8..10].copy_from_slice(&VERSION.to_le_bytes());
    header[10..12].copy_from_slice(&(if development { FLAG_DEVELOPMENT } else { 0 }).to_le_bytes());
    header[12..20].copy_from_slice(&(manifest_offset as u64).to_le_bytes());
    header[20..28].copy_from_slice(&(manifest_size as u64).to_le_bytes());
    header[28..32].copy_from_slice(&(files.len() as u32).to_le_bytes());
    header[32..40].copy_from_slice(&(total_size as u64).to_le_bytes());

    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(&header);
    out.extend_from_slice(&table);
    out.extend_from_slice(&blobs);
    let digest = compute_digest(&out);
    out[DIGEST_START..DIGEST_END].copy_from_slice(&digest);
    out
}
