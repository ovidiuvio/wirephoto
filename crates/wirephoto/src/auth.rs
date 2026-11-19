//! API keys and signed URLs (api.md section 2; docs/proposal.md, 7.3 and 7.5).
//!
//! A key is 32 random bytes shown once; `state.db` keeps only its SHA-256. Keys belong to a person (`owner`; none
//! for keys made before accounts, which act for the server's owner) and never do more than that person may.
//!
//! Signed URLs carry a `sig` bound to who received them:
//! - a key: `sig=<key id>.<mac>`, the MAC over `<key_id>:<entry>` exactly as before accounts, so every URL apps
//!   hold keeps working; dead when the key is revoked;
//! - a person (a session in the web UI): `sig=u.<user id>.<mac>`, the MAC over `user:<user_id>:<epoch>:<entry>`;
//!   dead when their `epoch` is bumped (a new password, "sign out everywhere", disabled).
//!
//! The two shapes cannot be confused: a key's has one dot, a person's two.

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use wirephoto_api::Scope;

use crate::db::Db;
use crate::util;

#[derive(Debug, Clone)]
pub struct KeyRow {
    pub id: String,
    pub name: String,
    pub scope: Scope,
    /// Library API IDs the key may use; `None` = all its owner may.
    pub libraries: Option<Vec<String>>,
    pub origin: Option<String>,
    pub created: i64,
    pub last_used: Option<i64>,
    /// The person the key acts for; `None`: the server's owner.
    pub owner: Option<String>,
    /// Grants beyond `scope`: `annotate`, `share`, `upload`, `admin:read`, `admin`.
    pub scopes: Vec<String>,
    pub expires: Option<i64>,
    pub disabled: bool,
    /// Albums shown as folders to this key (docs/proposal.md, 6.4).
    pub folders: bool,
    /// The one folder an upload-only key writes into.
    pub upload_to: Option<String>,
}

impl KeyRow {
    /// An upload-only key's folder: a `read` key with the `upload` grant and a folder. It reads nothing and
    /// writes new files into that folder only (docs/proposal.md, 7.2).
    pub fn upload_only(&self) -> Option<&str> {
        (self.scope == Scope::Read && self.has("upload"))
            .then_some(self.upload_to.as_deref())
            .flatten()
    }

    pub fn may_use(&self, library: &str) -> bool {
        self.libraries
            .as_ref()
            .is_none_or(|l| l.iter().any(|x| x == library))
    }

    pub fn has(&self, grant: &str) -> bool {
        self.scopes.iter().any(|s| s == grant)
    }

    /// Usable now: not disabled, not expired.
    pub fn live(&self) -> bool {
        !self.disabled && self.expires.is_none_or(|e| e > util::now_secs())
    }
}

pub struct Keys {
    secret: [u8; 32],
}

pub fn scope_str(s: Scope) -> &'static str {
    match s {
        Scope::Read => "read",
        Scope::Write => "write",
    }
}

fn split(s: Option<String>) -> Option<Vec<String>> {
    s.map(|s| {
        s.split(',')
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect()
    })
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<KeyRow> {
    Ok(KeyRow {
        id: r.get(0)?,
        name: r.get(1)?,
        scope: if r.get::<_, String>(2)? == "write" {
            Scope::Write
        } else {
            Scope::Read
        },
        libraries: split(r.get(3)?),
        origin: r.get(4)?,
        created: r.get(5)?,
        last_used: r.get(6)?,
        owner: r.get(7)?,
        scopes: split(r.get(8)?).unwrap_or_default(),
        expires: r.get(9)?,
        disabled: r.get::<_, i64>(10)? != 0,
        folders: r.get::<_, i64>(11)? != 0,
        upload_to: r.get(12)?,
    })
}

const COLS: &str = "id, name, scope, libraries, origin, created, last_used, owner, scopes, expires, disabled, folders, upload_to";

/// "https://Lith.example.com/" -> "https://lith.example.com": the form browsers send in `Origin`.
pub fn normalize_origin(o: &str) -> Option<String> {
    let o = o.trim().trim_end_matches('/');
    let (scheme, rest) = o.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        || rest.is_empty()
        || rest.contains('/')
    {
        return None;
    }
    Some(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        rest.to_ascii_lowercase()
    ))
}

/// What a new key may do, beyond its name.
#[derive(Debug, Clone, Default)]
pub struct NewKey {
    pub scope: Option<Scope>,
    pub libraries: Option<Vec<String>>,
    pub origin: Option<String>,
    pub owner: Option<String>,
    pub scopes: Vec<String>,
    pub expires: Option<i64>,
    pub folders: bool,
    pub upload_to: Option<String>,
}

impl Keys {
    /// Loads the server secret from `state.db`, creating it on first start.
    pub fn load(state: &Db) -> anyhow::Result<Keys> {
        let secret = match state.meta_get("secret")? {
            Some(v) if v.len() == 32 => v.try_into().unwrap(),
            _ => {
                let s: [u8; 32] = util::random_bytes();
                state.meta_set("secret", &s)?;
                s
            }
        };
        Ok(Keys { secret })
    }

