//! Gets an archive onto the disk, unpacked.
use std::{fs, io, path::Path};

use anyhow::{Context, Result, bail};
use flate2::read::GzDecoder;
use reqwest::Client;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::manifest::Archive;

/// `folder` has to exist. `progress` hears of every new percent.
pub async fn fetch(http: &Client, archive: &Archive, folder: &Path, mut progress: impl FnMut(u8)) -> Result<()> {
    let packed = folder.with_extension("download");
    let done = async {
        download(http, archive, &packed, &mut progress).await?;
        let (packed, folder, is_zip) = (packed.clone(), folder.to_owned(), archive.url.ends_with(".zip"));
        tokio::task::spawn_blocking(move || unpack(&packed, &folder, is_zip)).await?.context("unpacking")
    };
    let result = done.await;
    let _ = fs::remove_file(&packed);
    result
}

pub async fn download(http: &Client, archive: &Archive, to: &Path, mut progress: impl FnMut(u8)) -> Result<()> {
    let mut response = http.get(&archive.url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(to).await?;
    let (mut digest, mut size, mut told) = (Sha256::new(), 0, None);
    while let Some(part) = response.chunk().await? {
        size += part.len() as u64;
        if size > archive.size {
            bail!("the download is larger than announced");
        }
        digest.update(&part);
        file.write_all(&part).await?;
        let percent = (size * 100 / archive.size.max(1)) as u8;
        if told.replace(percent) != Some(percent) {
            progress(percent);
        }
    }
    file.flush().await?;
    let found: String = digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if found != archive.sha256 {
        bail!("the download is damaged: its checksum is wrong");
    }
    Ok(())
}

/// Entries that lead out of the folder are refused or left out by both libraries.
fn unpack(packed: &Path, folder: &Path, is_zip: bool) -> Result<()> {
    let file = io::BufReader::new(fs::File::open(packed)?);
    if is_zip {
        zip::ZipArchive::new(file)?.extract(folder)?;
    } else {
        tar::Archive::new(GzDecoder::new(file)).unpack(folder)?;
    }
    Ok(())
}

pub fn size_of(folder: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |file| file.len()),
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_written_outside_the_folder() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("inside");
        fs::create_dir(&folder).unwrap();
        let packed = home.path().join("packed");

        let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(fs::File::create(&packed).unwrap(), Default::default()));
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        // The library wouldn't write such a name
        header.as_old_mut().name[..9].copy_from_slice(b"../escape");
        header.set_cksum();
        archive.append(&header, &b"evil"[..]).unwrap();
        archive.into_inner().unwrap().finish().unwrap();
        let _ = unpack(&packed, &folder, false);
        assert!(!home.path().join("escape").exists());

        let mut archive = zip::ZipWriter::new(fs::File::create(&packed).unwrap());
        archive.start_file("../escape", zip::write::SimpleFileOptions::default()).unwrap();
        archive.finish().unwrap();
        let _ = unpack(&packed, &folder, true);
        assert!(!home.path().join("escape").exists());
    }
}
