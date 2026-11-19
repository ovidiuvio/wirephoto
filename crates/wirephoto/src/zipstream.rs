//! A zip of files streamed as it is written (docs/proposal.md, 6.7 and 7.6): stored without compression (JPEG,
//! RAW and video do not compress), no temporary files, back-pressure from the socket. Sizes are known up front,
//! so ZIP64 is used exactly where a size or offset needs it; CRCs follow each file in a data descriptor.

use std::sync::Arc;

use axum::body::Body;
use bytes::{BufMut, Bytes, BytesMut};
use futures::SinkExt;
use tokio::io::AsyncReadExt;

use crate::app::Library;

/// A file to put in the zip.
pub struct ZipFile {
    /// Its name in the zip (unique within it).
    pub name: String,
    pub lib: Arc<Library>,
    pub path: String,
    pub size: u64,
    pub mtime_ns: i64,
}

const MAX32: u64 = 0xFFFF_FFFF;

fn dos_time(mtime_ns: i64) -> (u16, u16) {
    use chrono::{Datelike, Timelike};
    let t = chrono::DateTime::from_timestamp(mtime_ns.div_euclid(1_000_000_000), 0)
        .unwrap_or_default()
        .naive_utc();
    if t.year() < 1980 {
        return (0, (1 << 5) | 1);
    }
    let time = ((t.hour() as u16) << 11) | ((t.minute() as u16) << 5) | (t.second() as u16 / 2);
    let date = (((t.year() - 1980) as u16) << 9) | ((t.month() as u16) << 5) | t.day() as u16;
    (time, date)
}

struct Written {
    name: String,
    crc: u32,
    size: u64,
    offset: u64,
    time: u16,
    date: u16,
}

fn local_header(name: &str, zip64: bool, time: u16, date: u16) -> Bytes {
    let mut b = BytesMut::new();
    b.put_u32_le(0x0403_4b50);
    b.put_u16_le(if zip64 { 45 } else { 20 });
    b.put_u16_le(0x0808); // sizes in a data descriptor; UTF-8 names
    b.put_u16_le(0); // stored
    b.put_u16_le(time);
    b.put_u16_le(date);
    b.put_u32_le(0);
    b.put_u32_le(if zip64 { MAX32 as u32 } else { 0 });
    b.put_u32_le(if zip64 { MAX32 as u32 } else { 0 });
    b.put_u16_le(name.len() as u16);
    b.put_u16_le(if zip64 { 20 } else { 0 });
    b.put_slice(name.as_bytes());
    if zip64 {
        b.put_u16_le(0x0001);
        b.put_u16_le(16);
        b.put_u64_le(0);
        b.put_u64_le(0);
    }
    b.freeze()
}

fn descriptor(crc: u32, size: u64, zip64: bool) -> Bytes {
    let mut b = BytesMut::new();
    b.put_u32_le(0x0807_4b50);
    b.put_u32_le(crc);
    if zip64 {
        b.put_u64_le(size);
        b.put_u64_le(size);
    } else {
        b.put_u32_le(size as u32);
        b.put_u32_le(size as u32);
    }
    b.freeze()
}

fn central(files: &[Written], start: u64) -> Bytes {
    let mut b = BytesMut::new();
    for f in files {
        let big_size = f.size >= MAX32;
        let big_offset = f.offset >= MAX32;
        let mut extra = BytesMut::new();
        if big_size || big_offset {
            extra.put_u16_le(0x0001);
            extra.put_u16_le((if big_size { 16 } else { 0 }) + if big_offset { 8 } else { 0 });
            if big_size {
                extra.put_u64_le(f.size);
                extra.put_u64_le(f.size);
            }
            if big_offset {
                extra.put_u64_le(f.offset);
            }
        }
        let zip64 = big_size || big_offset;
        b.put_u32_le(0x0201_4b50);
        b.put_u16_le((3 << 8) | 45); // made by: Unix, 4.5
        b.put_u16_le(if zip64 { 45 } else { 20 });
        b.put_u16_le(0x0808);
        b.put_u16_le(0);
        b.put_u16_le(f.time);
        b.put_u16_le(f.date);
        b.put_u32_le(f.crc);
        b.put_u32_le(if big_size {
            MAX32 as u32
        } else {
            f.size as u32
        });
        b.put_u32_le(if big_size {
            MAX32 as u32
        } else {
            f.size as u32
        });
        b.put_u16_le(f.name.len() as u16);
        b.put_u16_le(extra.len() as u16);
        b.put_u16_le(0);
        b.put_u16_le(0);
        b.put_u16_le(0);
        b.put_u32_le(0o100644 << 16);
        b.put_u32_le(if big_offset {
            MAX32 as u32
        } else {
            f.offset as u32
        });
        b.put_slice(f.name.as_bytes());
        b.put_slice(&extra);
    }
    let size = b.len() as u64;
    let end = start + size;
    let n = files.len() as u64;
    let zip64 = n >= 0xFFFF || start >= MAX32 || size >= MAX32;
    if zip64 {
        b.put_u32_le(0x0606_4b50);
        b.put_u64_le(44);
        b.put_u16_le((3 << 8) | 45);
        b.put_u16_le(45);
        b.put_u32_le(0);
        b.put_u32_le(0);
        b.put_u64_le(n);
        b.put_u64_le(n);
        b.put_u64_le(size);
        b.put_u64_le(start);
        b.put_u32_le(0x0706_4b50);
        b.put_u32_le(0);
        b.put_u64_le(end);
        b.put_u32_le(1);
    }
    b.put_u32_le(0x0605_4b50);
    b.put_u16_le(0);
    b.put_u16_le(0);
    b.put_u16_le(n.min(0xFFFF) as u16);
    b.put_u16_le(n.min(0xFFFF) as u16);
    b.put_u32_le(size.min(MAX32) as u32);
    b.put_u32_le(start.min(MAX32) as u32);
    b.put_u16_le(0);
    b.freeze()
}

