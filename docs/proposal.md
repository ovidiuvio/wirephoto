# wirephoto 2 — proposal

Accounts, albums, ratings and keywords, sharing, keys and settings over HTTP, and the data safety they need: the
server and its API, for the web UI, lith, lithmakase and any other app.

Status: **proposal, revision 2**, for discussion. Nothing here is built yet. When it is agreed, the parts that
survive move into [design.md](design.md) and [api.md](api.md). The web UI, one of the three clients, has its own
document, [proposal-ui.md](proposal-ui.md); references written "UI 1.9" point to its sections.

**Revision 2** follows a review against the code and both clients. What changed:

- Albums shown as folders are **opt-in per key**: lithmakase can delete a single photo in a folder view, which in
  an album would trash the original (6.4, 10.1).
- **XMP write-through is cut**: the server never replaces a file, so it cannot be built on the write pipeline
  (5.4).
- A library whose storage is **missing or unmounted is offline, never emptied** (5.5); today's indexer deletes
  the whole library in that case, which is being fixed separately.
- A smart album shows only what its **viewer** could see anyway, and only its owner changes its rules (4, 7.2).
- Writes that touch both databases go through a **pending-action row** (5.1); references re-attach
  **incrementally** (5.3).
- The timeline groups by the capture's **own local date** from a per-day counts table (6.5); search uses
  **FTS5** with a time limit (6.6); the UI's change stream **coalesces** fill-in changes (6.8).
- **Proxies and plain-HTTP LANs** are handled (7.3); `/v1/batch` carries the caller and strips cookies (7.1);
  user-signed URLs can be **revoked** (7.3); the key URL signature is **unchanged** (11.1).
- Annotating needs **write access**; annotations merge **per field** (6.3).
- `data`, `listen`, TLS on or off and the admin listener stay **file-only** (8.2).
- Phases are **reordered**: the photo views come before most admin work, and several features move later (13).
- The proposal is **split in two**: this document is the server and its API, for every client; the web UI's
  screens, visual design and frontend are in [proposal-ui.md](proposal-ui.md).
- **Several people, each with their own space**: libraries are shared with everyone, with some people, or
  private; each person gets a personal library their uploads go to; private is private through every endpoint,
  admins included (6.12, 7.2). People come before albums in the phases (13).
- **Uploading from the browser** and **managing photos from the gallery** (add to albums, remove, new album from
  a selection, upload into an album) have their API in 6.13 and their screens in UI 1.3 and 1.9.
- **Storage quotas** per person and per library, checked before the first byte, with a free-space floor on
  every disk (6.14).

## Contents

