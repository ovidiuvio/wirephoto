//! Just enough X.509 to show a certificate's subject and validity in Settings (no crate needed for four fields).

/// What Settings shows about a certificate.
#[derive(Debug, Clone, PartialEq)]
pub struct CertInfo {
    pub subject: String,
    pub issuer: String,
    pub not_before: String,
    pub not_after: String,
}

/// The first certificate in a PEM file.
pub fn describe(pem: &[u8]) -> Option<CertInfo> {
    let text = std::str::from_utf8(pem).ok()?;
    let start = text.find("-----BEGIN CERTIFICATE-----")? + "-----BEGIN CERTIFICATE-----".len();
    let end = text[start..].find("-----END CERTIFICATE-----")? + start;
    let b64: String = text[start..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let der = crate::util::b64_decode(&b64)?;
    parse(&der)
}

/// One DER element: (tag, contents, rest).
fn element(d: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *d.first()?;
    let first = *d.get(1)? as usize;
    let (len, hdr) = if first < 0x80 {
        (first, 2)
    } else {
        let n = first & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *d.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let body = d.get(hdr..hdr + len)?;
    Some((tag, body, &d[hdr + len..]))
}

fn parse(der: &[u8]) -> Option<CertInfo> {
    let (_, cert, _) = element(der)?;
    let (_, tbs, _) = element(cert)?;
    let mut rest = tbs;
    // [0] version, optional.
    if rest.first() == Some(&0xa0) {
        rest = element(rest)?.2;
    }
    rest = element(rest)?.2; // serial
    rest = element(rest)?.2; // signature algorithm
    let (_, issuer, r) = element(rest)?;
    let (_, validity, r) = element(r)?;
    let (_, subject, _) = element(r)?;
    let (t1, nb, v) = element(validity)?;
    let (t2, na, _) = element(v)?;
    Some(CertInfo {
        subject: name(subject),
        issuer: name(issuer),
        not_before: time(t1, nb)?,
        not_after: time(t2, na)?,
    })
}

/// A distinguished name's common name, else its organisation, else what there is.
fn name(seq: &[u8]) -> String {
    let mut cn = None;
    let mut org = None;
    let mut rest = seq;
    while let Some((_, set, r)) = element(rest) {
        rest = r;
        if let Some((_, attr, _)) = element(set)
            && let Some((_, oid, after)) = element(attr)
            && let Some((_, value, _)) = element(after)
        {
            let v = String::from_utf8_lossy(value).to_string();
            match oid {
                [0x55, 0x04, 0x03] => cn = Some(v),
                [0x55, 0x04, 0x0a] => org = Some(v),
                _ => {}
            }
        }
    }
    cn.or(org).unwrap_or_default()
}

/// UTCTime (YYMMDDHHMMSSZ) or GeneralizedTime (YYYYMMDDHHMMSSZ) as RFC 3339.
fn time(tag: u8, v: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(v).ok()?;
    let full = match tag {
        0x17 => {
            let yy: u32 = s.get(0..2)?.parse().ok()?;
            format!("{}{s}", if yy < 50 { "20" } else { "19" })
        }
        0x18 => s.to_string(),
        _ => return None,
    };
    let f = full.trim_end_matches('Z');
    Some(format!(
        "{}-{}-{}T{}:{}:{}Z",
        f.get(0..4)?,
        f.get(4..6)?,
        f.get(6..8)?,
        f.get(8..10)?,
        f.get(10..12)?,
        f.get(12..14)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_settings_shows() {
        // A self-signed certificate for "photos.local" (openssl req -x509), for this test only.
        let pem = std::fs::read("tests/fixtures/cert.pem");
        if let Ok(pem) = pem {
            let i = describe(&pem).unwrap();
            assert_eq!(i.subject, "photos.local");
            assert!(i.not_after > i.not_before);
        }
        assert_eq!(
            time(0x17, b"260101120000Z").unwrap(),
            "2026-01-01T12:00:00Z"
        );
        assert_eq!(
            time(0x18, b"20991231235959Z").unwrap(),
            "2099-12-31T23:59:59Z"
        );
        assert!(describe(b"nope").is_none());
    }
}
