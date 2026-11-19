//! People: accounts, passwords, sessions and the setup code (docs/proposal.md, 7.3).
//!
//! The first person is the **owner**, made on the setup page with a code the server prints in its log while no
//! owner exists (a new one at every start). Owners and admins invite others; members see the libraries they are
//! given and their own.
//!
//! Passwords are argon2id PHC strings. A session is 32 random bytes in an `HttpOnly` cookie, stored hashed,
//! 30 days from when it was last used.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use parking_lot::Mutex;
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::db::Db;
use crate::util;

pub const SESSION_COOKIE: &str = "wp_session";
pub const SESSION_DAYS: i64 = 30;
pub const MIN_PASSWORD: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Owner,
    Admin,
    Member,
}

impl Role {
    pub fn parse(s: &str) -> Role {
        match s {
            "owner" => Role::Owner,
            "admin" => Role::Admin,
            _ => Role::Member,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::Member => "member",
        }
    }

    /// Owners and admins manage the server.
    pub fn manages(self) -> bool {
        matches!(self, Role::Owner | Role::Admin)
    }
}

#[derive(Debug, Clone)]
pub struct UserRow {
    pub id: String,
    pub name: String,
    pub display: String,
    pub role: Role,
    pub personal: Option<String>,
    pub upload_to: Option<String>,
    pub quota: Option<i64>,
    pub epoch: i64,
    pub accent: Option<String>,
    pub created: i64,
    pub disabled: bool,
    pub has_password: bool,
}

const COLS: &str = "id, name, display, role, personal, upload_to, quota, epoch, accent, created, disabled, \
    password IS NOT NULL";

fn user_row(r: &rusqlite::Row) -> rusqlite::Result<UserRow> {
    Ok(UserRow {
        id: r.get(0)?,
        name: r.get(1)?,
        display: r.get(2)?,
        role: Role::parse(&r.get::<_, String>(3)?),
        personal: r.get(4)?,
        upload_to: r.get(5)?,
        quota: r.get(6)?,
        epoch: r.get(7)?,
        accent: r.get(8)?,
        created: r.get(9)?,
        disabled: r.get::<_, i64>(10)? != 0,
        has_password: r.get::<_, i64>(11)? != 0,
    })
}

fn argon() -> Argon2<'static> {
    // OWASP's argon2id baseline: 19 MiB, 2 passes, 1 lane.
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(19 * 1024, 2, 1, None).expect("valid argon2 parameters"),
    )
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::encode_b64(&util::random_bytes::<16>())
        .map_err(|e| anyhow::anyhow!("salt: {e}"))?;
    Ok(argon()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("hashing: {e}"))?
        .to_string())
}

pub fn check_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .is_some_and(|h| argon().verify_password(password.as_bytes(), &h).is_ok())
}

/// A name people sign in with: letters, digits, `.`, `-`, `_`, 1–32 characters.
pub fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

pub fn by_id(state: &Db, id: &str) -> anyhow::Result<Option<UserRow>> {
    state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM users WHERE id = ?"),
            [id],
            user_row,
        )
        .optional()?)
    })
}

pub fn by_name(state: &Db, name: &str) -> anyhow::Result<Option<UserRow>> {
    state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM users WHERE name = ?"),
            [name],
            user_row,
        )
        .optional()?)
    })
}

