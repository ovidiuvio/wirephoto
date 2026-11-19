# wirephoto 2 — the web UI

The screens, visual design and frontend of wirephoto's web UI. The server it runs on (accounts, albums, ratings,
sharing, the API, security, configuration, phases and decisions) is in [proposal.md](proposal.md); references
written "proposal 6.4" point to its sections.

Status: **proposal, revision 2**, part of [proposal.md](proposal.md). Its phases are the proposal's (proposal 13):
the UI grows with the server, screen by screen.

## Contents

1. [Screens](#1-screens)
2. [Visual design](#2-visual-design)
3. [Frontend architecture](#3-frontend-architecture)

## 1. Screens

A single-page app at `/`, the guest pages at `/s/<token>`. The shell is lith's: a 44 px toolbar, a 48 px icon
rail on the left with a 360 px panel beside it where a screen needs one, the content in the middle, an optional
360 px right panel for details, and lith's 44 px bottom bar. Where wirephoto departs from lith, it is because
lith is an editor with a library and wirephoto is a library with no editor: the photo grid is the canvas, and
the toolbar carries search instead of export.

```
┌───────────────────────────────────────────────────────────────────────────────────────┐
│ ◐  wirephoto      ⌕ Search photos, albums, settings…  ⌘K           ⇪ 3   ◔ 12%   (O) │ toolbar 44
├────┬──────────────────────┬───────────────────────────────────────────────┬───────────┤
│ ▣  │ LIBRARY              │  Saturday, 12 October 2026        87 photos ✓ │ INFO      │
│ ◫  │  ▸ Photos     412 k  │ ┌────────┐┌──────┐┌────────────┐┌─────┐      ▕│ DSC01234  │
│ ♡  │  ▸ Phone      38 k   │ │        ││      ││            ││     │      ▕│ 6000×4000 │
│ ⤴  │ ALBUMS               │ └────────┘└──────┘└────────────┘└─────┘   2026│ ★★★★☆     │
│ ⧉  │  Lisbon 2026   312   │ ┌──────┐┌──────────┐┌──────┐┌───────┐       ▕│ ● green   │
│ 🗑  │  Best of 2025   48   │ │      ││          ││      ││       │    Oct▕│ #lisbon   │
│    │ SMART                │ └──────┘└──────────┘└──────┘└───────┘       ▕│ Albums: 2 │
│ ⚙  │  ★4+ this year 1.2 k │  Friday, 11 October 2026          140 photos  │ Copies: 1 │
│ ◔  │ BY DATE · BY CAMERA  │ ┌───────────┐┌─────┐┌──────────┐┌────┐     Sep▕│           │
├────┴──────────────────────┴───────────────────────────────────────────────┴───────────┤
│ Photos · 412,118 · indexing 96% · previews 88% · GPU Quick Sync  ━━○━━  Live ●         │ bottom 44
└───────────────────────────────────────────────────────────────────────────────────────┘
```

The rail, top to bottom:

| Icon | Screen | Panel beside it |
|---|---|---|
| Photos | 1.3 Timeline | **My library** (the person's private libraries) and **Shared** (libraries shared with them, each with its owner), their folder trees, albums, smart albums, virtual trees |
| Albums | 1.5 Albums | Sets and albums, sorted |
| Favourites | Timeline filtered to the user's favourites | — |
| Shared | 1.7 Sharing | Shared with me, shared by me, links |
| Tools | 1.10 Duplicates, 1.11 Trash, 1.9 Uploads, 1.14 Inbox | — |
| *(bottom)* Settings | 1.12 Settings, Libraries, Keys, Users | Section list |
| *(bottom)* Overview | 1.13 Server overview | — |

Members see Photos, Albums, Favourites, Shared and their own keys; admin screens are hidden, not greyed.

### 1.1 First run and sign-in

- **Setup** (`/setup?code=…`): only while no owner exists, only with the code from the log (it changes on every
  start until used). Four steps in one card: Account · Folders · Decoding · Access. Each step can be skipped and
  done later in Settings.
  - *Folders* shows the folders mounted in the container (proposal section 8.4), each with its size and an estimate of
    photo count from a quick sample, and a note when it is mounted read-only. Each one picked becomes a library,
    **shared with everyone** or **private** to the owner; one can be chosen as the place for **personal
    libraries** (a subfolder per person, made when they first upload).
  - *Decoding* shows the GPU probe's result in words ("Intel Quick Sync found and working: HEIC and large JPEGs
    will decode on it") and the ffmpeg check.
  - *Access* explains HTTPS: browsers on `https://` can only reach `https://`; upload a certificate, or confirm a
    proxy in front.
- **Sign-in**: name or email and password; passkey button when the user has one. After five failures from an
  address, a delay that doubles (proposal section 7.6).
- **Sessions** show in Settings › Account: device, browser, address, last seen, sign out.

### 1.2 The shell

- **Toolbar**: brand tile; search field (opens the command palette); on the right: an **Upload** button (1.9),
  uploads in progress (count, opens the drawer), background work (a ring with the current percentage; click opens
  Overview; admins only), the bell (problems from the server: warnings, failing workers, a library offline), the
  account menu.
- **Status bar**: what is shown and how much of it; indexing and preview progress of the current library; the GPU
  in one word; **Live** when the changes stream is connected (and "Reconnecting…" when it is not).
- **Command palette (⌘K / Ctrl K)**: jumps (to an album, folder, date "oct 2024", setting, key), actions ("New
  album", "Create key for lith", "Pause background work", "Rescan Photos"), and search queries (proposal section 6.6).
- **Live**: the shell holds one changes stream (`/v1/changes`, SSE). New photos appear in the timeline and
  folders in place; trashed ones disappear; another tab's annotations show at once.
- **Keyboard first**: every list is navigable with arrows, Enter opens, Esc goes back, `?` shows the shortcuts.

### 1.3 Timeline

The library as one long scroll, newest first, grouped by day (and by month when zoomed out), in justified rows.

- **Scope**: **Everything** the person can see, **Mine** (their private libraries) or **Shared** (a segmented
  control at the top), or narrower: one library, a folder and everything below it, an album, a smart album, or a
  search. The scope is a chip row above the grid ("Photos › 2026 › Lisbon ✕") and part of the URL. A photo from
  someone else's shared library carries their avatar on hover.
- **Row height**: lith's gallery range, 100 to 320 px, 180 by default, from the slider in the bottom bar,
  Ctrl+wheel or a pinch; remembered per device. Below 140 px, days merge under month headers.
- **Scrubber** down the right: years and months, proportional to their photo counts, from the timeline index
  (proposal section 6.5), so dragging to 2014 in a million photos jumps at once and loads only what is shown.
- **Cells**: the preview, with hover overlays: a check circle (top left), favourite heart, rating stars and label
  dot when set, a kind badge (RAW, HEIC, video with duration, a "+JPEG" badge when a RAW and a JPEG share a name,
  grouped as lith and lithmakase do).
- **Selection**: click the check circle or press Space; Shift extends; Ctrl/⌘ toggles; drag a lasso; "Select
  day" on each day header; ⌘A selects what is loaded in the scope.
- **Drop** files or folders anywhere to upload into what is shown: the current folder, the album, or, on the
  timeline, the person's own library (1.9).
- **Empty states** say why: "Photos is still being read: 41,200 of 412,118 folders" with a bar; "No photos match
  ★4+ in 2014" with a button to clear the filter; "Nothing here yet" with **Upload photos** in an empty personal
  library.

#### Managing photos from the gallery

Organising happens where the photos are, without opening another screen. With a selection, the **selection
bar** replaces the toolbar's centre:

| Action | What it does | Also by |
|---|---|---|
| **Add to album** | A picker of albums, searchable, newest used first, with ticks: **ticked** if every selected photo is in it, **half-ticked** if some are; ticking adds, unticking removes. **New album** at the top makes one from the selection, named inline | `A`; dragging the selection onto an album in the panel |
| **New album from selection** | Named in place, made with the photos in it in one step; the toast offers **Open** and **Share** | `Shift A` |
| **Remove from album** | Shown when the scope is an album: takes the photos out of it; the files and their other albums are untouched; Undo toast | `Backspace` in an album |
| **Set as cover** | One photo in an album scope | Context menu |
| **Share** | Shares the selection: as an existing album if it is one, else as a new album made from it (named in the dialog) | |
| **Rate · Flag · Label · Keywords** | For the whole selection at once | `0`–`5`, `P`, `X`, `6`–`9`, `K` |
| **Favourite** | Per person | `H` |
| **Move to… · Copy to…** | A folder picker over the libraries the person may write; across libraries too | Dragging onto a folder (Alt: copy) |
| **Download** | One file as it is, several as a zip | |
| **Move to trash** | Undo toast, never a question; in an album scope the bar says this deletes the files, and offers Remove from album first | `Delete` |

- Every action is also on the **context menu** of a photo (right-click or long-press), which acts on the
  selection when the photo is in it.
- Every action that can be undone says what happened in a toast with **Undo** ("Added 24 photos to Lisbon,
  October 2026"); nothing asks first except the permanent ones.
- Actions the person may not do on some of the photos (a shared library they only read) are offered for the rest,
  and the toast says how many were skipped and why.
- Selections survive scrolling, paging and a change of scope, so photos can be gathered from several days and
  folders before acting; a count chip shows the selection, with **Clear**.

### 1.4 Viewer

One photo, the panels away; opened from any grid.

- Shows the cached 640 at once, then the 1280 or 2560 to fit the screen (the 2560 only when it is already cached
  or the photo is not a RAW, as lith does). **Zoom to 100%** loads the original for JPEG, PNG, WebP and AVIF; for
  RAW and HEIC it is the 2560.
- ← → steps through the scope in order; the filmstrip along the bottom (toggle `F`).
- **Culling keys** (the Lightroom set, which lithmakase uses): `0`–`5` rating, `P` pick, `X` reject, `U` unflag,
  `6`–`9` colour labels, `H` favourite, `Shift`+key applies and moves on, `K` keywords, `A` add to album, `I` info
  panel, `Del` trash (with an Undo toast, never a question).
- **Info panel**: name, path with "Show in folder", size, dimensions, capture time, kind; camera, lens and exposure
  when read (proposal section 9.6); annotations (editable); albums that hold it; copies elsewhere (same SHA-256), with
  their paths; history from the audit trail ("uploaded by lith, 12 Oct"); the video's duration and a player.
- **Video** plays with `<video>` from the signed content URL; the poster is the preview.

### 1.5 Albums

- **Album list**: cards with a 2×2 mosaic or the chosen cover, name, count, date span, sharing badges. Sorted by
  recent activity, name or date; sets shown as folders with breadcrumbs.
- **Album page**: a header with the cover as a wide banner (focal point chosen by dragging), title and description
  edited in place, date span, owner and members' avatars, Share, Slideshow, Download, ⋯ (Rename, Set cover, Mount
  as folder, Landing folder, Delete).
- **Order**: by capture time (default), name, or **custom**: drag to reorder; custom order is kept per album.
- **Captions** per item; shown in the viewer and on guest pages.
- **Making one**: **New album** (empty, then filled); **from a selection** in any grid (1.3); **from a folder**
  (its photos, as they are now); **by uploading** into a new album (the upload dialog's "New album…").
- **Adding**: from any selection (Add to album, or drag onto the album in the panel); from the album with **Add
  photos** (opens the timeline in pick mode, the album's photos already ticked); by **Upload** on the album page or
  dropping files on it, in the album's grid or on its row in the panel (uploaded to its landing folder, then
  added; each file appears in the album as it finishes).
- **Removing**: select in the album and **Remove from album** (`Backspace`); the files stay where they are.
- **Deleting an album** sends it to the album trash for 30 days; its photos are untouched (said in the dialog).

### 1.6 Smart albums and virtual trees

- **Smart album editor**: a rule builder (all / any of: library, folder under, kind, capture date (range,
  relative: "last 30 days", "this day in past years"), name or extension, rating, flag, label, keyword, camera,
  lens, orientation, size, "in album", "in no album", "has copies"), with a live count and a preview grid as the
  rules change. The rule is also shown as the search query it equals (proposal section 6.6), and can be typed.
- **Smart albums are read within the viewer's rights**: the same smart album shows each person only what they
  could read anyway, and only its owner edits its rules (proposal section 7.2).
- **Virtual trees** — generated, read-only folder trees in the panel and, for keys that opt in, through the API
  (proposal section 6.4):
  - **By date**: year › month › day, from the capture's own local date (phase 4).
  - **By camera** (make › model) and **By keyword**: later, once camera facts are read (proposal section 9.6).

### 1.7 Sharing

- **Share dialog** (on an album, a smart album, a folder or a selection, which becomes a new album):
  - *People*: invite members by name with a role: **viewer** (see, download if allowed), **contributor** (also
    add their photos and upload), **editor** (also remove, reorder, rename).
  - *Link*: on or off; a short link to copy and a QR code; options: expiry (never, 1 day, 1 week, 1 month, a
    date), password, allow downloads (previews only / originals), show capture dates, show captions. A warning
    that originals carry their location and camera data.
  - *Guest uploads* (later, phase 6, off by default): guests add photos into the album's landing folder, shown
    with their typed name, within a byte quota per share, a maximum file size and photo and video kinds only.
  - Activity: views, downloads and uploads through the link, by day.
- **Shared screen**: *Shared with me* (albums others shared with this user), *Shared by me* (with members and
  links, their expiry, views; revoke in one click), *All links* for admins.
- **Guest page** (`/s/<token>`): mobile first; the album's banner, title, description; the grid; the viewer with
  swipe; Download all (zip, streamed); Add photos when allowed (asks a name once, kept on the device). Without a
  password it carries Open Graph tags so a link pasted into a chat shows the cover and title; with one, it shows
  neither until unlocked. A small "via wirephoto" footer, no links to anything else.

### 1.8 Folders

The library as it is on disk, for organising files (the timeline is for looking at them).

- The tree in the panel (lazy, counts on each node), the folder's contents in a grid or a list (name, kind, size,
  modified, taken, rating), sortable.
- **Folder actions** (lith's context menu, extended): New folder, Rename (F2), Move to…, Copy to… (across
  libraries; instant where the filesystem shares blocks), Upload files…, Upload a folder…, Download as zip,
  Share…, Make an album from this folder, Move to trash (no question, an Undo toast).
- Drag entries onto a folder in the tree to move them (Alt: copy). Every action is the existing entry API, so
  the rules are the same: a taken name becomes `-1`, identical bytes are not stored twice, deletes go to the
  trash, and the toast says what happened.
- Read-only libraries show the actions greyed with the reason.

### 1.9 Uploads

Uploading is part of the gallery, not an import screen:

- **Where from**: the **Upload** button in the toolbar (files or a whole folder), dropping files or folders
  anywhere on a grid, the album page's Upload, a folder's Upload files… / Upload a folder…, and on a phone the
  system photo picker (camera roll), from the same button.
- **Where to**, decided before the first byte (`POST /v1/uploads/target`, proposal 6.12) and shown in the dialog
  and the drawer ("Uploading 48 photos to My library › Uploads › 2026-11-19"), changeable there:

  | Started from | Lands in |
  |---|---|
  | The toolbar or the timeline | The person's own library, `Uploads/<date>` (or the folder set in Settings › Account) |
  | A folder | That folder; a dropped folder keeps its subfolders |
  | An album | The album's landing folder, and the album (proposal 6.4) |
  | "New album…" in the upload dialog | A new album, named in the dialog, and its landing folder |

- **Fast and safe**: one engine, **tus** (resumable) with three parallel lanes, SHA-256 in a worker first and a
  hash lookup in one `/v1/batch` per few files, so files the person's libraries already hold are copied on the
  server or skipped (never one from a library they cannot read, proposal 7.2), as lith does.
- **Seen at once**: each photo appears in the grid as it finishes, with its preview made from the bytes in
  flight; the drawer shows the rest.
- **Quotas** (proposal 6.14): the upload dialog shows how much room is left for the person and for the target
  library ("You use 982 GB of 1 TB; these 48 photos need 1.2 GB"), and an upload that would not fit is stopped
  before the first byte, saying whose quota and what to free, never halfway through.
- The **transfers drawer**: queue with per-file progress, speed, retries; history for 30 days; resumes after a
  reload (upload URLs kept in IndexedDB).
- Into an album: the file goes to the album's **landing folder**, then is added. An album's landing folder is set
  per album; when it has none, it is a folder named after the album in the uploader's own upload folder
  (Settings › Users), made on first use and kept if the album is renamed. With neither, or one the uploader may
  not write, the upload is refused with `409 no-landing-folder` and a `detail` that says how to set one (both
  clients show `detail` as it is). The album to add to is stored in the tus upload's row, so an upload that
  finishes after a restart still joins it.

### 1.10 Duplicates

- Groups of files with the same SHA-256, largest groups first, with the total that could be freed. Today's
  `duplicates=true` listing works within one library and in hash order; across libraries and ranked by size
  needs a grouped query of its own (`GET /v1/duplicates`).
- Each group side by side: path, library, folder, dates, which albums hold each; **Keep this one** trashes the
  others and moves their album memberships and annotations to the one kept.
- Filters: within a library, across libraries, only in a folder.
- Near-duplicates (bursts, edited exports) are **not** detected: out of scope (proposal section 14).

### 1.11 Trash

- Everything in the trash across libraries (the existing `trashed=true` listing, one query per library), with
  when, "deleted by" (from the audit trail; the index does not store it), and days left before the server
  removes it (`trashDays`). Restore puts it back where it was (a taken name gets the next free one, as today).
- The album trash beside it.
- **Empty now**: owner only, with the count and bytes typed back to confirm, recorded in the audit trail. This is
  the only permanent delete the UI can make, and `[admin] allow_empty_trash = false` removes it.

### 1.12 Settings

One page with a section list in the panel (lith's settings idiom: grouped cards, each setting a row with a
label, a one-line explanation and its control). Every row shows where its value comes from: **default**, **set
here**, or **🔒 wirephoto.toml** (locked; proposal section 8). Settings that take a restart say so and offer **Restart
now** (proposal section 8.3).

| Section | Holds |
|---|---|
| **Account** | Name, password, passkeys, sessions, theme (accent, density), language later; **storage**: how much they use of their quota, by library, with their trash shown apart (it does not count) |
| **Libraries** | 1.12.1 |
| **Keys** | 1.12.2 |
| **Users** | 1.12.3 |
| **Sharing** | Links allowed or not, default expiry, maximum preview size for guests, guest uploads allowed |
| **Organising** | Virtual trees on or off; RAW+JPEG grouping; later, which EXIF facts to read |
| **Previews** | Pre-generate the 640 px preview; cache size on disk and in memory (with the current use and the per-size breakdown from `wirephoto cache stats`) |
| **Decoding** | Workers; GPU on or off, its device, and the probe's result; HEIC route; ffmpeg path and version |
| **Background work** | Pause and resume; how long the API must be idle before full speed (`yield_seconds`) |
| **Network** | Public URL and the origins the UI is reached at, trusted proxies, HTTPS certificate (upload, current expiry, reload); listen address, TLS on or off and the admin listener shown read-only (file-only, proposal section 8.2) |
| **Logs and audit** | Log files, access log, days kept, audit days; download today's log |
| **Webhooks** (later) | URLs called on changes (proposal section 6.9) |
| **Backup** | `state.db` backups: when the last ran, keep how many, download one now |
| **About** | Version, commit, uptime, licences of the bundled libraries |

#### 1.12.1 Libraries

- A row per library: name, path, **owner and who sees it** (Everyone · read, Everyone · read and write, Ana and
  Maria, Private), contents (photos, RAW, videos, others), size on disk and the disk's free space, watch (live /
  polling and why), indexing and previews progress, state (**online**, **offline**: missing, unreadable or looks
  unmounted (proposal section 5.5), **paused**). Private libraries of other people show their owner, size and
  state, never their photos (proposal 7.2).
- **Who sees it**: shared with everyone (members read, or read and write), shared with some people (each with
  read or write), or private to its owner; the owner can be changed. Making a library more visible says how many
  photos and people that reaches first.
- **Personal libraries**: the folder they go in (`[users] personal_root`), and the quota a new person gets by
  default.
- **Storage quota** per library: a usage bar (files, trash, and how much of the quota), the quota itself (none,
  or a size), and who uses most of it. Over 90% the row turns amber; over quota it says that wirephoto's own
  uploads and copies into it are refused, while files added on disk still appear.
- **Add library**: pick a folder from what the container can see (proposal section 8.4), name it, choose its ID (shown as
  `lib_<id>`, fixed once made because apps keep it), read-only, trash days, watch mode and poll interval. A check
  before saving: readable, writable if not read-only, not inside or around another library, inotify watches
  available for its folder count (with the Synology fix from docs/synology.md when not). (design.md's
  `raw_full_decode` is not implemented; it joins this list when it is.)
- **Library page**: Overview (counts by kind, by year as a bar chart, largest folders, the background stages with
  rate and time left), Settings, Health (unreadable files, files the decoder rejected, files that could not be
  hashed, each with its reason), Actions: **Rescan**, **Verify** (re-hash and compare: bit rot, proposal section 9.7),
  **Rebuild previews**, **Pause**, **Detach** (stops serving it; files untouched; its albums' items show as
  unavailable until it is back).

#### 1.12.2 Keys

- A row per key: name, owner, what it may do in words ("Write · Photos, Phone · from https://lith.example.com"),
  created, expires, last used (relative, with the client), requests in the last 7 days as a sparkline.
- **Create key**: start from a preset, then adjust:

  | Preset | Scope | Bound to | Notes |
  |---|---|---|---|
  | **lith** | write | lith's origin (asked, defaulting to the public lith) | Browser |
  | **lithmakase** | write + annotations | no origin (desktop app) | Offers the connection string (proposal section 10) |
  | **Script, read-only** | read | none | |
  | **Photo frame** | read | one or more albums | Sees only those albums, previews only |
  | **Phone uploader** | upload only | one folder | Can create files there and nothing else; cannot list |
  | **Monitoring** | admin:read | none | `/v1/admin/status` only, for Home Assistant or Prometheus |

  Fields: name, scope, libraries, albums, origin, expiry (never, 30 / 90 / 365 days, a date), and **Show albums
  as folders** (off by default; proposal section 6.4 says when to turn it on). Allowed networks (CIDR) come later.
- **The key is shown once**, with Copy, and as a **connection link** with a QR code that holds the server
  address and the key together (proposal section 10.3); for lith, a **Connect lith** button opens lith with it.
- **Key page**: usage by day (requests, bytes, errors), recent clients (address, user agent), its audit trail,
  **Revoke**. Later: **Rotate** (a new secret; the old one keeps working for a grace period of 7 days by default,
  and signed URLs stay valid because they are bound to the key ID).

#### 1.12.3 Users

- Invite by making an account with a one-time link (no email sending: the owner passes the link on).
- Per user: role (admin, member); their **personal library** (made on first upload, or an existing folder made
  theirs); their **storage quota** and a usage bar (their own libraries, plus what they put into others', with
  each library's share); the shared libraries they see, as a list with read or write per library (the same
  grants as on each library's page, seen from the person's side); where their uploads go by default; sessions,
  keys, albums.
- Each person manages their own library's sharing from Settings › Account: private, or shared with chosen people
  with read or write.
- Removing a user hands their personal library to someone chosen, or detaches it (files stay on disk), and moves
  their albums and keys to the owner (keys disabled); nothing is deleted.

### 1.13 Server overview

What `wirephoto status` prints today, as a page that updates itself. Reading it does not count as API activity
(so an open Overview or a Prometheus scrape never holds background work back), and the server gathers it once
every 2 s however many people are watching:

- **Now**: requests per second by kind, preview latency by size (p50/p95), bytes out; CPU and memory by role
  (server, request decoders, background decoders, ffmpeg); background stage per library (reading, previews,
  hashing: done, pending, failed, rate, time left), with Pause.
- **Caches**: preview cache by size (counts, bytes, budget), memory cache hit rate, evictions.
- **Decoding**: renders by type and decoder (CPU, GPU, ffmpeg) with where the time went; GPU decoded and fallen
  back; worker restarts.
- **Storage**: each library's disk, the data folder (index, WAL, cache, logs, unfinished uploads); **quotas**:
  every person and library over 90% of its quota, and the free-space floor of each disk.
- **Problems**: the last warnings and errors with their counts, each linked to what it is about.
- **Audit**: the trail, filterable by user, key, operation and time (`wirephoto audit` as a table).

### 1.14 Inbox and import rules (optional, later)

For phones and cameras that drop files in one place: a folder marked as an **inbox** in a library, and rules the
owner writes, such as *move to `{taken:yyyy}/{taken:yyyy-MM-dd}`*, *if RAW and JPEG pair, keep both together*,
*add to album "Phone"*. Rules run **only on files arriving in that inbox**, through the same entry API (so the
usual no-overwrite and dedup rules apply), and each move is in the audit trail. Off unless set up. This is the one
place wirephoto moves files, and only because the owner told it to.

## 2. Visual design

The UI should read as a sibling of lith: someone who uses lith should know where things are and how they
behave. The values below are lith's own, read from its source (`style/_variables.scss`, `style/_theme.scss`,
`style/base/*`, `src/ui/accent.js`, `src/panels/photo-library/*`), not from screenshots.

### 2.1 Principles

1. **The photograph is the brightest thing on screen.** Chrome is near-black (`#121214`), the content ground
   `#111113`; nothing in the UI is lighter than the photo it sits next to.
2. **The accent marks state, not decoration**: what is selected, active, focused, or the one primary action of a
   dialog. Never a heading, never a background colour for a section.
3. **Hairlines and bands, not boxes**: separation is a 1 px `rgba(255,255,255,.08)` line or a faint band
   (`rgba(255,255,255,.04)`), not a bordered card.
4. **Two lines on each side** (lith's grid): boxes sit on the outer line, `--gutter` (16 px) in from the edge;
   text and icons sit on the inner line, `--inset` (12 px) further in.
5. **Say what happened, offer the undo, do not ask first** (lith's trash): destructive actions that can be undone
   act at once with an Undo toast; only the permanent ones ask.

### 2.2 Tokens

One file, `ui/src/tokens.css`, generated from `ui/tokens.json`. A check script compares it with lith's SCSS when
lith is checked out beside wirephoto, so the two do not drift.

| Token | Value | Used for |
|---|---|---|
| `--bg-primary` | `#111113` | Content ground, the grid, the viewer |
| `--bg-chrome` | `#121214` | Toolbar, rail, panels, bottom bar, drawers |
| `--bg-secondary` | `#1c1c1e` | Modals, menus |
| `--bg-tertiary` | `#2c2c2e` | Inputs, dropdowns, grid cells before they load |
| `--bg-elevated` | `#3a3a3c` | Toggle and slider tracks, the scrubber's bubble |
| `--surface-hover` / `--surface-active` | `rgba(255,255,255,.06)` / `.03` | Hover and pressed |
| `--band` / `--band-open` | `rgba(255,255,255,.04)` / `.015` | Section headers and their open cards (radius 8) |
| `--text-1` / `--text-2` / `--text-3` | `#f5f5f7` / `#98989d` / `#636366` | Primary, secondary, tertiary text |
| `--border` | `rgba(255,255,255,.08)` | Hairlines |
| `--accent-rgb` and derived | Sage `96,186,168`; hover, deep, on-accent, slider track derived (2.3) | State |
| `--ok` / `--error` / `--danger-text` | `#30d158` / `#ff453a` / `#ff8a84` | Toast icons, failure dots, destructive menu items |
| Radii | 4, 6, 10, 16; bands 8 | Small controls, fields, menus, modals |
| Font | Inter 300–700, 13 px / 400 base, antialiased; monospace `ui-monospace, SFMono-Regular, Menlo` | |
| Motion | fast `.15s`, medium `.25s`, slow `.4s`, `cubic-bezier(.25,.1,.25,1)`; modals and toasts enter in `.3s cubic-bezier(.16,1,.3,1)` | |
| Focus | `0 0 0 3px rgba(accent,.35)` | Every focusable thing |
| Shadows | toolbar `0 4px 30px rgba(0,0,0,.2)` with `blur(24px) saturate(190%)`; modal `0 24px 80px rgba(0,0,0,.5), 0 0 0 1px rgba(255,255,255,.05)`; menu `0 10px 30px rgba(0,0,0,.5), 0 2px 6px rgba(0,0,0,.3)` | |
| z-index | rail 10, overlays 20, drop zone 50, toolbar 100, modal 500, menus 1000, dropdown 9000, toast 99999 | |

Colours that belong to photos rather than to the UI are not tokens: the colour-label dots (red, yellow, green,
blue, purple, as Lightroom shows them) and the rating stars (`#f5f5f7` set, `#3a3a3c` unset), as lith keeps
histogram colours out of its theme.

### 2.3 Accent themes

lith's ten accents and a custom colour, per user, kept on the server (Settings › Account) so the choice follows
the user to every device:

| | | | | |
|---|---|---|---|---|
| **Sage** `96,186,168` (default) | Amber `232,166,72` | Graphite `226,226,230` | Steel `112,158,206` | Iris `140,146,255` |
| Moss `150,178,98` | Clay `214,134,104` | Rose `222,132,160` | Sand `208,186,142` | Azure `10,132,255` |

Every accent token derives from the one colour exactly as lith's `deriveAccent` does: hover = mix with white
.22; deep = mix with black .32; slider track = mix `#2c2c2e` with the accent .07; text on the accent is white or
the accent mixed with black .88, whichever contrasts more (WCAG). A guest page uses its album owner's accent.

### 2.4 Type

lith's scale, and nothing else:

| Style | Spec | Where |
|---|---|---|
| Page title | 17/600 | Settings group, screen titles |
| Modal title | 16/600, −.01em | Dialogs |
| Body | 13/400 | Everything by default |
| Row label | 13/500; hint below 12/400 `--text-2`, line height 1.45, ≤ 62ch | Settings rows |
| Tree row | 12.5/400 `--text-2`; primary and 500 for a location root | Panels |
| Section title | 10/800, uppercase, .1em, `--text-2` | Panel sections ("LIBRARIES", "ALBUMS") |
| Field label | 10/600, .04em, `--text-3` | Above inputs |
| Small | 11/400 `--text-2` | Bottom bar, meta |
| Numbers | `font-variant-numeric: tabular-nums` | Counts, sizes, progress, tables |

### 2.5 Layout

| Part | Size | From lith |
|---|---|---|
| Toolbar | 44 high, tiles 48 × 44, 20 px duotone icons at .75 opacity; hover 1, ×1.1; active accent | same |
| Rail | 48 wide; tabs 48 × 44; active tab: accent icon on `.03` with a 2 px accent bar on its inner edge and a soft glow | same |
| Panel | 360 wide, animates width over `.4s`; clicking the open tab closes it | same |
| Info panel | 360 wide on the right, no rail of its own (toggled with `I`) | lith's right sidebar is 408 with its rail |
| Bottom bar | 44 high, 11 px `--text-2`: scope and count, the row-height slider, background work, transfers, Live | same height and slider |
| Modals | 420 wide (16 radius); wizards use lith's two-part server dialog: 640 wide, a 210 px accent-tinted aside with an icon tile and a one-line explanation, the form beside it | `server-dialog.js` |
| Settings | 208 px section list with a search field, content 24 / 28 px padding, one group at a time, cards of rows | `settings.js` |

### 2.6 Components

Taken from lith as they are:

- **Section band** (collapsible header 36 high, icon, title, actions, chevron rotating −90° when closed).
- **Buttons**: primary (accent fill, on-accent text, 6 radius, 12.5/600, `padding 7px 16px`); secondary
  (hairline, transparent, `--text-2`); ghost; text button (accent text); icon buttons 22 and 28 px; chip buttons
  28 high (the toolbar's "Gallery" chip).
- **Segmented control** (track `.04`, buttons 11/600, active on `accent .18`), **toggle** (40 × 24, knob 18,
  accent when on), **select** with lith's dropdown menu (checkmark items, group labels 9.5/700 uppercase),
  **slider** (3 px track, 10 px thumb; the 96 px Apple-style one for row height).
- **Toast**: bottom right, 380 max, icon, title 12/700, one-line message, one action (Undo); 4.5 s, 8 s with an
  action; one at a time.
- **Menus**: the context menu (220 wide, 12 px items with 14 px icons, accent `.16` hover, danger items
  `#ff8a84`, a footer line saying why items are disabled) and the "add" menu (272 wide, icon tiles with a name
  and a sub-line).
- **Tree rows** (30 high, 16 px per level, trailing buttons shown on hover, selected on `accent .16` with
  `--accent-hover` text, inline rename with an accent ring, drop target highlight "Upload into …").
- **Grid cell, check circle, scrubber, transfers drawer**: section 2.7 and lith's `transfer-drawer.js` as is
  (queue and history, per-file states with the same words: "Already there", "Copied on the server", "retried
  after a stall").
- **Empty states**: lith's dashed start tiles (1 px dashed `rgba(255,255,255,.14)`, radius 8, accent on hover)
  for "nothing here yet" with the first actions; plain 12 px `--text-3` centred text for "nothing matches".
- **Type pill** (`RAW`, `HEIC`: 18 high, 9/800, `.08em`; RAW on `accent .14`).

New, because lith has no equivalent, drawn in the same idiom:

| Component | Spec |
|---|---|
| **Table** (keys, users, audit, shares) | Rows 40 high with hairlines between, header 10/800 uppercase `.1em` `--text-3`, numbers tabular and right-aligned, row hover `--surface-hover`, a row's actions on hover as in tree rows |
| **Stat tile** (Overview) | Band background, radius 8, label 10/800 uppercase, value 22/600 tabular, a sparkline under it |
| **Sparkline** | 1.5 px accent line, no axes, last point a 3 px dot; 7 or 30 days |
| **Progress ring** | 16 px, 2 px track `--bg-elevated`, accent arc; in the toolbar for background work |
| **Avatar** | 24 px circle, initials 10/700 on a tint derived from the name; members on albums overlap by 6 px |
| **Rating stars / label dot / flag** | 12 px stars; 8 px dot; flag as a 12 px pick or reject glyph; on cells only when set |
| **Tooltip** | lith uses native `title` everywhere; wirephoto keeps that, except for icon-only toolbar and rail buttons, which get a small tooltip (bg-secondary, 11 px, the shortcut in `--text-3`) because they have no label |

### 2.7 The photo grid

The justified layout is lith's `gallery-layout.js`, ported to TypeScript and checked against it with the same
inputs (proposal section 12):

| | |
|---|---|
| Row height | 100–320, default 180 |
| Gap | 4 px between cells; groups 8 apart |
| Padding | 16 px around the grid |
| Day header | 46 high, 13/600, text on the bottom with 10 px below: "Today", "Yesterday", "Sat 12 Oct", the year added outside the current one; "No date" last |
| Rows | Photos are added while the row's height (`(width − gaps) / Σ aspect`) is above the target; the row is then stretched to the edge, the last cell taking the rounding; a day's last row is not stretched. Aspect ratios clamped to 0.25–4; unknown counts as 3:2 |
| Cell | Radius 4, `--bg-tertiary` until loaded, `object-fit: cover`, an inset 1 px `rgba(255,255,255,.05)` ring |
| Hover | A 56 px top gradient `rgba(0,0,0,.45)` → transparent, the check circle (22 px, 2 px white border) top left, the heart top right |
| Selected | The cell's ground turns `accent .22`, the image steps in to 88%, the check fills with the accent |
| Focus | `0 0 0 2px #111113, 0 0 0 4px accent .5` |
| Scrubber | 52 px wide on the right; a mark per month at its start (10/500 `--text-3`), years 700 `--text-2`, marks closer than 16 px dropped unless the year changes; a 22 × 2 accent thumb; the date bubble (`--bg-elevated`, 12/600) while dragging |

**What makes it beautiful.** The layout above is lith's; these are what make the gallery feel finished rather
than loaded:

- **No grey boxes.** Every cell is painted in its photo's own average colour (`media.color`, proposal 6.13) from
  the first frame, so a scroll into 2014 shows the shape and mood of each day at once; the preview then fades in
  over 150 ms. Cells never change size when a preview arrives, because the listing carries each photo's shape.
- **Sharp at every size.** The preview size follows row height × device pixel ratio (320 for small rows at 2×,
  640 above), and a cell upgrades when the rows are made taller, never showing a blurry enlargement for longer
  than one frame.
- **Motion that explains.** Changing row height re-flows the rows with a 250 ms transition from each cell's old
  place to its new one (FLIP), anchored on the photo under the pointer, so the eye can follow a photo as the grid
  changes. Opening a photo grows it from its cell into the viewer, and closing returns it to its cell; ← → in the
  viewer cross-fades. Selecting steps the photo in (88%) with the accent ground; adding to an album sends a small
  copy of the selection's first photo to the album in the panel. All of it is off under
  `prefers-reduced-motion`.
- **Quiet chrome.** Overlays appear only on hover or when selecting; the day headers are plain text on the grid's
  ground; the panel and bars sit back in `--bg-chrome`. Nothing on screen is brighter than the photos.
- **Days worth reading.** A day header says the date the way people do ("Sat 12 Oct", "Yesterday"), how many
  photos, and, when the day is mostly in one album, that album's name as a link.
- **Albums that look like albums.** Album cards use the cover, or a mosaic of three photos chosen across the
  album's dates, cropped to the card's shape; the album page opens on its cover as a full-width banner with the
  title over it, and its grid is the same justified layout.
- **Smooth at a million.** Scrolling is virtualised by day (3.2), previews load from the browser's cache on any
  revisit, and the scrubber jumps to any year in one step; 60 fps scrolling on a mid laptop is a tested budget
  (proposal 12).

### 2.8 Icons

Inline SVG, 24 × 24 view box, `currentColor`, round caps and joins, as lith:

- **Rail and toolbar**: lith's duotone, stroke 1.6, the shape filled first at `.28` opacity, then its outline.
- **Panels and menus**: stroke 1.5, no fill, lith's library icons where they exist (folder, server, cloud,
  bookmark, chevrons, folder-plus, folder-up, upload, trash, more, plus, close, edit, unplug, film).
- **New ones**, drawn to match: album, smart album, set, virtual tree, heart, star, flag, tag, label, share,
  link, key, user, users, shield, activity, overview, duplicate, inbox, calendar, camera, restart, backup,
  webhook.

### 2.9 Phones

lith stacks its editor in a column below 768 px. wirephoto's phone layout is designed for, because guests and
members mostly arrive on phones:

- Below 768 px the rail becomes a **bottom tab bar** (Photos, Albums, Shared, Settings), 56 high plus the safe
  area; the panel becomes a sheet that slides over; the bottom bar's status moves into the sheet.
- The grid keeps its algorithm at a 120 px default row height, `--gutter` 8 px.
- The viewer is full screen with swipe, a tap toggling the chrome, and a pull down to close.
- Guest pages are phone-first: banner, grid, viewer, and the two buttons that matter (Download, Add photos).

### 2.10 Words

lith's voice: plain sentences that say what happened and what to do next, no exclamation marks, no
"Oops".

| Situation | Says |
|---|---|
| Trash a folder | "Moved to the trash" · **Undo** |
| Upload of a file the folder has | "Already there" |
| Upload of a file elsewhere on the server | "Copied on the server" |
| A key's origin is wrong | "This key belongs to another origin. Make a key for https://… in Settings › Keys." |
| A library is offline | "Photos is offline: /photos cannot be read. It comes back by itself when the share is mounted again." |
| Restart needed | "Takes effect after a restart." · **Restart now** |

## 3. Frontend architecture

### 3.1 Stack

| | Choice | Why |
|---|---|---|
| Framework | **Svelte 5** with TypeScript | Compiles to small vanilla JS (a runtime of about 10 KB), fine-grained reactivity that suits a virtualised grid updated by a changes stream, no virtual DOM. Lith is vanilla JS and jQuery; its code is not shared, its look is |
| Build | **Vite** | Fast dev server with a proxy to a running wirephoto; hashed output for immutable caching |
| Routing | A small hash-free router of our own (about 200 lines) | URLs like `/photos/2026/10`, `/albums/col_7Hq`, `/settings/keys` |
| Styling | Plain CSS with custom properties, from one tokens file (section 2) | No Tailwind, no CSS-in-JS: the tokens are the system |
| API client | Hand-written TypeScript types for the endpoints the UI uses, then generated from `/v1/openapi.json` (`openapi-typescript`) once it exists; a thin `fetch` wrapper | Starts without waiting on OpenAPI; one source of truth later |
| Fonts | Inter, served from the binary | No request to Google from a NAS on a LAN; the CSP stays `self` |
| Uploads | `tus-js-client` | What lith uses, tested against wirephoto's tus |
| Tests | Vitest (units), Playwright (end to end, screenshots), axe-core (accessibility) | |

Two entry points, so a guest on a phone does not download the admin app: `app` (signed-in) and `guest` (`/s/`).

Budgets, checked in CI: `guest` ≤ 40 KB gzipped JS, `app` ≤ 150 KB gzipped JS for the first screen (admin
screens loaded on demand).

### 3.2 The grid

- **Layout**: justified rows (section 2), computed from each entry's displayed `width` and `height`, which the
  listing already carries, so nothing moves when images load.
- **Virtualised by day**: the timeline index (proposal 6.5) gives every day's count and mean aspect, so the whole scroll
  height is known at once; a day's exact rows replace its estimate when it loads, with the scroll position
  anchored to the first visible photo so nothing jumps.
- **Loading**: entries for the days on screen and one screen either side, through `takenOn` pages; previews as `<img>` with the signed, versioned URLs (immutable in the browser cache, so revisiting
  costs no requests), `decoding="async"`, at the size for the row height × device pixel ratio (320 up to 160 CSS
  px rows at 2×, 640 above). Off-screen images are detached so the browser can drop them.
- **Live**: changes from the stream (with `coalesce=true`, proposal 6.8) are applied to the loaded days (insert, update,
  remove) and to the counts of the others; a `filled` event for a folder on screen re-reads it.

### 3.3 State

A store per resource (libraries, folders, collections, annotations, keys, status), each kept current from the
changes stream with the `etag` to drop stale writes; optimistic updates for annotations (a rating shows at
once, and the change the stream sends back confirms it).

### 3.4 Accessibility and input

All actions reachable by keyboard; focus visible (the accent ring); grid cells are buttons with the file name and
date as their label; the viewer announces the photo; colour is never the only signal (labels show their name on
focus; rating has stars and a number); respects `prefers-reduced-motion`; touch: swipe in the viewer,
long-press to select on phones.

### 3.5 Installable (later)

A web app manifest and a service worker that caches the app shell (never photos or API answers), so it opens like
an app on a phone. On Android, the **Web Share Target** API lets "Share › wirephoto" from the gallery upload into
the user's upload folder. iOS has no share target for web apps; the guest-style upload page covers it.