/// The zip's exact length, for `Content-Length` (so a browser shows progress).
pub fn length(files: &[ZipFile]) -> u64 {
    let mut written = Vec::new();
    let mut at = 0u64;
    for f in files {
        let zip64 = f.size >= MAX32 || at >= MAX32;
        let header = 30 + f.name.len() as u64 + if zip64 { 20 } else { 0 };
        written.push(Written {
            name: f.name.clone(),
            crc: 0,
            size: f.size,
            offset: at,
            time: 0,
            date: 0,
        });
        at += header + f.size + if zip64 { 24 } else { 16 };
    }
    at + central(&written, at).len() as u64
}

/// The zip as a response body. A file that changed size since it was listed ends the zip early (the client
/// sees a broken download rather than a wrong file).
/// `hold` is kept until the zip is written (a one-at-a-time slot).
pub fn stream(files: Vec<ZipFile>, hold: impl Send + 'static) -> Body {
    let (mut tx, rx) = futures::channel::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::spawn(async move {
        let _hold = hold;
        let mut written = Vec::new();
        let mut at = 0u64;
        for f in files {
            let zip64 = f.size >= MAX32 || at >= MAX32;
            let (time, date) = dos_time(f.mtime_ns);
            let header = local_header(&f.name, zip64, time, date);
            let offset = at;
            at += header.len() as u64;
            if tx.send(Ok(header)).await.is_err() {
                return;
            }
            let file = match f.lib.fs.open_file(&f.path) {
                Ok(file) => tokio::fs::File::from_std(file),
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            let mut file = file.take(f.size);
            let mut crc = crc32fast::Hasher::new();
            let mut sent = 0u64;
            loop {
                let mut buf = BytesMut::with_capacity(256 << 10);
                match file.read_buf(&mut buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        sent += n as u64;
                        crc.update(&buf);
                        if tx.send(Ok(buf.freeze())).await.is_err() {
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                }
            }
            if sent != f.size {
                let _ = tx
                    .send(Err(std::io::Error::other(format!(
                        "{} changed while zipping",
                        f.name
                    ))))
                    .await;
                return;
            }
            at += sent;
            let crc = crc.finalize();
            let d = descriptor(crc, f.size, zip64);
            at += d.len() as u64;
            if tx.send(Ok(d)).await.is_err() {
                return;
            }
            written.push(Written {
                name: f.name,
                crc,
                size: f.size,
                offset,
                time,
                date,
            });
        }
        let _ = tx.send(Ok(central(&written, at))).await;
    });
    Body::from_stream(rx)
}

/// Names that never collide within one zip: `IMG_0001.JPG`, then `IMG_0001 (2).JPG`.
pub fn unique_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    names
        .into_iter()
        .map(|n| {
            if seen.insert(n.to_lowercase()) {
                return n;
            }
            let (stem, ext) = match n.rfind('.') {
                Some(i) if i > 0 => (&n[..i], &n[i..]),
                _ => (n.as_str(), ""),
            };
            let mut k = 2;
            loop {
                let c = format!("{stem} ({k}){ext}");
                if seen.insert(c.to_lowercase()) {
                    return c;
                }
                k += 1;
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_collide() {
        let n = unique_names(["a.jpg", "A.JPG", "a.jpg", "b"].map(String::from));
        assert_eq!(n, ["a.jpg", "A (2).JPG", "a (3).jpg", "b"]);
    }
}