pub fn list(state: &Db) -> anyhow::Result<Vec<UserRow>> {
    state.read(|c| {
        let mut st = c.prepare(&format!("SELECT {COLS} FROM users ORDER BY created"))?;
        let rows = st.query_map([], user_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    })
}

pub fn owner(state: &Db) -> anyhow::Result<Option<UserRow>> {
    state.read(|c| {
        Ok(c.query_row(
            &format!("SELECT {COLS} FROM users WHERE role = 'owner' ORDER BY created LIMIT 1"),
            [],
            user_row,
        )
        .optional()?)
    })
}

/// A new person. `password` `None`: invited, signs up through an invite link.
pub fn create(
    state: &Db,
    name: &str,
    display: &str,
    role: Role,
    password: Option<&str>,
) -> anyhow::Result<UserRow> {
    let id = util::random_id("usr_");
    let hash = password.map(hash_password).transpose()?;
    let now = util::now_secs();
    state.write(|t| {
        t.execute(
            "INSERT INTO users (id, name, display, role, password, created) VALUES (?, ?, ?, ?, ?, ?)",
            params![id, name, display, role.as_str(), hash, now],
        )?;
        Ok(())
    })?;
    by_id(state, &id)?.ok_or_else(|| anyhow::anyhow!("user {id} not found after insert"))
}

/// The person with this name and password, when both match and the account is enabled.
pub fn sign_in(state: &Db, name: &str, password: &str) -> anyhow::Result<Option<UserRow>> {
    let found: Option<(String, Option<String>)> = state.read(|c| {
        Ok(c.query_row(
            "SELECT id, password FROM users WHERE name = ? AND disabled = 0",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    match found {
        Some((id, Some(hash))) if check_password(&hash, password) => by_id(state, &id),
        Some(_) => Ok(None),
        None => {
            // The same work as a real check, so the time taken does not say whether the name exists.
            static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            let dummy =
                DUMMY.get_or_init(|| hash_password("not anyone's password").unwrap_or_default());
            check_password(dummy, password);
            Ok(None)
        }
    }
}

pub fn set_password(state: &Db, user: &str, password: &str) -> anyhow::Result<()> {
    let hash = hash_password(password)?;
    state.write(|t| {
        t.execute(
            "UPDATE users SET password = ?, epoch = epoch + 1 WHERE id = ?",
            params![hash, user],
        )?;
        t.execute("DELETE FROM sessions WHERE user = ?", [user])?;
        Ok(())
    })
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub user: String,
    pub created: i64,
    pub last_seen: i64,
    pub expires: i64,
}

pub fn token_hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A new session for `user`: the cookie value, shown once.
pub fn new_session(
    state: &Db,
    user: &str,
    agent: Option<&str>,
    address: Option<&str>,
) -> anyhow::Result<String> {
    let token = util::b64url(&util::random_bytes::<32>());
    let now = util::now_secs();
    state.write(|t| {
        t.execute(
            "INSERT INTO sessions (hash, user, created, last_seen, expires, agent, address) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![token_hash(&token), user, now, now, now + SESSION_DAYS * 86400, agent, address],
        )?;
        Ok(())
    })?;
    Ok(token)
}

/// The session for a cookie value, when it exists and has not expired; extended (sliding) at most once a minute.
pub fn session(state: &Db, token: &str) -> anyhow::Result<Option<SessionRow>> {
    let hash = token_hash(token);
    let now = util::now_secs();
    let s: Option<SessionRow> = state.read(|c| {
        Ok(c.query_row(
            "SELECT user, created, last_seen, expires FROM sessions WHERE hash = ?",
            [&hash],
            |r| {
                Ok(SessionRow {
                    user: r.get(0)?,
                    created: r.get(1)?,
                    last_seen: r.get(2)?,
                    expires: r.get(3)?,
                })
            },
        )
        .optional()?)
    })?;
    let Some(s) = s else { return Ok(None) };
    if s.expires <= now {
        return Ok(None);
    }
    if now - s.last_seen >= 60 {
        let _ = state.write(|t| {
            Ok(t.execute(
                "UPDATE sessions SET last_seen = ?, expires = ? WHERE hash = ?",
                params![now, now + SESSION_DAYS * 86400, hash],
            )?)
        });
    }
    Ok(Some(s))
}

pub fn end_session(state: &Db, token: &str) -> anyhow::Result<()> {
    state.write(|t| {
        t.execute("DELETE FROM sessions WHERE hash = ?", [token_hash(token)])?;
        Ok(())
    })
}

/// A new setup code while no owner exists: printed in the log, its hash kept. Changes at every start.
pub fn new_setup_code(state: &Db) -> anyhow::Result<String> {
    let code = util::b64url(&util::random_bytes::<12>());
    state.meta_set("setup_code", &token_hash(&code))?;
    Ok(code)
}

pub fn setup_code_ok(state: &Db, code: &str) -> anyhow::Result<bool> {
    use subtle::ConstantTimeEq;
    Ok(match state.meta_get("setup_code")? {
        Some(h) => bool::from(h.as_slice().ct_eq(&token_hash(code))),
        None => false,
    })
}

/// Failed sign-ins per address: after 5, each next try must wait twice as long as the last (from 1 s, at most
/// 5 minutes). Per address only, so nobody can lock an account out by guessing its password (docs/proposal.md,
/// 7.6); per account there is only the time argon2 takes.
#[derive(Default)]
pub struct Throttle {
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
}

impl Throttle {
    /// How long this address must still wait, if at all.
    pub fn wait(&self, ip: Option<IpAddr>) -> Option<Duration> {
        let ip = ip?;
        let map = self.failures.lock();
        let (n, last) = map.get(&ip)?;
        if *n < 5 {
            return None;
        }
        let delay = Duration::from_secs((1u64 << (n - 5).min(8)).min(300));
        let since = last.elapsed();
        (since < delay).then(|| delay - since)
    }

    pub fn failed(&self, ip: Option<IpAddr>) {
        if let Some(ip) = ip {
            let mut map = self.failures.lock();
            let e = map.entry(ip).or_insert((0, Instant::now()));
            e.0 += 1;
            e.1 = Instant::now();
            if map.len() > 10_000 {
                map.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(3600));
            }
        }
    }

    pub fn succeeded(&self, ip: Option<IpAddr>) {
        if let Some(ip) = ip {
            self.failures.lock().remove(&ip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_and_sessions() {
        let t = tempfile::tempdir().unwrap();
        let db = crate::state::open(t.path()).unwrap();
        let u = create(&db, "ana", "Ana", Role::Owner, Some("correct horse")).unwrap();
        assert!(sign_in(&db, "ana", "correct horse").unwrap().is_some());
        assert!(sign_in(&db, "ana", "wrong").unwrap().is_none());
        assert!(sign_in(&db, "bob", "correct horse").unwrap().is_none());
        let tok = new_session(&db, &u.id, None, None).unwrap();
        assert_eq!(session(&db, &tok).unwrap().unwrap().user, u.id);
        set_password(&db, &u.id, "battery staple").unwrap();
        assert!(
            session(&db, &tok).unwrap().is_none(),
            "a new password ends sessions"
        );
        assert_eq!(by_id(&db, &u.id).unwrap().unwrap().epoch, 1);
    }

    #[test]
    fn setup_codes() {
        let t = tempfile::tempdir().unwrap();
        let db = crate::state::open(t.path()).unwrap();
        let code = new_setup_code(&db).unwrap();
        assert!(setup_code_ok(&db, &code).unwrap());
        assert!(!setup_code_ok(&db, "nope").unwrap());
        let again = new_setup_code(&db).unwrap();
        assert!(!setup_code_ok(&db, &code).unwrap());
        assert!(setup_code_ok(&db, &again).unwrap());
    }

    #[test]
    fn throttle_waits_after_five() {
        let th = Throttle::default();
        let ip: Option<IpAddr> = Some("10.0.0.9".parse().unwrap());
        for _ in 0..5 {
            assert!(th.wait(ip).is_none());
            th.failed(ip);
        }
        assert!(th.wait(ip).is_some());
        th.succeeded(ip);
        assert!(th.wait(ip).is_none());
    }
}