    /// A key as before accounts: a scope, optionally some libraries and an origin, for the server's owner.
    pub fn create(
        state: &Db,
        name: &str,
        scope: Scope,
        libraries: Option<Vec<String>>,
        origin: Option<String>,
    ) -> anyhow::Result<(KeyRow, String)> {
        Self::create_with(
            state,
            name,
            NewKey {
                scope: Some(scope),
                libraries,
                origin,
                ..Default::default()
            },
        )
    }

    pub fn create_with(state: &Db, name: &str, k: NewKey) -> anyhow::Result<(KeyRow, String)> {
        let token = format!("wp_{}", util::b64url(&util::random_bytes::<32>()));
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        let id = util::random_id("key_");
        let created = util::now_secs();
        let scope = k.scope.unwrap_or(Scope::Read);
        let libs = k.libraries.as_ref().map(|l| l.join(","));
        let scopes = k.scopes.join(",");
        state.write(|t| {
            t.execute(
                "INSERT INTO keys (id, name, owner, hash, scope, scopes, libraries, origin, created, expires, folders, upload_to)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    id,
                    name,
                    k.owner,
                    hash,
                    scope_str(scope),
                    scopes,
                    libs,
                    k.origin,
                    created,
                    k.expires,
                    k.folders as i64,
                    k.upload_to
                ],
            )?;
            Ok(())
        })?;
        Ok((
            KeyRow {
                id,
                name: name.into(),
                scope,
                libraries: k.libraries,
                origin: k.origin,
                created,
                last_used: None,
                owner: k.owner,
                scopes: k.scopes,
                expires: k.expires,
                disabled: false,
                folders: k.folders,
                upload_to: k.upload_to,
            },
            token,
        ))
    }

    pub fn list(state: &Db) -> anyhow::Result<Vec<KeyRow>> {
        state.read(|c| {
            let mut st = c.prepare(&format!("SELECT {COLS} FROM keys ORDER BY created"))?;
            let rows = st.query_map([], row)?.collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
    }

    /// Revokes by name or ID. Returns whether a key was removed. The copy an earlier version left in `index.db`
    /// goes too, so a downgrade cannot bring a revoked key back.
    pub fn revoke(state: &Db, index: Option<&Db>, name_or_id: &str) -> anyhow::Result<bool> {
        let gone: Option<String> = state.write(|t| {
            let id: Option<String> = t
                .query_row(
                    "SELECT id FROM keys WHERE name = ?1 OR id = ?1",
                    [name_or_id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = &id {
                t.execute("DELETE FROM keys WHERE id = ?", [id])?;
            }
            Ok(id)
        })?;
        if let (Some(id), Some(index)) = (&gone, index) {
            let _ = index.write(|t| {
                let has: bool = t.query_row(
                    "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'keys'",
                    [],
                    |r| r.get(0),
                )?;
                if has {
                    t.execute("DELETE FROM keys WHERE id = ?", [id])?;
                }
                Ok(())
            });
        }
        Ok(gone.is_some())
    }

    pub fn by_token(state: &Db, token: &str) -> anyhow::Result<Option<KeyRow>> {
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        state.read(|c| {
            Ok(c.query_row(
                &format!("SELECT {COLS} FROM keys WHERE hash = ?"),
                [hash],
                row,
            )
            .optional()?)
        })
    }

    pub fn by_id(state: &Db, id: &str) -> anyhow::Result<Option<KeyRow>> {
        state.read(|c| {
            Ok(
                c.query_row(&format!("SELECT {COLS} FROM keys WHERE id = ?"), [id], row)
                    .optional()?,
            )
        })
    }

    /// Every origin that holds a key: the CORS allow-list.
    pub fn origins(state: &Db) -> anyhow::Result<Vec<String>> {
        state.read(|c| {
            let mut st = c.prepare(
                "SELECT DISTINCT origin FROM keys WHERE origin IS NOT NULL AND disabled = 0",
            )?;
            let rows = st
                .query_map([], |r| r.get(0))?
                .collect::<Result<Vec<String>, _>>()?;
            Ok(rows)
        })
    }

    pub fn touch(state: &Db, key: &KeyRow, client: Option<&str>) {
        let now = util::now_secs();
        if key.last_used.is_none_or(|t| now - t >= 60) {
            let _ = state.write(|t| {
                Ok(t.execute(
                    "UPDATE keys SET last_used = ?, last_client = COALESCE(?, last_client) WHERE id = ?",
                    params![now, client, key.id],
                )?)
            });
        }
    }

    fn mac(&self, input: &[&str]) -> String {
        let mut m =
            <Hmac<Sha256> as KeyInit>::new_from_slice(&self.secret).expect("any key length");
        for (i, part) in input.iter().enumerate() {
            if i > 0 {
                m.update(b":");
            }
            m.update(part.as_bytes());
        }
        util::b64url(&m.finalize().into_bytes()[..16])
    }

    /// A MAC over `parts` with the server secret (share signatures, unlock cookies).
    pub fn mac_of(&self, parts: &[&str]) -> String {
        self.mac(parts)
    }

    /// Whether `mac` is [`Keys::mac_of`] `parts`, in constant time.
    pub fn check_mac(&self, parts: &[&str], mac: &str) -> bool {
        bool::from(self.mac(parts).as_bytes().ct_eq(mac.as_bytes()))
    }

    /// The `sig` for an entry's URLs, for a key.
    pub fn sign(&self, key_id: &str, entry_id: &str) -> String {
        format!(
            "{}.{}",
            key_id.trim_start_matches("key_"),
            self.mac(&[key_id, entry_id])
        )
    }

    /// The `sig` for an entry's URLs, for a person.
    pub fn sign_user(&self, user_id: &str, epoch: i64, entry_id: &str) -> String {
        format!(
            "u.{}.{}",
            user_id.trim_start_matches("usr_"),
            self.mac(&["user", user_id, &epoch.to_string(), entry_id])
        )
    }

    /// Whose a `sig` is when it is valid for `entry_id`: a key's ID, or a person's ID and the epoch it needs
    /// (the caller checks the person's current epoch). The key or person must still exist.
    pub fn verify(&self, sig: &str, entry_id: &str) -> Option<Signer> {
        let parts: Vec<&str> = sig.split('.').collect();
        match parts.as_slice() {
            [short, mac] => {
                let key_id = format!("key_{short}");
                let expected = self.mac(&[&key_id, entry_id]);
                bool::from(expected.as_bytes().ct_eq(mac.as_bytes())).then_some(Signer::Key(key_id))
            }
            ["u", short, mac] => Some(Signer::User {
                user_id: format!("usr_{short}"),
                mac: mac.to_string(),
            }),
            _ => None,
        }
    }

    /// Whether a person's `sig` MAC is valid for their current epoch.
    pub fn verify_user(&self, user_id: &str, epoch: i64, entry_id: &str, mac: &str) -> bool {
        let expected = self.mac(&["user", user_id, &epoch.to_string(), entry_id]);
        bool::from(expected.as_bytes().ct_eq(mac.as_bytes()))
    }
}

/// Who a signed URL was handed to.
#[derive(Debug, Clone)]
pub enum Signer {
    Key(String),
    User { user_id: String, mac: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_sigs() {
        let t = tempfile::tempdir().unwrap();
        let db = crate::state::open(t.path()).unwrap();
        let keys = Keys::load(&db).unwrap();
        let (k, token) = Keys::create(
            &db,
            "lith",
            Scope::Write,
            None,
            Some("https://lith.example.com".into()),
        )
        .unwrap();
        assert_eq!(Keys::by_token(&db, &token).unwrap().unwrap().id, k.id);
        assert!(Keys::by_token(&db, "wp_nope").unwrap().is_none());
        let sig = keys.sign(&k.id, "ent_1");
        assert!(matches!(keys.verify(&sig, "ent_1"), Some(Signer::Key(id)) if id == k.id));
        assert!(keys.verify(&sig, "ent_2").is_none());
        assert_eq!(
            Keys::origins(&db).unwrap(),
            vec!["https://lith.example.com".to_string()]
        );
        assert!(Keys::revoke(&db, None, "lith").unwrap());
        assert!(Keys::by_id(&db, &k.id).unwrap().is_none());
        // The same secret after a restart: URLs stay valid.
        assert_eq!(Keys::load(&db).unwrap().sign(&k.id, "ent_1"), sig);
    }

    #[test]
    fn user_sigs_follow_the_epoch() {
        let t = tempfile::tempdir().unwrap();
        let db = crate::state::open(t.path()).unwrap();
        let keys = Keys::load(&db).unwrap();
        let sig = keys.sign_user("usr_ab", 3, "ent_1");
        let Some(Signer::User { user_id, mac }) = keys.verify(&sig, "ent_1") else {
            panic!("not a person's sig: {sig}");
        };
        assert_eq!(user_id, "usr_ab");
        assert!(keys.verify_user("usr_ab", 3, "ent_1", &mac));
        assert!(!keys.verify_user("usr_ab", 4, "ent_1", &mac));
        assert!(!keys.verify_user("usr_ab", 3, "ent_2", &mac));
    }

    #[test]
    fn origins_normalize() {
        assert_eq!(
            normalize_origin("https://Lith.Example.com/").as_deref(),
            Some("https://lith.example.com")
        );
        assert_eq!(
            normalize_origin("http://localhost:8080").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(normalize_origin("ftp://x"), None);
        assert_eq!(normalize_origin("https://x/path"), None);
    }
}