1. [Summary](#1-summary)
2. [What changes in the design, and what does not](#2-what-changes-in-the-design-and-what-does-not)
3. [Who it is for](#3-who-it-is-for)
4. [Concepts](#4-concepts)
5. [Data model](#5-data-model)
6. [API additions](#6-api-additions)
7. [Accounts, keys, sharing: the security model](#7-accounts-keys-sharing-the-security-model)
8. [Configuration](#8-configuration)
9. [Server changes](#9-server-changes)
10. [The clients: the web UI, lith and lithmakase](#10-the-clients)
11. [Migration and compatibility](#11-migration-and-compatibility)
12. [Testing](#12-testing)
13. [Phases](#13-phases)
14. [Risks](#14-risks)
15. [Decisions to make](#15-decisions-to-make)
16. [Appendix: endpoint index](#16-appendix-endpoint-index)

## 1. Summary

wirephoto today is a file server for apps: it serves the photos on a machine's disks, fast, to any app with a
key, and knows nothing about albums, people or ratings. Everything else (organising, sharing, deciding who sees
what) is left to each app, so nothing is shared between them, and running the server means a config file and a
command line.

This proposal makes it **the photo server for a household and its apps**, while keeping what makes it work today:

- **Several people, each with their own space**: an owner, admins and members; libraries **shared** with everyone
  or with some people, or **private** to one person; a personal library for each person, where their uploads go.
- **Uploading straight from the browser**, into any folder or album the person may write, with resumable
  transfers and no duplicate bytes.
- **Albums, smart albums and sets**, held by the server as references to files, so every app sees the same ones.
- **Ratings, flags, colour labels, keywords, titles, captions** and per-person favourites, shared by every app.
- **Sharing**: with members by role, and with anyone by link.
- **Keys, libraries and settings managed over HTTP** (`/v1/admin`), not only from the command line.
- **The data safety this needs**: a second database for what cannot be rebuilt, references that survive a lost
  index, libraries that go offline instead of being emptied.
- **A web UI**, served by the same binary, as the first client built on all of it
  ([proposal-ui.md](proposal-ui.md)).

It is designed around three clients of equal standing:

| Client | Uses wirephoto for |
|---|---|
| **The web UI** (new) | Running the server, browsing, organising, sharing |
| **lith** (browser editor) | Opening, editing and saving photos, through the same API |
| **lithmakase** (native editor) | The same, plus keeping its catalog's ratings, flags, labels and keywords in step with the server |

The rule that holds it together: **every feature is an API feature first**. The UI uses no endpoint an app
could not use, except the admin endpoints, which are documented too. Both editors keep working with no changes,
and **see nothing new unless a key opts in**; each gets more when it chooses to use the new endpoints.

## 2. What changes in the design, and what does not

### Kept

| Principle | How it survives |
|---|---|
| The folders on disk are the truth | Albums, smart albums and virtual folders are **references**. Nothing is copied, moved or renamed to make one. |
| Nothing is overwritten or permanently deleted | Extends to the new data: a deleted album goes to an album trash, emptied on the same terms as the file trash; a removed user's albums go to the owner. |
| A library is never emptied by accident | A library whose storage is missing or unmounted is **offline**: its entries, and everything that refers to them, are kept (5.5). |
| One container, one config file, one data folder | The UI is compiled into the binary. `state.db` sits in the same `/data`. No database server, no Node at runtime. |
| Fast in a browser | The UI uses the existing preview ladder, signed immutable URLs and the listing's displayed sizes. It adds a timeline index so a million photos lay out without listing them all. |
| App-independent | The core entry API is unchanged. Collections, annotations and shares are optional layers that apps may ignore. |
| Every request finishes on its own | Long work (rescan, verify, rebuild previews) is background work with progress in the status, started by a request that returns at once. |

### Reversed, on purpose

These lines of design.md change:

| design.md today | Proposed |
|---|---|
| "Ratings, labels, keywords, titles, edits, albums … — the apps" (Not wirephoto's job) | Albums, smart albums, ratings, flags, colour labels, keywords, titles and captions are the server's, so every app and the UI see the same ones. Edits stay the apps'. |
| "Key management and admin over HTTP — the `wirephoto` command" (Left out on purpose) | Both move to the UI and `/v1/admin`. The command keeps working; `[admin] enabled = false` restores today's posture. |
| "Sign-in with OAuth" (Later) | Accounts with passwords come first (households need them for sharing); passkeys next; OIDC later. |
| "Deleting [the index] costs a rescan, never data" | Becomes true: today it loses every key and the server secret (so every signed URL), because both live in `index.db` (`auth.rs` `Keys::load`). The new `state.db` holds them. |
| Four concepts | Seven: Library, Entry, Key, Change, plus **User**, **Collection**, **Share** (section 4). |

### Still not wirephoto's job

| | Whose |
|---|---|
| RAW development and edits | lith and lithmakase |
| Face recognition, object search, AI captions | Not planned: large models, CPU on a NAS, and privacy questions. Revisit only with a concrete need |
| Video transcoding | As before (Later in design.md) |
| Organising files on its own | wirephoto still never moves files by itself. The optional import rules (UI section 1.14) run only when the owner turns them on for an inbox folder |
| Backups of the photos | The filesystem and backup tools. wirephoto backs up its own `state.db` |

## 3. Who it is for

| Who | Typically | What they do |
|---|---|---|
| **Owner** | The person who runs the NAS | Sets the server up, adds libraries and says who sees each, makes keys for apps, watches indexing and the GPU, invites the family |
| **Member** | Partner, children | Has a **private library** of their own and sees the shared ones they are given; uploads from the browser or phone; rates, makes albums, shares |
| **Guest** | Grandparents, friends, a client | Opens a link, sees an album on a phone, maybe downloads or adds their own photos. Has no account |
| **App** | lith, lithmakase, a script, a photo frame, a phone uploader | Uses a key: reads, writes, follows changes |

The owner's first ten minutes, which the UI must make easy:

1. `docker compose up -d` with a minimal `wirephoto.toml` (only `listen` and `data`; the image ships one).
2. The log prints a one-time setup link: `https://nas:8443/setup?code=…`.
3. Setup: create the owner account; pick folders to serve (from what is mounted in the container) and whether
   each is shared with everyone or private; pick the folder people's personal libraries go in (optional); choose
   whether the GPU is used if one is found; choose HTTPS (upload a certificate, or behind a proxy).
4. Indexing starts; the Overview shows it. The timeline is usable at once.
5. Keys: "Connect lith" makes a key bound to lith's origin and shows the connection string to paste.

## 4. Concepts

| Concept | What it is | New? |
|---|---|---|
| **Library** | A folder wirephoto serves. Now with an **owner** and a **visibility**: shared with everyone, shared with some people, or private to its owner (section 6.12). Added and changed over HTTP too. | changed |
| **Entry** | A folder or file in a library. Gains optional annotations. | changed |
| **Key** | An app's access. Now owned by a user, with more scopes and an expiry. | changed |
| **Change** | A numbered record of what happened. Now also for collections and annotations, opt-in. | changed |
| **User** | A person with an account: owner, admin or member. | new |
| **Collection** | A named set of entries: an **album** (chosen by hand, ordered), a **smart album** (a saved query), or a **set** (a folder of collections). | new |
| **Share** | Access to a collection or a folder for someone else: members with a role, or a link. | new |

Two things are deliberately **not** concepts:

- **Annotations** (rating, flag, colour label, keywords, title, caption, favourite) are fields of an entry, as
  `media` is.
- **Virtual folders** are a way of presenting collections: any collection can be mounted as a folder, which
  appears in `GET /v1/entries` like any other folder (section 6.4), **for keys that opt in**. An app that knows
  nothing about collections can then browse albums as folders.

### Invariants

1. A collection holds **references**, so **a photo can be in any number of albums** at once (and match any number
   of smart albums), with no copy made: `collection_items` is keyed by (collection, entry), and
   `GET /v1/entries/{id}/collections` lists them all. The viewer's info panel shows every album that holds the
   photo, and the "Add to album" picker shows ticks for the ones it is in, so adding to several is one step.
   Removing an item never touches the file; trashing a file keeps the item (shown as in the trash) until the
   trash is emptied.
2. An item is anchored three ways: the entry ID, the file's size and name, and its SHA-256. When an entry ID
   goes away (a move between libraries, a rebuilt index), the item re-attaches as soon as a matching file is
   seen (section 5.3).
3. Annotations belong to the **file** (its entry), not to its path, and follow it through moves and an index
   rebuild the same way. Copies of the same bytes are separate files with their own annotations; the UI offers
   to copy them across.
4. Nobody sees through a collection what they could not see otherwise, except through a share, and a share
   reaches only what it names. A **smart album** is evaluated within what the person looking at it may read,
   and its rules are changed only by its owner, so sharing one never widens what anyone sees.
5. Nothing the server does on its own deletes state: a library that goes away is offline (5.5), and references
   to files that are gone are kept and shown as unavailable.
6. **A private library is private through every door**: listings, the timeline, search, smart albums, duplicates,
   hash lookups, `copyOf`, the changes stream, counts and suggestions all see only the libraries the caller may
   read. Nothing tells one person that another holds a photo, not even an upload's "already there" (7.2).

## 5. Data model

### 5.1 Three database files

| File | Holds | Losing it costs |
|---|---|---|
| `index.db` (as today) | Entries, hashes, media facts, the change log (now for every topic, section 6.8), per-day counts, the search index, tus uploads, the status snapshot | A rescan |
| `state.db` (new) | The server secret, users, sessions, keys, settings, libraries added in the UI, collections and their items, annotations, shares, pending actions | Data: kept with backups (section 9.8) |
| `audit.db` (new) | The audit trail, moved out of `index.db` | History only. Kept apart so the nightly backup of `state.db` stays small |

All are SQLite in WAL mode in `/data`. Reader connections `ATTACH` `state.db`, so a smart album's query joins
entries and annotations in one statement.

**Writes that touch both.** SQLite does not commit attached WAL databases as one, and several actions change
both: an upload into an album (the file in `index.db`, the item in `state.db`), "Keep this one" in Duplicates
(files trashed, memberships and annotations moved), detaching a library. Each writes a **pending action** row
in `state.db` first, carries out the steps, each of which is safe to repeat, and deletes the row; at start, any
row left by a crash is finished. An upload into an album also stores the album in its tus row, so an upload that
completes after a restart, or a replayed `GET /v1/tus/{id}`, still adds it.

### 5.2 `state.db` schema (first version)

```sql
CREATE TABLE meta (k TEXT PRIMARY KEY, v BLOB NOT NULL);  -- secret, schema version, paused, setup code hash

CREATE TABLE pending (                       -- actions that touch index.db and state.db (5.1)
    id INTEGER PRIMARY KEY, kind TEXT NOT NULL, args TEXT NOT NULL, created INTEGER NOT NULL
);

CREATE TABLE users (
    id          TEXT PRIMARY KEY,            -- usr_…
    name        TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display     TEXT NOT NULL,
    email       TEXT UNIQUE COLLATE NOCASE,
    role        TEXT NOT NULL,               -- owner | admin | member
    password    TEXT,                        -- argon2id PHC string; NULL: passkeys only or invited
    personal    TEXT,                        -- their personal library (lib_…), made on first need (6.12)
    upload_to   TEXT,                        -- folder uploads go to by default; NULL: Uploads/ in their personal library
    quota       INTEGER,                     -- bytes they may store in all (6.14); NULL: no limit
    epoch       INTEGER NOT NULL DEFAULT 0,  -- in the MAC of user-signed URLs; bumped on a new password,
                                             -- "sign out everywhere" or disable, so those URLs stop working
    created     INTEGER NOT NULL,
    disabled    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE library_access (                -- who else may use a library shared with some people (6.12)
    library TEXT NOT NULL, user TEXT NOT NULL, access TEXT NOT NULL,   -- read | write
    PRIMARY KEY (library, user)
);
CREATE TABLE passkeys (id BLOB PRIMARY KEY, user TEXT NOT NULL, name TEXT, public_key BLOB NOT NULL,
                       counter INTEGER NOT NULL, created INTEGER NOT NULL, last_used INTEGER);
CREATE TABLE sessions (
    hash      BLOB PRIMARY KEY,              -- SHA-256 of the cookie value
    user      TEXT NOT NULL,
    created   INTEGER NOT NULL, last_seen INTEGER NOT NULL, expires INTEGER NOT NULL,
    agent     TEXT, address TEXT
);
CREATE TABLE invites (hash BLOB PRIMARY KEY, user TEXT NOT NULL, expires INTEGER NOT NULL);

CREATE TABLE keys (                          -- moved from index.db, extended
    id          TEXT PRIMARY KEY,            -- key_… (unchanged, so signed URLs survive)
    name        TEXT NOT NULL UNIQUE,
    owner       TEXT NOT NULL,               -- usr_…
    hash        BLOB NOT NULL UNIQUE,
    prev_hash   BLOB,                        -- the secret before a rotation, accepted until prev_until
    prev_until  INTEGER,
    scopes      TEXT NOT NULL,               -- comma list: read, write, annotate, share, upload, admin:read, admin
    libraries   TEXT,                        -- NULL: all the owner may use
    collections TEXT,                        -- NULL: not limited to collections
    upload_to   TEXT,                        -- the one folder an upload-only key writes into
    folders     INTEGER NOT NULL DEFAULT 0,  -- 1: show albums as folders (lib_collections, 6.4)
    origin      TEXT,
    created     INTEGER NOT NULL,
    expires     INTEGER,
    last_used   INTEGER,
    last_client TEXT,
    disabled    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE key_usage (key TEXT NOT NULL, day INTEGER NOT NULL, requests INTEGER NOT NULL,
                        errors INTEGER NOT NULL, bytes INTEGER NOT NULL, PRIMARY KEY (key, day));
                                             -- counted in memory, written once a minute (9.9)

CREATE TABLE settings (k TEXT PRIMARY KEY, v TEXT NOT NULL, updated INTEGER NOT NULL, by TEXT);  -- JSON values

CREATE TABLE libraries (                     -- every library's owner and visibility (6.12), and the config
    id          TEXT PRIMARY KEY,            -- of those added over HTTP
    config      TEXT,                        -- NULL: defined by [[library]] in wirephoto.toml
    owner       TEXT NOT NULL,               -- usr_…; the server's owner for libraries from before accounts
    visibility  TEXT NOT NULL DEFAULT 'everyone',  -- everyone | people | private
    everyone_access TEXT NOT NULL DEFAULT 'read',  -- with `everyone`: what members may do, read | write
    personal    INTEGER NOT NULL DEFAULT 0,  -- 1: a person's personal library, under [users] personal_root
    quota       INTEGER,                     -- bytes the library may hold (6.14); NULL: no limit
    created     INTEGER NOT NULL,
    detached    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE collections (
    id          TEXT PRIMARY KEY,            -- col_…
    kind        TEXT NOT NULL,               -- album | smart | set
    parent      TEXT,                        -- a set, or NULL at the top
    owner       TEXT NOT NULL,
    name        TEXT NOT NULL,
    description TEXT,
    rules       TEXT,                        -- smart: the query (section 6.6), as JSON
    sort        TEXT NOT NULL DEFAULT 'taken',   -- taken | -taken | name | custom
    cover       TEXT,                        -- entry ID; NULL: the first item
    cover_focus TEXT,                        -- "x,y" in 0..1
    landing     TEXT,                        -- folder entry ID uploads into this album go to; NULL: UI 1.9
    mounted     INTEGER NOT NULL DEFAULT 1,  -- shown as a virtual folder (to keys that opt in)
    count       INTEGER,                     -- cached item count, kept current from changes
    created     INTEGER NOT NULL,
    updated     INTEGER NOT NULL,
    etag        TEXT NOT NULL,
    trashed_at  INTEGER
);
CREATE TABLE collection_items (
    collection  TEXT NOT NULL,
    entry       TEXT NOT NULL,               -- ent_…
    size        INTEGER NOT NULL,            -- anchors for re-attaching (5.3): size and name at once,
    name        TEXT NOT NULL,               -- then SHA-256 once known
    sha256      BLOB,
    position    TEXT NOT NULL,               -- fractional index, so a move rewrites one row
    caption     TEXT,
    added_by    TEXT,                        -- usr_…, key_…, or a guest's typed name with the share ID
    added_at    INTEGER NOT NULL,
    PRIMARY KEY (collection, entry)
);
CREATE INDEX collection_items_entry ON collection_items(entry);
CREATE INDEX collection_items_sha ON collection_items(sha256);

CREATE TABLE annotations (
    entry       TEXT PRIMARY KEY,
    size        INTEGER NOT NULL,
    name        TEXT NOT NULL,
    sha256      BLOB,
    rating      INTEGER NOT NULL DEFAULT 0,  -- 0..5; 0 is unrated, as in lithmakase's catalog and Lightroom
    flag        INTEGER NOT NULL DEFAULT 0,  -- 1 pick, -1 reject, 0 none
    label       TEXT,                        -- red | yellow | green | blue | purple, or any other text
                                             -- (Lightroom's custom labels, which lithmakase keeps)
    title       TEXT,
    caption     TEXT,
    times       TEXT NOT NULL,               -- JSON: when and by whom each field last changed (6.3)
    etag        TEXT NOT NULL
);
CREATE INDEX annotations_sha ON annotations(sha256);
CREATE TABLE keywords (id INTEGER PRIMARY KEY, parent INTEGER, name TEXT NOT NULL,
                       UNIQUE (parent, name COLLATE NOCASE));
CREATE TABLE entry_keywords (entry TEXT NOT NULL, keyword INTEGER NOT NULL, PRIMARY KEY (entry, keyword));
CREATE INDEX entry_keywords_keyword ON entry_keywords(keyword);
CREATE TABLE favourites (user TEXT NOT NULL, entry TEXT NOT NULL, added INTEGER NOT NULL,
                         PRIMARY KEY (user, entry));
CREATE TABLE stored_by (                     -- who put a file into a library they do not own (6.14)
    entry TEXT PRIMARY KEY, user TEXT NOT NULL,
    size INTEGER NOT NULL, name TEXT NOT NULL, sha256 BLOB   -- anchors for re-attaching (5.3)
);
CREATE INDEX stored_by_user ON stored_by(user);

CREATE TABLE shares (
    id          TEXT PRIMARY KEY,            -- shr_…
    target      TEXT NOT NULL,               -- col_… or a folder's ent_…
    created_by  TEXT NOT NULL,
    token_hash  BLOB UNIQUE,                 -- links only
    password    TEXT,                        -- argon2id; NULL: none
    epoch       INTEGER NOT NULL DEFAULT 0,  -- bumped on a new password or revoke: old URLs stop working
    expires     INTEGER,
    allow       TEXT NOT NULL,               -- comma list: originals, zip, upload, dates, captions
    max_preview INTEGER NOT NULL DEFAULT 2560,
    upload_quota INTEGER,                    -- guest uploads (phase 6): bytes allowed, and used so far
    uploaded     INTEGER NOT NULL DEFAULT 0,
    created     INTEGER NOT NULL,
    revoked     INTEGER
);
CREATE TABLE share_members (share TEXT NOT NULL, user TEXT NOT NULL, role TEXT NOT NULL,  -- viewer|contributor|editor
                            PRIMARY KEY (share, user));
CREATE TABLE share_usage (share TEXT NOT NULL, day INTEGER NOT NULL, views INTEGER NOT NULL,
                          downloads INTEGER NOT NULL, uploads INTEGER NOT NULL, PRIMARY KEY (share, day));

CREATE TABLE webhooks (…);                   -- later (6.9)
```

`audit.db` holds today's `audit` table, plus a `user` column. In `index.db`, `changes` gains a `topic` column
(6.8), `entries` gains `taken_date` (the capture's own local date, `YYYY-MM-DD`) and `taken_known`, and three
tables are added: `day_counts (library, taken_date, kind, count, aspect_sum)`, kept current as entries change
(6.5); `library_usage (library, bytes, trash_bytes, files)`, kept current the same way (6.14); and an FTS5
table over names, paths, titles, captions and keywords (6.6).

### 5.3 Keeping references when the index is rebuilt

Entry IDs survive renames and moves within a library (same device and inode). They do not survive a move
between libraries (the indexer sees a delete and a create, since its move detection is per library), nor a
rebuilt index. A reference whose entry ID is gone, in `collection_items`, `annotations`, `entry_keywords`,
`favourites` or a share's target, becomes an **orphan**, and orphans are matched **as files appear**, not in a
pass at the end:

1. Every `created` entry is checked against the orphans: same size and name is a **candidate**, confirmed when
   the SHA-256 matches. A candidate whose file has no hash yet is **hashed next**, ahead of the background order,
   so references come back within seconds of their file being seen, not after a full hash of the library.
2. A file the server has never hashed while it was referenced (the orphan has no SHA-256) is confirmed by size
   and name alone, and only when exactly one candidate exists.
3. When the new entry already has its own references (someone rated it while the old ones were orphaned), they
   **merge**: memberships are united, and annotation fields take whichever was changed last (6.3).
4. An orphan with no match is kept and shown as **unavailable** (an album shows "3 photos are not on the server
   right now"). It is never dropped by the server on its own; Settings › Libraries lists them, with a button to
   forget them.

### 5.4 Annotations and sidecars

Annotations live in `state.db` only. Writing them to XMP sidecars is **cut from this proposal**:

- The write pipeline never replaces a file (api.md section 6: new contents are saved beside the old), so each
  rating change would make `DSC01234-1.xmp`, then `-2.xmp`.
- Reading sidecars back while writing them loops on the server's own writes, an XMP file has no per-field times
  to merge by, `DSC01234.xmp` is ambiguous for a RAW and JPEG pair, and Lightroom ignores sidecars for JPEG and
  HEIC.

It can come back as its own proposal, built on a narrow primitive the server lacks today: replacing a sidecar in
place, with `If-Match`, for sidecars only. lithmakase needs the same primitive to share edits (10.6).

**Importing** ratings and keywords from existing sidecars once, when a library is added, is a smaller and safe
step, and is listed for phase 6.

### 5.5 A library that goes away

Today the indexer deletes a library's entries when its root folder is empty at scan time, which is exactly what
an unmounted NAS share, NFS export or USB disk looks like at boot (`finalize` in `indexer.rs` deletes every entry
it did not find), and a missing root stops the server from starting. That is being fixed on its own, ahead of
this proposal, and the proposal depends on it:

- A library whose root is missing, unreadable, on a different device than at its last scan, or would lose more
  than half its entries in one pass is **offline**: nothing is deleted, the API answers `503
  storage-unavailable` for it, the UI and the bell say so, and it is checked again every minute.
- The server starts with such a library offline instead of refusing to start.
- Genuine deletions of a few files are applied as today.

## 6. API additions

All additive under `v1`: new endpoints, new optional fields, new query options. A client that ignores them sees
today's API.

### 6.1 Discovery

`GET /v1` gains:

```json
{
  "features": {"collections": true, "annotations": true, "shares": true, "timeline": true,
               "search": true, "admin": true, "albumFolders": false},
  "user": {"id": "usr_9", "name": "ana", "role": "member"},
  "key": {"name": "lith", "scopes": ["read", "write"], "...": "as today"}
}
```

`key.scope` stays exactly `"read"` or `"write"` (`write` when the key has `write`, else `read`): lith and
lithmakase both decide whether to offer writing with `scope == "write"`, so any new value there would make a
write key read-only to them. The new scopes are a separate `key.scopes` list. `albumFolders` says whether this
key sees albums as folders (6.4).

### 6.2 Collections

| | |
|---|---|
| `GET /v1/collections` | The tree the caller can see: sets, albums, smart albums, with cached counts, covers, `shared` |
| `POST /v1/collections` | `{kind, name, parent?, description?, rules?, sort?}` |
| `GET, PATCH, DELETE /v1/collections/{id}` | Read; change name, description, rules, sort, cover, landing, parent; delete (to the album trash) |
| `GET /v1/collections/{id}/items` | Entries in the collection's order, paged, each with `item: {position, caption, addedBy, addedAt}`; the same filters as `/v1/entries` |
| `POST /v1/collections/{id}/items` | `{ids, before?}`: add (idempotent), optionally before an item |
| `PATCH /v1/collections/{id}/items` | `{ids, before}`: reorder; `{id, caption}`: caption |
| `DELETE /v1/collections/{id}/items` | `{ids}`: remove (the files are untouched) |
| `GET /v1/entries/{id}/collections` | Which collections hold an entry |

A smart album's items are computed on read, **within what the caller may read** (7.2); adding to one is `409
smart-collection`, and changing its rules is for its owner only. Its count is cached and refreshed in the
background when the changes it depends on arrive, never computed while a listing waits.

### 6.3 Annotations

- `GET /v1/entries?…&include=annotations` (and on single entries) adds:

  ```json
  "annotations": {"rating": 4, "flag": 1, "label": "green", "keywords": [["Travel", "Portugal", "Lisbon"]],
                  "title": "…", "caption": "…", "favourite": true, "etag": "a1",
                  "times": {"rating": "2026-11-19T10:02:11Z", "label": "2026-11-18T21:40:00Z"}}
  ```
  `rating` is 0–5 with **0 for unrated**, and `flag` is `1` (pick), `-1` (reject) or `0`, exactly as in
  lithmakase's catalog (`NOT NULL DEFAULT 0`) and Lightroom, so there is one way to say "none". `label` is one of
  the five standard names, matched without regard to case (lithmakase writes `Green`), or any other text, kept as
  given. Keywords are paths given as **arrays of names**, the shape lithmakase's
  `add_keywords(ids, paths: &[Vec<String>])` takes, so a keyword may contain `/` or `|` without escaping.
  `times` says when each field last changed on the server.
- `PATCH /v1/entries/{id}/annotations` changes **only the fields it names**; fields are independent, so a rating
  from the UI and a label from lithmakase made at the same time both stay. The last change of a field to reach
  the server wins. `keywords` is `{"add": […], "remove": […]}` (which commute) or a whole list. `If-Match` is
  optional, for a client that wants to refuse to overwrite a field someone else changed since it read it.
- `POST /v1/annotations`: `{ids, set: {...}}` for a selection (up to 1000).
- **Who may annotate**: those who may **write** the file's library, or hold the `annotate` grant (keys) or role
  (members). Reading is not enough: ratings are shared by everyone who sees the photo, so changing them is a
  write. Favourites are per user and need only read access.
- `GET /v1/keywords`: the hierarchy with counts; `PATCH /v1/keywords/{id}`: rename or move one (every entry with
  it follows).
- New filters on `/v1/entries` and `/v1/collections/{id}/items`: `rating` (`4` or `>=4`), `flag`, `label`,
  `keyword` (includes children), `favourite`, `q` (the query language, 6.6).

### 6.4 Virtual folders

**Opt-in, per key.** Albums appear as folders only to keys with **Show albums as folders** on (`albumFolders` in
`GET /v1`). It is off by default, and stays off for lithmakase until it identifies server photos by entry (10.5),
because, as lithmakase works today:

- it offers **Delete on a single server photo** (`browse.rs` `photo_abilities` grants `trash` to any write key;
  `remote_photos.rs` sends `DELETE /v1/entries/{id}`), so "removing" a photo from an album shown as a folder would
  trash the original, taking it out of its folder and every other album;
- it keys a server photo by folder and cache file name, so the same photo through an album is a second catalog
  record, and two `IMG_0001.JPG` from different phones in one album can swap records when the second one arrives
  on a later page (10.2).

lith trashes only folders and keys its edits by content, so turning it on for a lith key is safe.

For keys that opt in, mounted collections and the virtual trees appear in the entry API as a library of their
own:

```json
{"id": "lib_collections", "name": "Albums", "root": "col_root", "readOnly": false, "virtual": true, "...": "…"}
```

- Sets, albums and smart albums are folder entries: `{"id": "col_7Hq", "kind": "folder", "virtual": true,
  "library": "lib_collections", "parent": "col_root", "name": "Lisbon 2026", "counts": {...}}`.
- `GET /v1/entries?parent=col_7Hq` lists the album's items: the **real** entries, unchanged (their own `library`,
  `parent` and `path`). With no `sort`, or `sort=position`, they come in the album's order; an explicit `sort`
  is honoured (both clients send `sort=name`). Clients that open, preview or download them need nothing new.
- The virtual trees are under it: `col_root` › `By date` › `2026` › `2026-10` › `2026-10-12`.
- Writes through the entry API, with the meanings an app expects of a folder:

  | Request on a virtual folder | Does |
  |---|---|
  | `PUT /v1/entries/col_7Hq/children/{name}` (and tus with that parent) | Stores the file in the album's landing folder (UI 1.9) and adds it |
  | `POST /v1/entries` with `parent: col_…`, `kind: folder` | A new album in that set |
  | `POST /v1/entries` with `parent: col_…`, `copyOf: ent_…` | Adds the entry to the album (no copy is made) |
  | `PATCH /v1/entries/col_7Hq` with `name` | Renames the album |
  | `DELETE /v1/entries/col_7Hq` | Album to the album trash |
  | `PATCH /v1/entries/col_7Hq` with `trashed: false` | Restores it: the Undo that lith's and lithmakase's "Move to trash" toast sends |
  | `GET /v1/entries?library=lib_collections&sha256=…&size=…` | Looks the hash up across every library the caller can read, so the clients' upload dedup finds the file and copies it in (= adds it) instead of uploading |
  | `DELETE /v1/entries/ent_…` | Trashes **the file**, as anywhere else. Removing from an album is `DELETE /v1/collections/{id}/items` |
  | A smart album or a virtual tree folder | Read-only: writes are `409 read-only-collection` with a `detail` that says why (both clients show `detail` as it is) |

  The last but one row is why the option is per key: a client that trashes single photos must know it is in an
  album. The UI never offers it from inside an album.
- A key limited to libraries sees only items from those libraries; `lib_collections` is listed when the key can
  see any collection.
- `lib_collections` is listed in `GET /v1/libraries` (still a bare array: lithmakase reads it as one) only for
  keys that opt in, with `readOnly: false` when the caller may make albums, so the client offers New folder at
  its root.

### 6.5 Timeline index

```
GET /v1/timeline?scope=library:lib_photos
```

```json
{"buckets": [{"day": "2026-10-12", "count": 87, "aspect": 1.41}, {"day": "2026-10-11", "count": 140, "aspect": 1.33}],
 "undated": 212, "unread": 40800}
```

One row per day with photos (a decade is under 4,000 rows), the count and the mean aspect ratio, so the UI lays
out the whole scroll height and the scrubber before loading any entry, then lists only the days on screen with
`takenOn=2026-10-12`.

**Which day.** A photo belongs to the day **on its own clock**: the local date in its capture time, whatever its
offset, the way a camera roll groups them. Today's `sort_taken` cannot give that: it is true UTC when EXIF has an
offset, the local time read as UTC when it has not, and the file's modification time when there is no capture
time at all (`indexer.rs`, `media/mod.rs`). So the media pass stores `taken_date` and `taken_known` beside it;
photos with no capture time are **undated** (their own group at the end), and photos whose facts are not read
yet are **unread** (a group that empties as the first index proceeds), rather than sitting on their copy date
and then jumping.

**How fast.** Counts come from `day_counts`, kept current as entries change, so a library-wide timeline reads a
few thousand rows, not a million. `folder:` (recursive) and `collection:` scopes are one grouped query on an
index over `(library, taken_date)` and a path range; `q:` scopes run under the search time limit (6.6).

### 6.6 Search

`GET /v1/search?q=…` returns entries; `GET /v1/search/suggest?q=…` returns completions (folders, albums, keywords,
cameras, dates) for the command palette. The query language is small and the same as a smart album's rules:

```
lisbon rating:>=4 kind:raw taken:2026-10 camera:"X-T5" keyword:Travel/Portugal in:"Best of 2025" -flag:reject
```

| Term | |
|---|---|
| bare words | Name and path contain (case-insensitive), title, caption, keywords |
| `kind:`, `ext:` | `raw`, `image`, `video`; `arw`, `heic` |
| `taken:` | `2026`, `2026-10`, `2026-10-12`, `2026-01..2026-03`, `last:30d`, `onthisday` |
| `rating:`, `flag:`, `label:`, `keyword:`, `fav:` | Annotations |
| `camera:`, `lens:`, `iso:`, `orientation:` | EXIF facts (section 9.6) |
| `in:`, `under:`, `lib:` | A collection, a folder (recursive), a library |
| `dup:`, `noalbum:`, `trashed:` | Has copies, in no album, in the trash |
| `-term` | Not |

Parsed on the server into the same rule tree as smart albums; one parser, tested once. Phase 4 ships `kind:`,
`taken:`, the annotation terms, `in:`, `under:`, `lib:` and bare words; the rest follow with the facts they need.

**At a million photos**:

- Bare words use an **FTS5** table (trigram tokenizer, for substrings in file names) over names, paths, titles,
  captions and keywords, kept current as entries and annotations change, never `LIKE` over the entries table.
- `dup:` reads a table of hashes with more than one file, kept current by the hashing pass.
- Every search and smart-album query runs on its **own reader pool** (so it cannot take the connections lith's
  listings need) under a **time limit** (a SQLite progress handler, 2 s by default): a query that runs out
  answers with what it has and says so.
- `suggest` searches names of folders, albums, keywords and cameras only, from small tables, and is debounced by
  the UI.

### 6.7 Shares

| | |
|---|---|
| `GET /v1/shares` | Shares the caller made or may manage |
| `POST /v1/shares` | `{target, members?: [{user, role}], link?: {expires, password, allow, maxPreview}}` → the share, and the link URL once |
| `PATCH, DELETE /v1/shares/{id}` | Change members, options; revoke |
| `GET /v1/shared` | Collections shared with the calling user |

Guest endpoints, which take the link token instead of a key (section 7.4):

| | |
|---|---|
| `GET /s/{token}` | The guest page (HTML with Open Graph tags) |
| `GET /v1/s/{token}` | The share: title, description, cover, counts, what is allowed, whether a password is needed |
| `POST /v1/s/{token}/unlock` | `{password}` → a cookie for this share |
| `GET /v1/s/{token}/items` | The items, paged, each with a share-scoped ID (`si_…`) and its URLs |
| `GET /v1/s/{token}/items/{si}/preview/{size}.jpg`, `…/content` | Its bytes, under the share's path, signed for the share; content only when originals are allowed |
| `GET /v1/s/{token}/zip` | The whole album as a zip, streamed, stored without compression (JPEG and RAW do not compress), with a name per file that never collides |
| `POST /v1/s/{token}/uploads` | Later (phase 6): tus creation for guest uploads, when allowed; `Upload-Metadata` carries the guest's name |

Guests never see an entry ID, so nothing a guest holds can be tried against `/v1/entries`.

### 6.8 Changes for the new data

One change log, as today, in `index.db`, with a `topic` column. `GET /v1/changes` returns `entries` changes only,
exactly as now; `topics=entries,collections,annotations` adds the others, each marked with its `topic`, in the
same sequence:

```json
{"seq": 918274, "topic": "annotations", "type": "updated", "object": {"entry": "ent_k82Pq", "rating": 4, "...": "…"}}
```

A client that did not ask sees gaps in `seq` where other topics were, which the API already allows (numbers only
increase). The log is a 30-day cache like the rest of `index.db`; losing it means clients list again, as today
(`410`).

**Fill-in changes.** Reading media facts and hashing emit an `updated` change per file, about three million for a
first index of a million photos, and today each is sent with its whole entry to every open stream. For the UI,
`coalesce=true` replaces fill-in changes with one `filled` event per folder at most every 5 s ("412 entries in
/2026/2026-10 gained facts"), and the UI re-reads what is on screen. Changes made by people and apps are always
sent one by one.

### 6.9 Webhooks (later)

POSTs to a URL on changes of chosen topics and libraries, signed with an HMAC header
(`Wirephoto-Signature: t=…,v1=…`), retried with back-off for a day, disabled after repeated failures (shown in
Settings). For home automation ("new photos from the doorbell camera"), backups and indexing elsewhere.

### 6.10 Admin

`/v1/admin/*` needs a session with the owner or admin role, or a key with `admin` (`admin:read` for the `GET`s),
except where a row says otherwise. They are part of the documented API, in their own section of api.md. Admin
reads (status, metrics) do not count as API activity, so they never hold background work back.

| | |
|---|---|
| `GET /v1/admin/status` | The status snapshot and live readings, as `wirephoto status --json` gives them |
| `GET /v1/admin/status/stream` | The same as SSE, every 2 s while connected |
| `GET /v1/admin/metrics` | Prometheus text format |
| `GET, POST /v1/admin/libraries` · `PATCH, DELETE /v1/admin/libraries/{id}` | Libraries (section 9.2) |
| `POST /v1/admin/libraries/{id}/rescan` · `/verify` · `/rebuild-previews` · `/pause` · `/resume` | Background work, `202` |
| `GET /v1/admin/libraries/{id}/storage` | Counts and bytes by kind, by year, largest folders |
| `GET /v1/admin/folders?path=` | Folders the container can see, for the library picker (section 8.4) |
| `GET, POST /v1/admin/keys` · `GET, PATCH, DELETE /v1/admin/keys/{id}` · `GET …/{id}/usage` (later `POST …/{id}/rotate`) | Keys; members manage their own at `/v1/keys` |
| `GET, POST /v1/admin/users` · `PATCH, DELETE /v1/admin/users/{id}` · `POST …/{id}/invite` · `GET, DELETE …/{id}/sessions` | Users |
| `GET, PATCH /v1/admin/settings` | Every setting with `value`, `source` (`default`, `ui`, `toml`), `applies` (`live`, `restart`, `file-only`) |
| `POST /v1/admin/restart` | Exits cleanly so the container's restart policy starts it again (section 8.3) |
| `GET /v1/admin/audit` | The audit trail, paged and filtered |
| `GET /v1/admin/jobs` · `DELETE /v1/admin/jobs/{id}` | Background work started from the UI, and cancelling it |
| `POST /v1/admin/trash/empty` | The owner's own session only, never a key, with `{library, count}` that must match (UI section 1.11) |
| `GET, POST /v1/admin/backups` · `GET …/{name}` | `state.db` backups |
| `GET, POST, PATCH, DELETE /v1/admin/webhooks…` | Webhooks (later) |
| `GET, PUT /v1/admin/tls` | The certificate's subject and expiry; upload a new one (reloaded without a restart) |

Account endpoints for the UI: `POST /auth/login`, `POST /auth/logout`, `GET /auth/me`, `POST /auth/passkey/…`,
`POST /auth/setup`, `POST /auth/invite/{token}`. They set and clear the session cookie and are not under `/v1`
because apps use keys, not sessions.

### 6.11 OpenAPI

`GET /v1/openapi.json`, generated from the server's types (`utoipa` derives on `wirephoto-api`), which the
README lists as not done. **Not a prerequisite**: the UI starts with hand-written TypeScript types for the
endpoints it uses, and switches to generated ones when the document exists (phase 4), at which point lithmakase
can check its types against it too.

### 6.12 Libraries: owners, visibility, personal libraries

Every library has an **owner** and a **visibility**:

| Visibility | Who sees it | Typical |
|---|---|---|
| **Shared with everyone** | Every account; members read, or read and write (`everyone_access`) | The family archive |
| **Shared with some people** | Its owner, and the people listed with read or write | A couple's shared folder |
| **Private** | Its owner only | A person's own photos |

- `GET /v1/libraries` lists the libraries the caller may read (still a bare array), each gaining `owner` (id and
  display name), `visibility`, `access` (`read` or `write`, for this caller) and `personal`. lith and lithmakase
  ignore what they do not know, and see exactly the libraries their key's owner may read, so a member's lith
  shows their private library beside the shared ones with no change.
- `GET, PUT /v1/libraries/{id}/access`: visibility and the people list, for the library's owner and for admins.
  Making a library more visible says how many photos and how many people that reaches before it applies.
- Libraries that existed before accounts belong to the server's owner and are **shared with everyone**, members
  reading only, so upgrading changes nothing for keys and gives new members read access to what is there.

**Personal libraries.** With `[users] personal_root` set (a folder the container can see, such as
`/photos/People` or Synology's `homes` share mounted at `/homes`), each person gets a library at
`<personal_root>/<name>`, **private**, owned by them, made the first time they upload or open it. It is where
their uploads go unless they choose otherwise, it counts against their quota (6.14), and they can share it, or a
folder in it, like any library. Only admins add other libraries (a member cannot choose a path on the server);
an admin can make any library private to a person, for example an existing `/photos/Ana` folder.

**When a person leaves.** Their personal library is handed to someone the admin picks, or detached (its files
stay on disk, untouched). Their albums and keys go to the owner (keys disabled), as before.

**Uploading from the browser** needs nothing new from the API: the UI uploads with tus or `PUT …/children`,
exactly as lith does, into any folder the person may write, or into an album (its landing folder, then added,
6.4 and UI 1.9). For "upload here" it asks `POST /v1/uploads/target` with `{"collection": …}` or
`{"folder": …}` or nothing, and gets the folder the files will land in (made if needed, such as
`Uploads/2026-11-19` in the person's personal library), so every client lands uploads in the same place.

### 6.13 Gallery operations and facts

What the gallery's management operations (UI 1.3) need, beyond 6.2 and 6.3:

| Operation | Call |
|---|---|
| Add a selection to one or more albums | `POST /v1/collections/{id}/items` per album, in one `/v1/batch` |
| Remove a selection from the album being viewed | `DELETE /v1/collections/{id}/items` |
| Make a new album from a selection | `POST /v1/collections` with `{kind: "album", name, items: [ids]}`: one call, so the album never exists empty |
| Upload into an album | `POST /v1/uploads/target` with `{collection}`, then tus; the item is added when the upload completes (5.1) |
| Set an album's cover from a photo | `PATCH /v1/collections/{id}` with `cover` |
| Move or copy a selection to a folder | `PATCH /v1/entries/{id}` (`parent`) or `POST /v1/entries` (`copyOf`), in `/v1/batch` |
| Rate, flag, label, add keywords to a selection | `POST /v1/annotations` |
| Which albums hold the selection | `POST /v1/collections/holding` with `{ids}`: per album, how many of the ids it holds, so the picker shows ticked, half-ticked and empty |

And two facts per photo, so the grid looks finished before a pixel arrives:

- `media.color`: the photo's average colour (`#7a8b99`), computed from the 640 px preview when it is made (no
  extra decode) and stored in the index. The grid paints each cell in its own colour, then the preview fades in.
- `albums`: with `include=albums`, how many albums the caller can see hold the photo, for the cell's badge.

### 6.14 Storage quotas

Two limits, either or both, each optional:

| Quota | Limits | Counts |
|---|---|---|
| **A person's** (`users.quota`) | How much one person may store, wherever it is | Everything in the libraries they own (their personal library, and any library made theirs), plus every file they put into a library someone else owns (uploads and copies, recorded in `stored_by`). Not their trash: members cannot empty it, so it must not hold them back |
| **A library's** (`libraries.quota`) | How big one library may grow through wirephoto | Every file in it, its trash included (trash still takes the disk until it is emptied), whoever put it there |

Sizes are each file's own size, as the listing reports it. A copy counts in full, even where the filesystem
shares its blocks; bytes that were already in the folder ("already there") count nothing again. Guest uploads
(phase 6) count against the share's own byte quota and against the person who owns the album.

**What is refused, and when.** A write that would take a person or a library over its quota is refused before
the first byte, with `507 quota-exceeded` and a `detail` that says whose quota, how much is used and how much the
write needs ("Ana: 982 GB of 1 TB used; these 48 photos need 1.2 GB"), which lith and lithmakase already show as
it is:

- **tus uploads** declare their length when created, so the check happens then, and the bytes of uploads still in
  progress are **reserved**, so twenty parallel uploads cannot each fit alone and overflow together.
- **`PUT` uploads** without a length are checked as the bytes arrive, and stopped (the partial file discarded) at
  the limit.
- **Copies** (`copyOf`, Copy to…, adding an upload into an album's landing folder) are checked like uploads.
  **Moves** within a library cost nothing; a move into another library is checked against that library's quota
  and its owner's.
- **Reading, renaming, moving within a library, trashing and restoring** are never refused, so a person over
  quota can always tidy up.

**Files that arrive another way** (Finder, Lightroom, a camera import into the folder) are counted too, but
cannot be stopped: a library or person can go over quota that way. Then wirephoto refuses its own writes until
usage is back under, and says so in the UI and the bell.

**Warnings.** At 90% of either quota the UI says so on the person's account, on the library, and before an upload
starts; the admin sees every person and library over 90% on the Overview.

**Free space.** Whatever the quotas, wirephoto refuses uploads and copies into a disk with less than `[uploads]
min_free` left (default 2% of the disk or 5 GB, whichever is less), so a NAS never fills to the last byte
through it.

**API.**

- `GET /v1/libraries` items gain `usage: {"bytes", "trashBytes", "files", "quota"}` (the quota omitted when
  there is none), and `/auth/me` gains the person's `usage: {"bytes", "quota"}`, with their bytes broken down by
  library.
- Admins set them with `PATCH /v1/admin/users/{id}` and `PATCH /v1/admin/libraries/{id}` (`quota`, in bytes, or
  `null`), and can set a default quota for new people (`[users] default_quota`).
- `GET /v1/admin/usage`: every person's and library's usage against its quota, for the Overview.

**Kept current, cheaply.** Library usage comes from `library_usage`, updated as entries change; a person's usage
is their libraries' totals plus a sum over `stored_by`, both cached and adjusted as files come and go, never
summed over the entries table while a request waits. `stored_by` rows follow their file through moves and an
index rebuild the way annotations do (5.3), and go when the file is purged from the trash.

## 7. Accounts, keys, sharing: the security model

### 7.1 Who is calling

One extractor replaces `Caller`, `MaybeCaller` and `ByteCaller` in `http/auth.rs`:

```rust
pub enum Principal {
    Key { key: KeyRow, owner: UserRow },   // Authorization: Bearer wp_…, or a key-signed URL
    User { user: UserRow, session: SessionRow },   // the wp_session cookie (same origin only)
    Share { share: ShareRow },             // a link token, its unlock cookie, or a share-signed URL
}
```

and every handler asks it one question: `principal.may(Action, &Target) -> Result<(), ApiError>`, where an
action is `Read`, `Write`, `Annotate`, `Share`, `Upload`, `Admin` and the target is a library, an entry (with its
library and the collections holding it), a collection, a share or the server. The permission rules live in one
module with a table-driven test of every principal × action × target.

**`/v1/batch`** resolves the principal once and hands it to every sub-request, instead of copying the
`Authorization` header as today (`batch.rs`), so a batch works with a session too. Headers a caller sets on a
sub-request may no longer include `Cookie`, `X-Wirephoto`, `Authorization`, `Origin` or `Host`; today any header
but the last three passes through, which would let a batch forge the CSRF header (7.3).

### 7.2 What each principal may do

"Libraries they may read" below is, for everyone, owner and admins included: libraries shared with everyone,
those shared with them, and their own (6.12).

| | Owner | Admin | Member | Key | Share link |
|---|---|---|---|---|---|
| Read entries | libraries they may read | libraries they may read | libraries they may read | its owner's, narrowed to its libraries or collections | the shared target only |
| Write files | libraries they may write | libraries they may write | libraries they may write | `write`, within its owner's | `upload` into the landing folder (phase 6) |
| Annotate | libraries they may write | libraries they may write | libraries they may write, or the annotate role | `annotate` | no |
| Manage a library (visibility, people, settings) | all | all | their own personal library's visibility and people | `admin` | no |
| Collections | all | all | own, and shared with a role | `write`, the owner's | no |
| Smart album rules | own | own | own | the owner's | no |
| Share | yes | yes | what they own or edit | `share` | no |
| Admin | yes | all but the owner | no | `admin` / `admin:read` | no |
| Empty the trash | own session only | no | no | never | no |

A key never does more than its owner may, checked on every request (so demoting a user narrows their keys at
once).

**Smart albums never widen access.** A smart album's rules are evaluated **within what the viewer may read**: the
same album shows the owner everything that matches and a member only the matches in their libraries. Through a
share it shows what the album's **owner** may read, intersected with the rules as the owner last saved them, and
an editor of a shared smart album may rename it but not change its rules. Without this, a member given edit
rights could point a shared smart album at a library they cannot see.

**Upload-only principals learn nothing.** An upload-only key or a guest whose upload matches a file already
there gets `200` with `{"stored": "existed"}`, not that file's entry and signed URLs, so uploads cannot be used
to probe what the server holds.

**Private means private from the other accounts, admins included.** Owner and admins see that a private library
exists, whose it is, its size, health and progress, and can detach it or hand it to someone else, but cannot list
or open its photos through the server, unless its owner shares it with them or shares an album from it. This is
privacy between the people who use the server; whoever administers the NAS can read its disks, and the UI says
so where a library is made private.

**No leaks between libraries.** Hash lookups (`sha256=`), `copyOf`, the duplicate check before an upload and
`GET /v1/duplicates` look only in libraries the caller may read. An upload whose bytes exist only in someone
else's private library is stored again, as an ordinary upload; the space that costs is the price of not telling
one person what another holds.

### 7.3 Sessions and the browser

- **Where the server is.** A NAS is reached by a LAN address, a Tailscale name and a public name at once, often
  through a reverse proxy, often over plain HTTP at home. So:
  - `[http] origins` lists the origins the UI is served at (default: `public_url` plus whatever origin the
    setup page was opened from); it is what "same origin" means below.
  - `[http] trusted_proxies` lists proxy addresses whose `X-Forwarded-For` and `X-Forwarded-Proto` are believed.
    Today the client address is the connection's (`http/mod.rs`), so behind a proxy every visitor is the proxy:
    rate limits and the audit trail need this.
- Cookie `wp_session`: 32 random bytes, `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure` whenever the request
  arrived over HTTPS (directly or per a trusted proxy). Over plain HTTP the cookie is not `Secure`, because
  browsers would drop it and sign-in would silently fail; the UI shows a lasting notice that sign-in is
  unencrypted on this connection. Stored hashed; 30 days sliding (`last_seen` written at most once a minute);
  12 hours for admin actions since the last password or passkey check (re-asked for: creating admin keys,
  users, emptying the trash).
- **CSRF**: a request with the cookie that changes anything must have an `Origin` in `[http] origins` and an
  `X-Wirephoto` header (which a cross-site form cannot send, and a batch can no longer forge, 7.1). Keys are
  unaffected.
- **CORS** keeps allowing only key origins; the cookie is never honoured on a cross-origin request.
- **Byte URLs** for a session are signed for the user (`sig=u.<user>.<mac>`, the MAC over
  `user:<id>:<epoch>:<entry>`) so they stay stable and cacheable as key URLs are, and **stop working** when the
  user's `epoch` is bumped: a new password, "sign out everywhere", or the account disabled. Key URLs keep
  today's MAC input exactly (`<key_id>:<entry>`, already distinct because key IDs start with `key_`), so every
  URL lith and lithmakase hold keeps working (11.1).
- **Headers** on the UI: a strict `Content-Security-Policy` (`default-src 'self'; img-src 'self' blob: data:;
  connect-src 'self'; frame-ancestors 'none'`), `X-Content-Type-Options: nosniff`, `Referrer-Policy:
  same-origin`. The API keeps sending `Cross-Origin-Resource-Policy: cross-origin` as today (on every response);
  the UI's own pages and the guest pages send `same-origin` instead.

### 7.4 Share links

- Token: 16 random bytes, base64url (22 characters), stored hashed. The URL is `/s/<token>`.
- Share bytes live under the share's own path (`/v1/s/{token}/items/{si}/…`, 6.7) and are signed with
  `sig=<mac(share:<id>:<epoch>:<si>)>`, valid only for items the share reaches, checked against the share's
  current membership on every request (an item removed from the album stops loading). A new password or a revoke
  bumps `epoch`: every URL handed out stops working.
- With a password: `POST /v1/s/{token}/unlock` sets a cookie scoped to the share for 7 days; without it,
  `GET /v1/s/{token}` says only that a password is needed (no title, cover or counts, and no Open Graph tags on
  the page).
- Previews up to `maxPreview` (default 2560); originals only with `originals`; zip only with `zip`.
- Guests see no paths, folder names, library names, user names or entry IDs; items carry IDs scoped to the share.
- Rate limits on unlock (per token and per address) and on zip (one at a time per share and address).
- Every guest view, download and upload counts in `share_usage`, and uploads are in the audit trail with the
  share and the typed name.

### 7.5 Keys

- Unchanged: 32 random bytes shown once, stored as SHA-256, origin binding, CORS from key origins.
- New: owner, scopes (`read`, `write`, `annotate`, `share`, `upload`, `admin:read`, `admin`), collection limits,
  an upload-only folder, expiry, **Show albums as folders**, disable without revoking, usage by day. Later:
  allowed networks, rotation with a grace period. A key limited to collections sees `lib_collections` and
  nothing else (it opts in by being made that way).
- `wirephoto keys create` keeps working (keys made there belong to the owner).

### 7.6 Abuse and failure

| Threat | Answer |
|---|---|
| Password guessing | argon2id (19 MiB, 2 passes); per-address back-off doubling from 1 s after 5 failures, by the real client address (`trusted_proxies`); per account only a soft delay of at most 5 s, never a lockout, so nobody can lock the owner out by guessing; passkeys later |
| One person, or one runaway sync, filling the NAS | Per-person and per-library quotas, checked before the first byte with in-progress uploads reserved; a free-space floor on every disk (6.14) |
| Guest uploads filling the disk or feeding the decoders (phase 6) | Off by default; per-share byte quota, a maximum file size, photo and video kinds only, one upload at a time per address |
| Setup hijack on a fresh server | The setup page needs the code printed in the log; it disappears once an owner exists |
| A stolen session | `HttpOnly`, short admin window, list and revoke sessions, sign out everywhere on a password change |
| A share link forwarded | Expiry, password, revoke, usage shown to the owner |
| Guests reaching other photos | Share-scoped IDs only; every share request checks membership; tests try every ID not in the share |
| A smart album widening access | Evaluated within the viewer's rights; rules owner-only (7.2) |
| A batch forging headers | The principal is passed in, never headers; `Cookie` and `X-Wirephoto` stripped (7.1) |
| Zip as a denial of service | Streamed (no temp files), one at a time per share and address, backpressure from the socket |
| Admin exposed to the internet | `[admin] listen = "127.0.0.1:8444"` or a LAN address serves admin and the UI's admin screens only there; `[admin] enabled = false` turns admin off |
| XSS through file names, captions, keywords | Rendered as text only (Svelte's default escaping; no `{@html}` with user data); CSP as a second line |

## 8. Configuration

### 8.1 Layers

1. **wirephoto.toml**, when a key is set there: wins, and shows as 🔒 in the UI with "set in wirephoto.toml:
   remove it there to manage it here". The file stays read-only in the container, as it should be.
2. **`settings` in `state.db`**: what was set in the UI.
3. **Defaults**.

So an existing deployment loses nothing and gains a UI that shows its settings; a new one can start with a
two-line TOML and do the rest in the UI. **Export as TOML** in Settings writes the effective configuration as a
file to download, for those who want it back in the file.

To know which values the file set, the loader keeps the parsed `toml::Value` beside the typed `Config`: today
serde's defaults fill in missing keys (`config.rs`), so a value equal to its default is indistinguishable from
one the file set.

Libraries follow the same rule: `[[library]]` entries in the TOML are listed with a lock, and libraries added in
the UI live in `state.db`.

### 8.2 Live or restart

| Live (applied at once) | Restart | File only (shown, never changed, in the UI) |
|---|---|---|
| Libraries (add, change, detach), trash days, watch and poll | Cache memory size (moka is built with it) | `data`: it holds `state.db` itself |
| Cache size on disk; pre-generation on or off | Decode workers, GPU on or off and device, HEIC route, ffmpeg path (the pool and probe are made at start) | `listen`: inside a container, the port is Docker's mapping; changed from the UI it cuts the UI off |
| Background yield; pause | Log to files on or off | TLS on or off: the wrong answer makes the server unreachable from the browser that set it |
| Logs: access log, days kept; audit days | | The admin listener |
| TLS certificate (reloaded in place: `RustlsConfig::reload_from_pem_file`) | | |
| Public URL, origins, trusted proxies; sharing, organising, users, keys; library visibility and people; `[users] personal_root`; quotas for people and libraries, the default quota, `[uploads] min_free` | | |

The file-only rows are the ones whose wrong value leaves no way back but editing `state.db` by hand; they are
also settable by environment variable.

### 8.3 Restart from the UI

`POST /v1/admin/restart` drains requests (up to 10 s), stops the workers and exits with status 0. Docker's
`restart: unless-stopped` starts it again; the UI shows "Restarting…" and reconnects. `[admin] restart = false`
(for a server not run under a restart policy) replaces the button with the instruction.

### 8.4 Choosing folders the container can see

The UI cannot mount a host folder; Docker does that. So the library picker lists what is mounted:

- It reads `/proc/self/mountinfo` and offers the bind mounts and volumes (not the image's own folders), each with
  its mount point, filesystem, read-only or not, and free space. The host path is not knowable from inside the
  container, so the owner names the library.
- Below a mount it browses folders only (names and counts, never files), limited to `[admin] browse_roots`
  (default: the mounts).
- When the wanted folder is not there, the picker says how to add it: a `docker-compose.yml` line to copy, with
  the Synology Container Manager steps linked.

## 9. Server changes

### 9.1 Modules

| Module | Change |
|---|---|
| `state` (new) | `state.db`: open, migrate, back up; the secret; settings; pending actions (5.1) |
| `principal` (new, from `http/auth.rs` and `auth.rs`) | Keys, users, sessions, shares; library owners, visibility and access; personal libraries; `Principal::may` and the set of libraries a caller may read, which every query is scoped by |
| `collections` (new) | Albums, smart albums, sets, items, ordering, cached counts, re-attaching (5.3) |
| `annotations` (new) | Annotations (per-field merge), keywords, favourites |
| `query` (new) | The search language and rule tree, compiled to SQL; FTS5; the time limit and its reader pool |
| `shares` (new) | Links, members, guest endpoints, zip |
| `http/admin` (new) | `/v1/admin` |
| `http/ui` (new) | Serves the embedded UI and the guest page with its Open Graph tags |
| `app` | One `Library` per ID for the life of the process (9.2); settings readable live; usage counters (9.9) |
| `indexer` | Per-library cancellation; offline libraries (5.5); `taken_date` and `day_counts`; hashing referenced files first; jobs |
| `http/entries` | Virtual folders (6.4), `include=annotations`, new filters, `takenOn` |
| `http/changes` | Topics and coalescing (6.8) |
| `http/batch` | Passes the principal, strips `Cookie` and `X-Wirephoto` (7.1) |
| `http` | `trusted_proxies`, `origins` (7.3); admin reads not counted as API activity |
| `status` | The snapshot in memory for `/v1/admin/status`, gathered once for all viewers, as well as saved for the command |
| `write` | Album landing folders; upload-only keys and their answers (7.2) |

### 9.2 Libraries added and removed while running

Today `App.libraries` is a `Vec<Arc<Library>>` made once in `lib.rs` and read in about 50 places across ten
files, and `Library.lock` is what keeps API writes and the indexer from working in the same folders at once
(`app.rs`). Swapping in new `Library` objects would give a re-attached library a second lock while requests
still hold the old one. So:

- **One `Library` object per ID for the life of the process.** The registry only ever adds; `app.library(id)`
  returns an owned `Arc`. A library carries a state (`online`, `offline`, `paused`, `detached`) and a
  `CancellationToken` that its watcher, scan and background passes select on, renewed when it comes back.
- **Add**: validate (UI section 1.12.1), open `LibFs`, register, `begin_watch`, scan: what `start` does for each
  library today.
- **Change**: name, trash days and poll interval apply in place (`cfg` behind a lock); read-only and watch mode
  restart that library's watcher; the path cannot change (it is a new library).
- **Detach**: set `detached`, cancel its tasks, and wait for in-flight writes to drain (they hold its lock), then
  answer `404` for it. Its entries stay in the index for 30 days, so re-attaching the same path reuses the same
  object and is instant; then they are dropped and the preview sweep frees their previews. Its collection items
  show as unavailable.
- **Offline**: section 5.5.

### 9.3 Jobs

Rescan, rebuild previews, empty the trash and backups (later also verify and re-read facts) are **jobs**: started by
a request that returns `202` with the job, run by the background system at its usual low priority (yielding to
the API), listed with progress in the status and `/v1/admin/jobs`, cancellable, recorded in the audit trail.
They are not long-running requests, so design.md's rule holds.

### 9.4 Serving the UI

- The built UI (`ui/dist`) is embedded with `rust-embed` behind a `ui` feature, on by default; files are served
  with their hashed names as immutable, `index.html` as no-cache, gzip and brotli pre-compressed at build time.
- `/` and every path not under `/v1`, `/auth`, `/s`, `/healthz` serve `index.html` (client-side routes).
- Docker: a `node:22` stage builds the UI before the Rust stage; Node is not in the final image.

### 9.5 Zip

Streamed with a small zip writer (stored, no compression, ZIP64 for large albums, CRC computed as the bytes go
out), reading originals in album order with the read-ahead the content endpoint uses. No temp files; the size is
known in advance (stored entries), so `Content-Length` is sent and browsers show progress.

### 9.6 More facts from each photo (later)

The media pass reads, in the same EXIF walk it does today (`media/tiff.rs`): make, model, lens model, focal
length, aperture, exposure time, ISO, and GPS latitude and longitude, stored as new `entries` columns. Opt-in
per kind in Settings › Organising (GPS separately, off by default). Existing libraries get a one-off **re-read
facts** job, which reads only the EXIF block (a few KB per file), not the image.

These are for filtering, the camera tree and the info panel. A map view is possible from GPS, but needs map
tiles from somewhere: listed as a later idea, not proposed.

### 9.7 Verify (later)

The `wirephoto verify` of design.md's Later list, as a job: re-hash every file and compare with the stored hash
where the file's size and modification time are unchanged (a mismatch with an unchanged mtime is corruption; a
changed mtime is an edit). Results on the library's Health tab. At idle priority it takes as long as the first
hash (about 40 hours for 30 TB); it can be scheduled monthly.

### 9.8 Backing up `state.db`

Nightly `VACUUM INTO /data/backups/state-<date>.db` (keep 14 by default), and before every schema migration.
`state.db` stays small because the audit trail lives in `audit.db` and usage counters are per day. Downloadable
from Settings › Backup. Restoring is a command (`wirephoto state restore <file>`), on purpose: it replaces
accounts and keys.

### 9.9 Nothing written per request

A grid load is hundreds of requests a second. Key and share usage, `last_used` and session `last_seen` are
counted in memory and written once a minute, as `Keys::touch` already throttles `last_used` today (`auth.rs`).
The audit trail records what it records today (changes, refused requests, key changes), into `audit.db`.

## 10. The clients

### The web UI

Specified in [proposal-ui.md](proposal-ui.md): screens, visual design and frontend architecture. It is a client
like the others: it uses the API of section 6 and nothing private; the admin and account endpoints (6.10) are
the only ones apps do not need. Signed-in people use a session cookie (7.3) where apps use keys.

### lith and lithmakase

Both clients were read for this section: lith's `src/services/wirephoto.js` and `src/panels/photo-library/`,
and lithmakase's `crates/rawmakase-locations/src/wirephoto/`, `crates/rawmakase-catalog` and `src/app/locations/`.

### 10.1 What they rely on today

| They rely on | lith | lithmakase | So the proposal |
|---|---|---|---|
| `GET /v1` `name == "wirephoto"` and `key` present | probe | probe | Unchanged |
| `key.scope == "write"`, exact string, to offer writing | yes | yes | `scope` keeps its two values; new scopes go in `scopes` (6.1) |
| `GET /v1/libraries` is a bare JSON array | — | deserialised as `Vec<Library>` | Stays an array; `lib_collections` is one more element |
| Unknown fields ignored | yes | yes (`#[serde(default)]`, no `deny_unknown_fields`, `kind` is a `String`) | New fields are safe; still no new `kind` values |
| Entry IDs opaque | yes | yes | `col_…` IDs are fine |
| Folders by `parent=…&kind=folder`, photos by `parent=…&kind=image,raw&sort=name` | yes | yes | Both work on virtual folders (6.4); `sort=name` is honoured |
| Hash lookup in `/v1/batch`, `copyOf` when the file is elsewhere, `PUT …/children` or tus otherwise | yes | yes | On a virtual folder these mean "add to the album" and "upload into its landing folder" (6.4) |
| Trash: folders | yes | yes | On a virtual folder: the album to the album trash |
| Trash: a single photo (`DELETE /v1/entries/{id}`) | no | **yes**, Delete in a remote grid | Why albums as folders are opt-in per key, and off for lithmakase for now (6.4) |
| Undo of a trash is `PATCH {trashed: false}` | yes | yes | Works for albums too |
| Preview sizes 320, 640, 2560 (`cached=only`) | yes | hard-coded | Ladder unchanged |
| `/v1/changes`, `/v1/previews` | not used | not used | Opt-in topics change nothing for them |

So with no change to either, nothing changes for them. With **Show albums as folders** turned on for a lith key,
after phase 4: lith's server tree shows **Albums** next to the libraries; each album and set is a folder; its
photos open, edit and export as usual; dropping files on an album uploads them into it; New folder inside
Albums makes an album; renaming and trashing an album work, with Undo. lithmakase gets the same once it
identifies server photos by entry (10.5).

### 10.2 What each would need to know about

**lithmakase identifies a server photo by its folder and its cache file name**, not by the file's entry ID
(`Catalog::add_remote_photo`, `ingest.rs:271-334`; the lookup is root, folder entry ID and cache file name; the
cache path is built from the folder's name and ID). The consequence for albums: the same file seen through an
album and through its real folder is **two catalog records** with separate ratings, flags, labels, edits and
cached downloads; a file moved on the server to another folder loses its record too.

It is worse inside an album, where files from many folders meet. lithmakase gives two photos of the same name a
distinct cache name only when both are in the listing it has loaded (`grid.rs`), so when two `IMG_0001.JPG` from
different phones are in one album and the second arrives on a later page, or is added later, the first one's
cache name changes, and its catalog record (rating, edit) detaches or attaches to the other photo. The virtual
trees would multiply records and downloads into its cache.

This is lithmakase's to fix (10.5), not wirephoto's: the server cannot hide which folder a listing came from
without lying about `parent`. Until it is fixed, lithmakase keys do not see albums as folders (6.4); lithmakase
still reads and writes annotations and collections through their own endpoints.

lith keys its per-photo edits by the **content** (`c1:`, the SHA-256 of `"c1:<size>:"` + the first 64 KiB + the
last 64 KiB) and lists the locations (`wirephoto:<origin>/<entry>`) it was opened from, so in lith the same
photo through an album and through its folder is already one edit record.

### 10.3 Connecting an app: the connection link

Today both apps take the address and the key in two fields; neither has a connection string or a URL scheme.
Proposed, one format for both and for the QR code on the key page:

```
https://nas.example.com:8443/connect#key=wp_k3JxQ0r7…&name=NAS&fp=sha256:9f2c…
```

- It is an ordinary URL to the server, so opening it in a browser shows a wirephoto page that says what it is
  ("This link connects an app to this server. Paste it into lith or lithmakase.") and never sends the key: the
  key is in the **fragment**, which browsers do not send and servers do not log.
- `fp` is the SHA-256 of the server's certificate, for a self-signed one: lithmakase (native) can pin it; lith
  (a browser) cannot and ignores it.
- The apps' dialogs accept it pasted into the Address field and fill in the key and name.
- For lith, the UI's "Connect lith" button can also open lith with the link (lith reads it from its own URL's
  fragment, then removes it), so connecting is one click.

### 10.4 Changes proposed in lith

All optional; each is used when `GET /v1` advertises the feature.

| Change | Gain | Size |
|---|---|---|
| Paste a connection link into the server dialog | Connect in one step | small |
| Show `virtual: true` folders with an album icon, under a "Albums" root | Albums look like albums | small |
| The gallery uses `/v1/timeline` instead of reading up to 20 pages | A big folder or album lays out at once | medium |
| Follow `/v1/changes` while a server folder is shown | Uploads from the phone appear in the strip | medium |
| Optionally show and set ratings in the gallery | Culling in lith, shared with everything else | medium |

### 10.5 Changes proposed in lithmakase

| Change | Gain | Size |
|---|---|---|
| **Key remote photos by server and file entry ID** (with the SHA-256 kept), instead of folder ID and cache file name, and name the cached file by entry ID; migrate existing remote records by looking their folder and name up once. This is the decision recorded in `NOTES.md` and not built (`original_path` as `wirephoto:<address>/<entry>` plus a content key). **It is the condition for turning on albums as folders for lithmakase** | One record per photo however it is reached; moves on the server keep the record; same-named photos never swap | medium |
| **Annotations sync** for remote photos: list with `include=annotations`; send each changed field with `PATCH …/annotations` (fields merge on the server, so a label set here and a rating set in the web UI both stay); while connected, follow `/v1/changes?topics=annotations`; offline changes queue as they do today ("a rating, flag or label is kept in the catalog without downloading anything") and are sent field by field when back | Ratings and keywords agree between lithmakase, lith, the web UI and every computer | medium |
| **Publish a collection**: for a Lightroom collection in the catalog whose photos are on the server, make a wirephoto album of them, matching by full SHA-256 (`photo_checksums.full_hash`) | Years of Lightroom collections become albums the family can see | medium |
| Collections from the server in the sidebar, under the server's location, and the Albums root's icon | Albums look like albums | small |
| Paste a connection link into the Add Location dialog; pin `fp` for a self-signed certificate | Connect in one step, safely | small |
| Translate Lightroom smart-collection rules to wirephoto's query language, for the subset that maps | Imported smart collections work, on the server | later |

### 10.6 Edits that follow the photo (decision 9)

lithmakase keeps edits per computer, and its notes record what sharing them would need: "the wirephoto server to
replace a sidecar in place and to report a revision (it only creates files today)" (`PARITY.md`, `NOTES.md`).
lith keeps them per browser. If that is wanted later, the smallest thing that does it, without the server
reading any of it:

- `PUT /v1/entries/{id}/appdata/{app}` with `If-Match` (an opaque document of up to 1 MB, kept in `state.db`, a
  revision as its `etag`), `GET` to read it, `include=appdata` to list which apps have data for an entry.
- Keyed by the entry, with the SHA-256 kept so it re-attaches like annotations (5.3).
- The UI shows only that it exists ("Edited in lithmakase"), never what it is.

This is listed as decision 9: it moves the line on "apps own their data", in a way that keeps the server ignorant
of what the data says.

### 10.7 One look across the three

lithmakase already re-implements lith's UI from `docs/lithmakase/reference/lith-ui-spec.md`, which has drifted
from lith's source in places (the filmstrip's cells and height, the bottom bar's Edited pill, the rail's
padding). wirephoto's `ui/tokens.json` (UI 2.2) can be the machine-readable copy of lith's tokens that the spec
points at, and that a lithmakase build step can check its egui constants against, so the three stay one
family.

## 11. Migration and compatibility

### 11.1 Upgrading a running server

On the first start of the new version:

1. `state.db` is created. The secret, keys and the pause flag are copied from `index.db`'s `meta` and `keys`,
   and the audit trail moves to `audit.db`.
2. Every existing library is recorded as owned by the server's owner and **shared with everyone**, members
   reading only (6.12).
3. An **owner** is not created automatically. Keys made before belong to a placeholder owner with every right,
   so they keep working exactly as before until the setup is done; the setup link is printed in the log on every
   start until it is.
4. Everything in the TOML keeps its value and shows locked.
5. Existing key IDs, the secret and the key URL signature (`<key_id>:<entry>`) are unchanged, so every signed URL
   lith and lithmakase hold keeps working.

**Downgrading.** For one release, `index.db`'s `keys` table is kept as a mirror: a key revoked in the new version
is also deleted there, so a downgrade cannot bring it back; keys made after the upgrade do not exist in the old
version, and the release notes say so. The new config sections (`[admin]`, `[http]`, `[ui]`) are optional and
absent from a config written for the old version; a config that uses them must lose them before a downgrade,
because the old loader rejects unknown sections (`deny_unknown_fields`). Albums, annotations and accounts stay
in `state.db`, ignored by the old version and there again on the next upgrade.

### 11.2 What stays exactly as it is

- Every endpoint, field and behaviour in api.md v1.
- `wirephoto keys`, `status`, `audit`, `pause`, `resume`, `cache`; `status --json` gains fields only.
- A server with `[admin] enabled = false` and `[ui] enabled = false` behaves as today, plus the new public
  endpoints, which do nothing until someone makes a collection.

### 11.3 Versioning

All of it stays `v1` under the compatibility rule of api.md (new fields, endpoints and enum values are added
without changing `v1`), with cautions found while checking the clients (section 10): new **enum values** in
existing fields are avoided where a client may reject or misread them, which is why `key.scope` keeps its two
values, virtual folders are `kind: folder` with a separate `virtual: true` rather than a new kind, and the new
change topics are opt-in; and anything that changes what an existing client **sees** (albums as folders) is
opt-in per key.

## 12. Testing

| Layer | What |
|---|---|
| Server, end to end | `tests/api.rs` gains files per area (`collections.rs`, `annotations.rs`, `shares.rs`, `admin.rs`, `auth.rs`), using its `setup_with` and image helpers |
| Permissions | One table-driven test: every principal kind × every endpoint × allowed or not, generated from the router, so a new endpoint without a rule fails the build's tests |
| Shares | For a share of three photos in a library of fifty, every other ID through every guest endpoint is a `404`; a revoked or re-passworded share's URLs all fail; a password share shows nothing before unlock |
| Smart albums | A member, and a member who edits a shared smart album, never see an entry outside their libraries |
| Private libraries | For two members with a private library each, generated from the router: no endpoint (listings, timeline, search, suggest, smart albums, duplicates, hash lookups, `copyOf`, upload dedup, changes, counts, admin reads) reveals one's photos, names or existence of a photo to the other, or to an admin; an upload whose bytes exist only in the other's library is stored, not reported as "already there" |
| Uploads | Upload targets for a folder, an album and "nowhere in particular" land where `POST /v1/uploads/target` said |
| Quotas | A person's and a library's quota each refuse an upload, a copy and a move into the library before the first byte, with the numbers in `detail`; parallel uploads that fit alone but not together are refused, not overflowed; trash counts for the library, not the person; files added on disk push usage over and block only wirephoto's writes; reading, renaming, trashing and restoring always work over quota |
| Re-attaching | Delete `index.db`, restart, rescan: every album item, annotation and favourite comes back; a file moved between libraries keeps its references; a file rated while orphaned merges |
| Offline libraries | An empty mountpoint at start, a missing path at start, a share unmounted while running: no entry is deleted, nothing in `state.db` is orphaned, the server starts |
| Writes across databases | A crash between the steps of an album upload, "Keep this one" and detach: finished at the next start |
| Migration | An `index.db` made by the current release: keys, secret and signed URLs keep working after the upgrade; after a downgrade, a key revoked in between stays revoked |
| Dynamic libraries | Add, change, detach and re-attach while uploads and the changes stream run; no two writers in one folder |
| Batch and CSRF | A batch with a session works; `Cookie` and `X-Wirephoto` in sub-request headers are dropped |
| Proxies and plain HTTP | Behind a trusted proxy, rate limits are per real client; on plain HTTP the session cookie is kept and sign-in works |
| Annotations | A rating and a label sent at once from two clients both stay; a read-only member cannot annotate |
| Scale | A generated library of a million entries: the timeline index, a smart-album count and a search each answer within their limits while lith's listings keep their usual speed; a first index does not flood an open UI |
| Query language | Parser and compiled SQL, with a corpus of queries and expected results |
| UI units | Layout (justified rows against lith's for the same input), the timeline estimates, the router, the stores |
| UI end to end | Playwright against `wirephoto serve` with a generated library: setup, add a library, browse, rate, make an album, share it, open the link in a second context, upload, create and revoke a key |
| Screenshots | Every screen in dark (and light, if kept) at desktop and phone width; differences reviewed, not auto-accepted |
| Accessibility | axe on every screen, no serious violations |
| Performance | A 100,000-photo generated library: first timeline paint under 300 ms warm, scrubbing to any year under 500 ms, 60 fps scroll on a mid laptop; measured in CI on each change to the grid |

## 13. Phases

Each phase is usable on its own and ends with its tests and docs. The order puts the hard, risky part (the photo
views at a million photos) early; builds the access model (owners, visibility, private libraries) into the
server from the first phase, so that adding people later is turning it on, not retrofitting it; and brings
people before albums, because albums belong to people.

| Phase | Delivers | Done when |
|---|---|---|
| **Before: offline libraries** (done on its own branch) | A missing, unreadable or unmounted library is offline, never emptied; the server starts with it offline (5.5) | An empty mountpoint at start deletes nothing |
| **1. Accounts and the server at a glance** | `state.db` and the migration (secret, keys, `audit.db`), with **library owners and visibility** in the schema and in `Principal` from the start; setup, sign-in, the owner's session; `trusted_proxies` and `origins`; the batch fix; the UI embedded with tokens and the shell; **Overview**, **Keys** (presets, connection link, revoke, usage), **Libraries** as configured (read-only), **Activity** | An upgraded server behaves exactly as before, signed URLs intact; the owner sees what the server is doing, makes and revokes keys and reads the audit trail in the UI |
| **2. Look at photos, and upload** | `taken_date`, `day_counts`, `media.color` and the timeline index; the timeline, folders and viewer; **uploads from the browser** (drop anywhere, upload targets, the transfers drawer); the coalesced changes stream; Trash; ⌘K for navigation | A 400,000-photo library browses smoothly on a NAS over the LAN, during its first index too; the owner drops a folder of photos on the timeline and watches them appear |
| **3. People and their libraries** | Members, admins, roles and invites; library visibility (everyone, some people, private) and access; **personal libraries** under `personal_root`; **storage quotas** per person and per library, and the free-space floor; uploads landing in each person's own library; private-through-every-door (invariant 6) with its tests; libraries added, changed and detached live | Two family members each upload into a private library and see their own photos plus the shared archive, and nothing of each other's, through the UI, lith and every endpoint |
| **4. Organise** | Annotations (per field) and favourites; albums and sets with **every gallery operation** (6.13, UI 1.3): add a selection to albums, remove from the album, new album from a selection, upload into an album, covers; smart albums (viewer-bounded, owner-only rules) with the phase-4 query terms and FTS5; the By date tree; **albums as folders, opt-in per key** (for lith keys); Duplicates; OpenAPI | Albums are made and filled from the gallery without leaving it; a lith key with the option on browses albums as folders; any client reads ratings with `include=annotations` |
| **5. Share and manage** | Shares with people; links, the guest page and zip (no guest uploads); settings with their sources and the restart button; certificate upload; the folder picker | A family member shares an album by link that opens on a phone, with a password and expiry; the owner changes settings without touching a file |
| **6. Join up, and later** | The changes in lith and lithmakase (section 10), after which lithmakase keys can see albums as folders; guest uploads with quotas; a one-time import of ratings and keywords from existing sidecars; EXIF facts with the camera and keyword trees; verify; webhooks; inbox rules; passkeys; key rotation and allowed networks; the installable app and share target; app data (decision 9) | Each item on its own; none is needed by phases 1–5 |

## 14. Risks

| Risk | Mitigation |
|---|---|
| It stops being small | The core stays as it is; everything new is a layer that is idle until used, and `ui` is a feature. The binary grows by the UI's ~1–2 MB. One container, one data folder, still |
| A web UI and accounts widen what can be attacked | Section 9; admin can be bound to the LAN or off; the permission table is tested exhaustively |
| `state.db` is data that can be lost | Nightly backups, before migrations, downloadable; references re-attach after a lost index (5.3) |
| A library emptied by an unmounted share | Offline, never emptied (5.5), fixed before anything else |
| Albums referencing files that vanish | Shown as unavailable, re-attached as soon as the file is seen, never dropped by the server on its own |
| An existing client misreading the new data | Nothing new is shown to an existing key unless it opts in (6.4); `key.scope`, the libraries array and the key URL signature are unchanged |
| Annotations disagreeing between clients | Fields merge on the server; the last change of each field wins (6.3) |
| Slow queries starving the apps at a million photos | Day counts, FTS5, cached album counts, a separate reader pool and a time limit for search; coalesced fill-in changes |
| Scope creep: faces, maps, near-duplicates, edits on the server, sidecar write-through | Out of scope or phase 6; each larger one needs its own proposal |
| The timeline on a library still being indexed | Photos not read yet sit in their own group, which empties as facts are read; undated ones at the end |

## 15. Decisions to make

| # | Question | Proposed |
|---|---|---|
| 1 | UI framework | Svelte 5 + TypeScript + Vite |
| 2 | Accounts | Owner, admins and members with roles, and share links; passkeys later; OIDC later |
| 2a | Can admins browse a member's private library? | **No**: they see that it exists, its size and health, and can detach or hand it over, but not its photos, unless shared (7.2). The UI says that whoever runs the NAS can still read its disks |
| 2b | Where personal libraries live | One folder set by the admin (`[users] personal_root`), a subfolder per person, made on first upload; any existing folder can also be made someone's private library |
| 2c | Duplicate checks across people | Only within what the uploader may read; the same photo in two private libraries is stored twice (7.2) |
| 2d | What a person's quota counts | Their own libraries and what they put into others' (uploads and copies), not their trash; a library's quota counts everything in it, trash included (6.14) |
| 3 | Annotations on the server | Yes, in `state.db` only; no sidecar write-through (5.4) |
| 4 | Ratings, flags and labels: shared by everyone, or each person's own | **Shared**, like a catalog the household keeps together; favourites are each person's own. Per-person ratings would double the model and confuse lithmakase's one-catalog view |
| 5 | Albums shown as folders to existing apps | Opt-in per key, off by default; on for lith keys when wanted; for lithmakase only after its identity change (6.4, 10.5) |
| 6 | Import rules for an inbox | Phase 5, opt-in per folder |
| 7 | EXIF facts (camera, lens, exposure; GPS separately) | Phase 5, opt-in; no map |
| 8 | One port for API and UI, admin optionally on a LAN listener | Yes |
| 9 | Apps storing their own data per photo (lith's and lithmakase's edits, so they follow the photo) | Not now; section 10.6 is the smallest version, ready when wanted |
| 10 | Emptying the trash from the UI | The owner's own session, typed confirmation, can be turned off |
| 11 | A light theme | Dark only at first, as lith; the tokens allow a light one later |
| 12 | Proposing the changes in section 10 to lith and lithmakase | Yes, in phase 6; phases 1–5 need none of them |

## 16. Appendix: endpoint index

New endpoints only; api.md section 10 has the rest.

| Method | Path | |
|---|---|---|
| GET | `/v1/openapi.json` | The API document |
| GET | `/v1/timeline` | Days with counts, for layout |
| GET | `/v1/search`, `/v1/search/suggest` | Search and completions |
| GET, POST | `/v1/collections` | Collections |
| GET, PATCH, DELETE | `/v1/collections/{id}` | One collection |
| GET, POST, PATCH, DELETE | `/v1/collections/{id}/items` | Its items |
| GET | `/v1/entries/{id}/collections` | Collections holding an entry |
| POST | `/v1/collections/holding` | For a selection, how many of it each album holds |
| GET, PUT | `/v1/libraries/{id}/access` | A library's visibility and people |
| POST | `/v1/uploads/target` | The folder an upload into a folder, an album or "here" lands in |
| GET | `/v1/admin/usage` | Every person's and library's usage against its quota |
| PATCH | `/v1/entries/{id}/annotations` | Annotate one |
| POST | `/v1/annotations` | Annotate many |
| GET, PATCH | `/v1/keywords`, `/v1/keywords/{id}` | Keywords |
| GET | `/v1/duplicates` | Groups of copies across libraries, largest first |
| GET, POST | `/v1/shares` | Shares |
| PATCH, DELETE | `/v1/shares/{id}` | One share |
| GET | `/v1/shared` | Shared with me |
| GET, POST, PATCH, DELETE | `/v1/keys`, `/v1/keys/{id}` | The caller's own keys |
| GET | `/s/{token}` | Guest page |
| GET | `/connect` | What a connection link is, when opened in a browser (10.3) |
| GET, POST | `/v1/s/{token}`, `/unlock`, `/items`, `/items/{si}/preview/{size}.jpg`, `/items/{si}/content`, `/zip`, `/uploads` (phase 5) | Guest API |
| POST, GET | `/auth/login`, `/logout`, `/me`, `/setup`, `/invite/{token}`, `/passkey/…` | Accounts |
| * | `/v1/admin/…` | Section 6.10 |
