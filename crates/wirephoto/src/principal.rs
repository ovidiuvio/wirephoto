//! Who is calling, and what they may do (docs/proposal.md, 7.1, 7.2 and 6.12).
//!
//! A [`Principal`] is a key (an app) or a signed-in person (the web UI). Either way it acts for a person: a key's
//! owner, or keys from before accounts, which act for the server's owner. What a person may do with each
//! library follows from its owner and visibility:
//!
//! | Library | Its owner | Owner and admins | Members |
//! |---|---|---|---|
//! | Shared with everyone | write | write | read, or write if the library says so |
//! | Shared with some people | write | as listed | as listed |
//! | Private | write | nothing | nothing |
//!
//! A key never does more than its owner may: its libraries narrow that, and a read key reads only. Every query
//! is scoped by the set of libraries the principal may read, computed once per request.

use std::collections::HashMap;

use rusqlite::params;
use wirephoto_api::Scope;

use crate::accounts::{Role, UserRow};
use crate::auth::{KeyRow, Keys};
use crate::db::Db;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Read,
    Write,
}

impl Access {
    pub fn parse(s: &str) -> Access {
        if s == "write" {
            Access::Write
        } else {
            Access::Read
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Everyone,
    People,
    Private,
}

impl Visibility {
    pub fn parse(s: &str) -> Visibility {
        match s {
            "people" => Visibility::People,
            "private" => Visibility::Private,
            _ => Visibility::Everyone,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Visibility::Everyone => "everyone",
            Visibility::People => "people",
            Visibility::Private => "private",
        }
    }
}

/// A library's owner and who sees it (`state.db` `libraries` and `library_access`).
#[derive(Debug, Clone)]
pub struct LibMeta {
    pub id: String,
    /// `None`: the server's owner.
    pub owner: Option<String>,
    pub visibility: Visibility,
    pub everyone_access: Access,
    pub personal: bool,
    pub quota: Option<i64>,
    /// With `People`: who else, and how.
    pub people: HashMap<String, Access>,
}

impl LibMeta {
    pub fn everyone(id: &str) -> LibMeta {
        LibMeta {
            id: id.to_string(),
            owner: None,
            visibility: Visibility::Everyone,
            everyone_access: Access::Read,
            personal: false,
            quota: None,
            people: HashMap::new(),
        }
    }
}

/// Makes sure every configured library has a row: a library from before accounts belongs to the server's owner
/// and is shared with everyone, members reading only (docs/proposal.md, 11.1).
pub fn ensure_libraries(state: &Db, ids: &[String]) -> anyhow::Result<()> {
    let now = crate::util::now_secs();
    state.write(|t| {
        for id in ids {
            t.execute(
                "INSERT OR IGNORE INTO libraries (id, created) VALUES (?, ?)",
                params![id, now],
            )?;
        }
        Ok(())
    })
}

pub fn load_meta(state: &Db) -> anyhow::Result<HashMap<String, LibMeta>> {
    state.read(|c| {
        let mut out = HashMap::new();
        let mut st = c.prepare(
            "SELECT id, owner, visibility, everyone_access, personal, quota FROM libraries WHERE detached = 0",
        )?;
        let rows = st.query_map([], |r| {
            Ok(LibMeta {
                id: r.get(0)?,
                owner: r.get(1)?,
                visibility: Visibility::parse(&r.get::<_, String>(2)?),
                everyone_access: Access::parse(&r.get::<_, String>(3)?),
                personal: r.get::<_, i64>(4)? != 0,
                quota: r.get(5)?,
                people: HashMap::new(),
            })
        })?;
        for m in rows {
            let m = m?;
            out.insert(m.id.clone(), m);
        }
        let mut st = c.prepare("SELECT library, user, access FROM library_access")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for r in rows {
            let (lib, user, access) = r?;
            if let Some(m) = out.get_mut(&lib) {
                m.people.insert(user, Access::parse(&access));
            }
        }
        Ok(out)
    })
}

/// The person a principal acts for, as far as access goes.
#[derive(Debug, Clone)]
pub struct Person {
    /// `None`: the server's owner before an owner account exists.
    pub id: Option<String>,
    pub role: Role,
}

impl Person {
    pub fn of(user: &UserRow) -> Person {
        Person {
            id: Some(user.id.clone()),
            role: user.role,
        }
    }

    /// The server's owner, for keys that have no owner (made before accounts, or by the command line).
    pub fn server_owner(owner: Option<&UserRow>) -> Person {
        Person {
            id: owner.map(|u| u.id.clone()),
            role: Role::Owner,
        }
    }
}

/// What `person` may do with a library.
pub fn person_access(person: &Person, meta: &LibMeta) -> Option<Access> {
    let owns = match (&meta.owner, &person.id) {
        (Some(o), Some(p)) => o == p,
        // A library of the server's owner: theirs.
        (None, _) => person.role == Role::Owner,
        (Some(_), None) => false,
    };
    if owns {
        return Some(Access::Write);
    }
    match meta.visibility {
        Visibility::Private => None,
        Visibility::People => person.id.as_ref().and_then(|p| meta.people.get(p).copied()),
        Visibility::Everyone => {
            if person.role.manages() {
                Some(Access::Write)
            } else {
                Some(meta.everyone_access)
            }
        }
    }
}

/// Who is calling.
#[derive(Debug, Clone)]
pub struct Principal {
    /// `key_…` or `usr_…`: whose uploads and signed URLs these are.
    pub id: String,
    /// The key's name, or the person's: what the access log and audit trail show.
    pub name: String,
    pub key: Option<KeyRow>,
    /// The person: signed in, or the key's owner (`None` for an owner-less key before setup).
    pub user: Option<UserRow>,
    pub person: Person,
    access: HashMap<String, Access>,
    /// Smart albums shared with the person: what their rules match, as their owner sees it (SQL over `e`).
    pub smart: Vec<SmartReach>,
}

/// A smart album shared with someone, compiled: the photos it lets them reach.
#[derive(Debug, Clone)]
pub struct SmartReach {
    pub sql: String,
    pub args: Vec<rusqlite::types::Value>,
}

impl Principal {
    /// Works out what the principal may do with each library.
    pub fn new(
        metas: &HashMap<String, LibMeta>,
        libraries: &[String],
        key: Option<KeyRow>,
        user: Option<UserRow>,
        owner: Option<&UserRow>,
    ) -> Principal {
        let person = match (&key, &user) {
            (_, Some(u)) => Person::of(u),
            (Some(_), None) => Person::server_owner(owner),
            (None, None) => Person {
                id: None,
                role: Role::Member,
            },
        };
        let mut access = HashMap::new();
        // An upload-only key reads nothing (its uploads go through `write::acting`).
        let libraries: &[String] = if key.as_ref().is_some_and(|k| k.upload_only().is_some()) {
            &[]
        } else {
            libraries
        };
        for lib in libraries {
            let meta = metas
                .get(lib)
                .cloned()
                .unwrap_or_else(|| LibMeta::everyone(lib));
            let Some(mut a) = person_access(&person, &meta) else {
                continue;
            };
            if let Some(k) = &key {
                if !k.may_use(lib) {
                    continue;
                }
                if k.scope != Scope::Write {
                    a = Access::Read;
                }
            }
            access.insert(lib.clone(), a);
        }
        let (id, name) = match (&key, &user) {
            (Some(k), _) => (k.id.clone(), k.name.clone()),
            (None, Some(u)) => (u.id.clone(), u.name.clone()),
            (None, None) => (String::new(), String::new()),
        };
        Principal {
            id,
            name,
            key,
            user,
            person,
            access,
            smart: Vec::new(),
        }
    }

    /// May read the library.
    pub fn may_use(&self, library: &str) -> bool {
        self.access.contains_key(library)
    }

    pub fn may_write(&self, library: &str) -> bool {
        self.access.get(library) == Some(&Access::Write)
    }

    pub fn access(&self, library: &str) -> Option<Access> {
        self.access.get(library).copied()
    }

    /// The libraries the principal may read.
    pub fn readable(&self) -> Vec<String> {
        let mut v: Vec<String> = self.access.keys().cloned().collect();
        v.sort();
        v
    }

    /// Writes at all: a write key, or a person (whose access is per library).
    pub fn is_write(&self) -> bool {
        match &self.key {
            Some(k) => k.scope == Scope::Write,
            None => self.user.is_some(),
        }
    }

    /// The scope apps read in `GET /v1`: exactly "read" or "write" (lith and lithmakase compare it).
    pub fn scope(&self) -> Scope {
        if self.is_write() {
            Scope::Write
        } else {
            Scope::Read
        }
    }

    /// May read the server's state (`/v1/admin` GETs).
    pub fn admin_read(&self) -> bool {
        match &self.key {
            Some(k) => (k.has("admin") || k.has("admin:read")) && self.person.role.manages(),
            None => self.user.as_ref().is_some_and(|u| u.role.manages()),
        }
    }

    /// May change the server's state (`/v1/admin` writes).
    pub fn admin_write(&self) -> bool {
        match &self.key {
            Some(k) => k.has("admin") && self.person.role.manages(),
            None => self.user.as_ref().is_some_and(|u| u.role.manages()),
        }
    }

    /// The server's owner, signed in (not through a key): the only one who may empty the trash.
    pub fn owner_session(&self) -> bool {
        self.key.is_none() && self.user.as_ref().is_some_and(|u| u.role == Role::Owner)
    }

    /// An upload-only key's folder.
    pub fn upload_only(&self) -> Option<&str> {
        self.key.as_ref().and_then(|k| k.upload_only())
    }

    /// Albums shown as folders (a key that opted in).
    pub fn album_folders(&self) -> bool {
        self.key.as_ref().is_some_and(|k| k.folders)
    }

    /// The `sig` for an entry's URLs.
    pub fn sign(&self, keys: &Keys, entry_id: &str) -> String {
        match (&self.key, &self.user) {
            (Some(k), _) => keys.sign(&k.id, entry_id),
            (None, Some(u)) => keys.sign_user(&u.id, u.epoch, entry_id),
            (None, None) => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str, role: Role) -> UserRow {
        UserRow {
            id: id.into(),
            name: id.into(),
            display: id.into(),
            role,
            personal: None,
            upload_to: None,
            quota: None,
            epoch: 0,
            accent: None,
            created: 0,
            disabled: false,
            has_password: true,
        }
    }

    fn meta(id: &str, owner: Option<&str>, vis: Visibility) -> LibMeta {
        LibMeta {
            owner: owner.map(String::from),
            visibility: vis,
            ..LibMeta::everyone(id)
        }
    }

    #[test]
    fn who_sees_what() {
        let owner = user("usr_o", Role::Owner);
        let admin = user("usr_a", Role::Admin);
        let ana = user("usr_ana", Role::Member);
        let bob = user("usr_bob", Role::Member);
        let mut metas = HashMap::new();
        metas.insert(
            "lib_photos".into(),
            meta("lib_photos", None, Visibility::Everyone),
        );
        metas.insert(
            "lib_ana".into(),
            meta("lib_ana", Some("usr_ana"), Visibility::Private),
        );
        let mut shared = meta("lib_couple", Some("usr_ana"), Visibility::People);
        shared.people.insert("usr_bob".into(), Access::Write);
        metas.insert("lib_couple".into(), shared);
        let libs: Vec<String> = metas.keys().cloned().collect();
        let p = |u: &UserRow| Principal::new(&metas, &libs, None, Some(u.clone()), Some(&owner));

        let o = p(&owner);
        assert!(o.may_write("lib_photos"));
        assert!(
            !o.may_use("lib_ana"),
            "a private library is private from the owner too"
        );
        assert!(!o.may_use("lib_couple"));

        let a = p(&admin);
        assert!(a.may_write("lib_photos"));
        assert!(!a.may_use("lib_ana"));

        let an = p(&ana);
        assert_eq!(an.access("lib_photos"), Some(Access::Read));
        assert!(an.may_write("lib_ana"));
        assert!(an.may_write("lib_couple"));

        let b = p(&bob);
        assert!(!b.may_use("lib_ana"));
        assert!(b.may_write("lib_couple"));
    }

    #[test]
    fn keys_never_exceed_their_owner() {
        let owner = user("usr_o", Role::Owner);
        let ana = user("usr_ana", Role::Member);
        let mut metas = HashMap::new();
        metas.insert(
            "lib_photos".into(),
            meta("lib_photos", None, Visibility::Everyone),
        );
        metas.insert(
            "lib_ana".into(),
            meta("lib_ana", Some("usr_ana"), Visibility::Private),
        );
        let libs: Vec<String> = metas.keys().cloned().collect();
        let key = |owner_id: Option<&str>, scope: Scope| KeyRow {
            id: "key_x".into(),
            name: "x".into(),
            scope,
            libraries: None,
            origin: None,
            created: 0,
            last_used: None,
            owner: owner_id.map(String::from),
            scopes: vec![],
            expires: None,
            disabled: false,
            folders: false,
            upload_to: None,
        };
        // A member's write key: write their own, read the shared one.
        let k = Principal::new(
            &metas,
            &libs,
            Some(key(Some("usr_ana"), Scope::Write)),
            Some(ana.clone()),
            Some(&owner),
        );
        assert!(k.may_write("lib_ana"));
        assert_eq!(k.access("lib_photos"), Some(Access::Read));
        // A key from before accounts acts for the owner: everything shared, nothing private.
        let k = Principal::new(
            &metas,
            &libs,
            Some(key(None, Scope::Write)),
            None,
            Some(&owner),
        );
        assert!(k.may_write("lib_photos"));
        assert!(!k.may_use("lib_ana"));
        // A read key reads only.
        let k = Principal::new(&metas, &libs, Some(key(None, Scope::Read)), None, None);
        assert_eq!(k.access("lib_photos"), Some(Access::Read));
        assert_eq!(k.scope(), Scope::Read);
    }
}
