//! People's own libraries, invitations and leaving (docs/proposal.md, 6.12).
//!
//! With `[users] personal_root` set, each person gets a library at `<personal_root>/<name>`, private and theirs,
//! made the first time they upload (or open it). It is where their uploads go unless they say otherwise.
//! Removing a person never deletes anything: their personal library is handed to someone, or detached (its
//! files stay on disk); their keys go to the owner, disabled.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::accounts::{self, Role, UserRow};
use crate::app::{App, Library};
use crate::http::error::{ApiError, ApiResult};
use crate::libraries::{self, NewLibrary};
use crate::principal::{Principal, Visibility};
use crate::util;

/// A person's personal library ID: `lib_p-<name>` (names are unique and safe in IDs, lower-cased here).
fn personal_id(name: &str) -> String {
    let short: String = name
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(36)
        .collect();
    format!("p-{short}")
}

/// The caller's personal library: the one they have, else one made now when `[users] personal_root` is set.
/// `None` when there is none to be had. The caller's access was worked out before a new one existed: ask
/// `App::principal` again to use it.
pub fn personal_library(app: &Arc<App>, p: &Principal) -> ApiResult<Option<Arc<Library>>> {
    let Some(u) = &p.user else { return Ok(None) };
    if let Some(id) = &u.personal
        && let Some(lib) = app.library(id)
    {
        return Ok((!lib.is_offline()).then_some(lib));
    }
    let Some(root) = app.config.users.personal_root.clone() else {
        return Ok(None);
    };
    let path = root.join(&u.name);
    std::fs::create_dir_all(&path)
        .map_err(|e| ApiError::internal().detail(format!("cannot make {}: {e}", path.display())))?;
    let lib = libraries::add(
        app,
        NewLibrary {
            id: personal_id(&u.name),
            name: format!("{}’s photos", u.display),
            path,
            read_only: false,
            trash_days: 30,
            watch: crate::config::WatchMode::Auto,
            poll_seconds: 60,
            owner: Some(u.id.clone()),
            visibility: Visibility::Private,
            personal: true,
        },
    )?;
    app.state.write(|t| {
        t.execute(
            "UPDATE users SET personal = ? WHERE id = ?",
            params![lib.api_id, u.id],
        )?;
        Ok(())
    })?;
    // Its root is known once its first scan ran (an empty folder: a moment).
    for _ in 0..200 {
        if !lib.root_id.read().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if lib.root_id.read().is_empty() {
        crate::indexer::scan(app, &lib).map_err(ApiError::from)?;
    }
    Ok(Some(lib))
}

/// A one-time invitation link token for `user` (7 days), shown once.
pub fn invite(app: &App, user: &str) -> anyhow::Result<String> {
    let token = util::b64url(&util::random_bytes::<24>());
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    app.state.write(|t| {
        t.execute("DELETE FROM invites WHERE user = ?", [user])?;
        t.execute(
            "INSERT INTO invites (hash, user, expires) VALUES (?, ?, ?)",
            params![hash, user, util::now_secs() + 7 * 86400],
        )?;
        Ok(())
    })?;
    Ok(token)
}

/// The person an invitation token is for, while it is valid.
pub fn invited(app: &App, token: &str) -> anyhow::Result<Option<UserRow>> {
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    let user: Option<String> = app.state.read(|c| {
        Ok(c.query_row(
            "SELECT user FROM invites WHERE hash = ? AND expires > ?",
            params![hash, util::now_secs()],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    match user {
        Some(u) => accounts::by_id(&app.state, &u),
        None => Ok(None),
    }
}

/// Accepts an invitation: the password set, the token gone.
pub fn accept(app: &App, token: &str, password: &str) -> anyhow::Result<Option<UserRow>> {
    let Some(u) = invited(app, token)? else {
        return Ok(None);
    };
    accounts::set_password(&app.state, &u.id, password)?;
    let hash = Sha256::digest(token.as_bytes()).to_vec();
    app.state.write(|t| {
        t.execute("DELETE FROM invites WHERE hash = ?", [hash])?;
        Ok(())
    })?;
    accounts::by_id(&app.state, &u.id)
}

/// Removes a person: their personal library handed to `hand_to` or detached; their keys to the owner, disabled;
/// their sessions ended. Nothing on disk is touched.
pub fn remove(app: &App, user: &UserRow, hand_to: Option<&str>) -> anyhow::Result<()> {
    if user.role == Role::Owner {
        anyhow::bail!("the owner cannot be removed");
    }
    let owner = accounts::owner(&app.state)?.map(|u| u.id);
    if let Some(lib) = &user.personal {
        match hand_to {
            Some(to) => {
                app.state.write(|t| {
                    t.execute(
                        "UPDATE libraries SET owner = ? WHERE id = ?",
                        params![to, lib],
                    )?;
                    Ok(())
                })?;
            }
            None => {
                if let Some(l) = app.library(lib) {
                    libraries::detach(app, &l)?;
                }
            }
        }
    }
    app.state.write(|t| {
        t.execute(
            "UPDATE keys SET owner = ?, disabled = 1 WHERE owner = ?",
            params![owner, user.id],
        )?;
        t.execute("DELETE FROM sessions WHERE user = ?", [&user.id])?;
        t.execute("DELETE FROM invites WHERE user = ?", [&user.id])?;
        t.execute("DELETE FROM library_access WHERE user = ?", [&user.id])?;
        // Libraries they owned (other than the personal one): to the server's owner, as they were.
        t.execute(
            "UPDATE libraries SET owner = NULL WHERE owner = ? AND personal = 0",
            [&user.id],
        )?;
        t.execute("DELETE FROM users WHERE id = ?", [&user.id])?;
        Ok(())
    })?;
    app.reload_lib_meta()?;
    Ok(())
}

/// Whether `p` may change who sees `lib`: its owner, or an owner or admin for libraries that are not someone
/// else's private one (admins manage libraries; they do not open people's private ones, docs/proposal.md 7.2).
pub fn may_manage(app: &App, p: &Principal, lib: &str) -> bool {
    let meta = app.lib_meta.read().get(lib).cloned();
    let owner = meta.as_ref().and_then(|m| m.owner.clone());
    let mine = match (&owner, &p.person.id) {
        (Some(o), Some(me)) => o == me,
        (None, _) => p.person.role == Role::Owner,
        _ => false,
    };
    if mine {
        return true;
    }
    let others_private = meta
        .as_ref()
        .is_some_and(|m| owner.is_some() && (m.visibility == Visibility::Private || m.personal));
    p.admin_write() && !others_private
}
