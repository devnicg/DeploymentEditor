# ADR: Deployment Editor, desktop to web

- Status: **Approved** (2026-12-23): D1 = run kit; D2–D5 as recommended.
- Scope: Phase 0 audit of v3.0.0 (Rust, `eframe`/`egui`).
- Baseline: `DE_REPO=$PWD cargo test` on Linux: 46 passed, 0 failed, 2 ignored. Tests that need
  `DE_PWSH` returned early, so PowerShell parsing was not exercised. `cargo audit`, `cargo deny` and
  clippy have not been run yet.

This repository is public, so hostnames, realm names and server details are configuration and do not
appear here.

## 0. The constraint that shapes everything

The desktop app runs on the packager's Windows PC and uses that PC to **execute** packages: elevated
Install/Uninstall/Repair, Windows Sandbox, WinRM and scheduled-task remote runs, PowerShell consoles,
ISE and VS Code. A web server on Linux can do none of this, and a browser cannot start programs.

Authoring, generation, checking, packaging, documentation and Intune upload all move to the server
with full parity. Execution needs a decision (D1, section 6).

## 1. System inventory

One binary crate, no workspace. `src/app.rs` holds state and every command; `src/ui/*` draws.

### 1.1 Modules

| Module | Purpose | Coupled to | I/O |
|---|---|---|---|
| `catalog` | 135 PSADT commands, 602 parameters | none | SQLite read |
| `condition` | condition tree to and from PowerShell | none | none |
| `highlight` | PowerShell highlighting | egui | none |
| `project` | project database, ordering, undo snapshots | `catalog`, `paths` | SQLite, folder copy |
| `generator` | writes `Invoke-AppDeployToolkit.ps1` | `system::ps_quote` | files |
| `validate` | quality check | `condition`, `detection` | checks files exist |
| `detection` | Intune detection rules and suggestions | `project` | none |
| `intunewin` | zip, AES-256-CBC, HMAC packaging | none | files, temp dir |
| `intune` | Entra sign-in, Graph, Azure block upload | `intunewin`, `detection` | HTTPS, `reg query`, OS keyring |
| `pdf`, `pdf_metrics`, `report` | PDF writer and documentation | `report` imports from `crate::ui` | none |
| `winget` | search, manifest, download, SHA-256 | `system` | `winget` CLI, `Invoke-WebRequest` |
| `remote` | remote run scripts and package | `intunewin`, `system` | temp dir, `%LOCALAPPDATA%` |
| `logs` | CMTrace and plain log parser | `plugins` (text reading) | files |
| `plugins` | plugin and snippet discovery, text decoding | none | files |
| `system` | every process launch, MSI read, syntax check | several | OS |
| `paths` | locates bundled resources | none | env, filesystem |
| `theme`, `widgets`, `main`, `app`, `ui/*` | desktop shell | egui/eframe | all of the above |

### 1.2 External dependencies

`eframe`, `egui-phosphor` (UI); `rfd` (native dialogs); `open` (shell open); `keyring` (Windows
Credential Manager); `rusqlite` bundled; `ureq` with OS certificate store; `zip`, `aes`, `cbc`,
`hmac`, `sha2`, `getrandom`; `flate2`; `image`; `serde`, `serde_json`, `base64`, `chrono`, `anyhow`;
`winresource` (Windows build).

### 1.3 OS and native calls

| Call | Used for |
|---|---|
| `powershell.exe -EncodedCommand`, `Start-Process -Verb RunAs` | run, PowerShell here, editors, plugins, help console, remote controller |
| `winsandbox` via `.wsb` file | Windows Sandbox |
| `Scripts/Read-Msi.ps1` (Windows Installer COM) | MSI properties |
| `System.Management.Automation.Language.Parser` | syntax check |
| `winget search`, `Invoke-WebRequest` | WinGet import |
| `reg query` | system proxy |
| `keyring` | Intune client secret |
| `rfd`, `open`, drag and drop, clipboard | dialogs, Explorer, browser |

### 1.4 Background work

`std::thread` with an `mpsc` channel polled each frame: PowerShell syntax check (1.2 s debounce,
generation counter), MSI read, WinGet search, manifest and download, `.intunewin` export, Intune
sign-in, search and upload (cancellable), remote preparation.

### 1.5 Persistence

| What | Where |
|---|---|
| Project | a folder: PSADT framework plus `Invoke-AppDeployToolkit.db` (tables `Actions`, `Actions_Values`, `Settings`, view `View_Sequence`) |
| Per-project template | `Invoke-AppDeployToolkit.ps1.template` |
| Preferences (recent, dark mode, panes, silent mode, tenant, client ID, remote options) | eframe storage |
| Client secret | Windows Credential Manager |
| Undo history | memory, 100 entries |
| Shipped read-only resources | `Databases/`, `Templates/`, `ThirdParty/`, `Snippets/`, `Scripts/`, `Plugins/`, `Test/` |

## 2. Module classification

| Module | Class | Notes |
|---|---|---|
| `condition`, `detection`, `intunewin`, `pdf`, `pdf_metrics`, `catalog` | REUSE | move to `crates/core` |
| `generator` | REUSE | byte-identical test stays as a gate; `ps_quote` moves to core |
| `project` | ADAPT | server-owned paths; untrusted database import; `spawn_blocking` |
| `validate`, `logs`, `plugins` (text decoding) | ADAPT | take bytes or a virtual file list instead of ambient paths |
| `report` | ADAPT | remove the `crate::ui` dependency |
| `intune` | ADAPT | drop registry proxy and keyring; fixed Microsoft hosts; cancellable job |
| `winget` manifest parse and hash check | REUSE | |
| `winget` search and download | REPLACE | server-side index of the public WinGet source; native streaming download |
| `system::read_msi` | REPLACE | parse MSI in Rust (`msi` crate); no PowerShell |
| `system::powershell_syntax_check` | ADAPT | `pwsh` parse-only sidecar |
| `remote` script builders | REUSE | output depends on D1 |
| `system` launches (run, sandbox, shells, editors) | REPLACE | depends on D1 |
| `paths` | REPLACE | environment configuration |
| `theme`, `widgets`, `highlight`, `ui/*`, `main` | REPLACE | web frontend; CodeMirror for highlighting |
| `app.rs` command logic (create project, import, undo, action naming, file drop rules) | ADAPT | extract into core services; it holds real domain logic |
| Renderer selection, window persistence, adapter info | DEPRECATE | no meaning in a browser |
| Arbitrary plugin execution on the server | DEPRECATE | it would be remote code execution by design (see 3.4) |

## 3. Feature parity matrix

"Win" marks features that depend on D1. The status of the web version is recorded in 3.7.

### 3.1 Start screen and project lifecycle

| Desktop | Web target | Notes and edge cases |
|---|---|---|
| Home, greeting, recent list, forget recent | `/projects` | list of owned projects; "forget" becomes delete or archive, with confirmation |
| New blank project | `/projects/new` | no destination folder; name collision is allowed, ID is the key |
| Import MSI | `/projects/new?from=msi` | upload, server reads properties, creates install and uninstall steps; invalid or missing product code falls back to file-based uninstall |
| Import EXE | `/projects/new?from=exe` | upload into `Files/` |
| Import from WinGet (search, manual ID and version, manifest, installer and architecture choice) | `/projects/new?from=winget` | download job with progress and cancel; unsupported installer types; missing SHA-256 refuses |
| Demo project | "Open demo" | private copy per user |
| Open existing `.db` or folder | **Import** a `.zip` of the project folder, or a lone `.db` | compatible with projects from this and the PureBasic version |
| (implicit: the folder is on disk) | **Export** project as `.zip` | new; round-trips back to the desktop app |
| Close, Reload, Exit | navigate away, refresh, sign out | unsaved-changes guard |
| Info page, project settings | `/projects/:id/info`, settings dialog | |
| About | `/about` | keep GPL and third-party credits |

### 3.2 Editor (`/projects/:id`)

| Desktop | Web target | Notes |
|---|---|---|
| Ribbon (8 tabs) | top bar, contextual toolbar, command palette | not a 1:1 port; shaped per surface |
| Command library, frequently used, filter, drag, double-click | left panel | keyboard add |
| Tell-me search (Ctrl+K) | command palette | also runs every command |
| Quick inserts (8 common, 4 dialog) | Insert menu and palette | same default values |
| Install / Uninstall / Repair sequences with counts | tabs | |
| Step cards: reorder, expand all, badges, problem chips, context menu | center list | pointer and keyboard drag |
| Inspector: Options, Parameters, "only set", search, type hints, mandatory marks | right panel | draft, Save, Revert; commit on selection change |
| Custom script editor and large editor window | CodeMirror panel and full-screen | |
| Condition builder (nested all/any/none, round-trip) | dialog | logic stays in Rust; unknown expressions preserved |
| Snippets | library section | shipped snippets plus per-user ones |
| Drop EXE, MSI, LNK, PS1, DB | browser drop | file is uploaded to `Files/`; LNK yields the remove-shortcut step from its name |
| Files and SupportFiles folders (opened in Explorer) | file manager panel | new: upload, download, rename, delete |
| Undo, redo (100, survives nothing) | same, stored server-side | improves on desktop: survives reload |
| Status bar, toasts, dirty marker | same | |
| Dark mode, pane toggles, silent mode | per-user preferences | |
| Empty, loading, error states | every route | plus offline and save-conflict (second tab) |

### 3.3 Build, check, publish

| Desktop | Web target | Notes |
|---|---|---|
| Generate | writes the file; offers download | |
| Preview (full or current part), copy | preview dialog | |
| Check (F7), "Continue anyway", jump to problem | problems panel | gates the same commands as desktop |
| PowerShell parser errors | async check | Linux `pwsh` parser, not Windows PowerShell 5.1: minor differences possible |
| Detection rule editor and suggestions | dialog | |
| Intune package | job, then download | no "file already exists" case |
| Upload to Intune (secret or device code, find app, new or new version, progress, cancel, continue in background) | `/projects/:id/intune` | secret encrypted at rest; device code shown in page |
| Export PDF (3 options) | job or direct download | |
| Executables list | pick a local folder in the browser | only file names are used; nothing is uploaded |
| Software Log Reader (multi-file, filter, severity) | `/logs` | parsed server-side without storing, or in WASM; reload re-reads picked files where the browser allows |
| Documentation links, command help (F1) | new tab, `noopener` | |

### 3.4 Plugins

| Plugin | Web |
|---|---|
| Company Branding | built-in "Apply branding" with per-user assets |
| Script Validator | the syntax check; PSScriptAnalyzer rules in the sidecar |
| Upload to Microsoft Intune | superseded by the native upload |
| Install PSAppDeployToolkit module | a script in the Windows kit (Win) |
| Hello World | dropped |
| User-added plugins | not executed server-side; possible later through a Windows agent |

### 3.5 Windows execution (Win)

| Desktop | Option A: run kit | Option B: agent |
|---|---|---|
| Run Install / Uninstall / Repair (F5) | download zip with launcher script; run it | one click |
| Windows Sandbox | zip with `.wsb`; unzip and double-click | one click |
| Run on Remote Machine | same dialog, downloads controller and package | one click |
| PowerShell here, help console | launcher scripts in the kit | one click |
| Open with VS Code, ISE, Notepad++ | download the script; edit in the browser | open locally |
| Copy back remote logs, then read | upload into `/logs` | automatic |

### 3.6 Shortcuts

Ctrl+S, O, K, G, P, D, E, Z, Y, Shift+Z, Alt+Up/Down, arrows, Delete, F1, F5, F7 are kept, with the
browser default suppressed inside the editor. **Ctrl+N is reserved by most browsers**, so new project
becomes Alt+N. Text fields keep native undo.

### 3.7 Status of the web version (2026-12-23)

Tested by: **E** browser test, **S** API smoke test run during development, **U** unit tests of the
shared core, **M** built but not yet exercised against the real external service or on Windows.

| Area | Status | Tested by |
|---|---|---|
| Sign-in, sessions, CSRF, owner isolation | built | E (development sign-in), M (identity provider) |
| Projects: new, demo, duplicate, delete, import, export | built | E, S |
| MSI / EXE / WinGet import, file manager, file drop | built | U, M |
| Editor: library, sequences, inspector, undo/redo, palette, shortcuts | built | E, S, U |
| Condition builder, preview, checks | built | E, U |
| PowerShell syntax check (parse-only sidecar) | built | run by hand |
| Detection rule, PDF documentation, `.intunewin` | built | S, U |
| Intune sign-in, app search and upload | built | M |
| Run kit: this PC, Sandbox, remote | built | E (download), M (on Windows) |
| Log reader | built | U, M |

Changes against the plan above:

- Routes: the editor is one page (`/p/:id`) with dialogs; `/logs` is separate.
- Contracts are generated with `ts-rs` from the Rust types; there is no OpenAPI document (`utoipa`).
- Jobs are kept in memory, not in a database queue: a restart loses running jobs.
- Deferred: PSScriptAnalyzer rules, per-user snippets and branding assets, executables list,
  full-screen script editor, Revert button (use undo), inspector "only set" filter and parameter search.
- `chrono` is unmaintained (RUSTSEC-2026-0543, no known vulnerability); replace it later.

## 4. Threat model

### 4.1 What is at stake

A generated package runs **elevated or as SYSTEM** on managed PCs, and Intune upload distributes it
to a fleet. Whoever can change a project or use the Entra credential can run code on company machines.
This is the most sensitive property of the system.

### 4.2 Trust boundaries and data

Browser → reverse proxy → API → (database, project storage, `pwsh` sidecar) → Microsoft, GitHub and
installer vendors.

| Data | Class | Handling |
|---|---|---|
| Entra client secret, refresh tokens | critical | encrypted with a key from the environment; write-only API; never logged |
| Project content, installers | confidential | owner-scoped; random storage keys |
| Session IDs | critical | `HttpOnly`, `Secure`, `SameSite=Lax`; hashed in the database |
| Logs uploaded to the reader | may contain personal data | not persisted |

### 4.3 Auth

OIDC authorization code with PKCE against the existing identity provider, handled by the API.
Access requires an explicit application role; a valid account alone is not enough. Server-side
sessions, idle and absolute expiry. Every query is scoped by owner; another user's ID returns 404.
CSRF token and `Origin` check on state changes. No sharing between users in v1.

### 4.4 Abuse vectors and controls

| Vector | Control |
|---|---|
| Crafted `.db` with hostile views or triggers. Today `migrate()` keeps an existing `View_Sequence`, which the generator then trusts | never open uploads as the working database: read the three known tables, read-only and defensive mode, into a fresh database |
| Zip slip, symlinks, zip bombs on import | reject `..`, absolute paths, links; cap size, count and ratio |
| Path traversal through project file names, or WinGet ID and version (used in a temp file name today) | strict allowlists; server-generated keys |
| SSRF through WinGet installer URLs | HTTPS only; resolve and block private and link-local ranges on every redirect; size cap |
| Script injection by another party | conditions, variable names and non-string values are emitted unescaped by design, so only the owner may write them; imported projects show a review notice |
| `description` containing a lone carriage return ends the generated `#` comment (generator strips CRLF and LF only) | fix at input validation; keep generator output identical for valid input |
| `pwsh` parsing hostile input (`using module` can load at parse time) | sidecar with no network, no secrets, read-only filesystem, non-root, time and memory limits |
| Hostile MSI or log files | size limits, pure-Rust parsers, fuzz tests |
| Stored XSS via names, logs, manifest text | framework escaping, nonce CSP, no raw HTML |
| Disk or CPU exhaustion | per-user quota, job concurrency limit, rate limits |
| Device-code phishing | the code is only ever shown to the user who started it |
| Malicious installer redistributed | uploads are served only as attachments with `nosniff` |

Option B adds a path from the web server to administrator code execution on the packager's PC. It
would need pairing, outbound-only connection, signed jobs, local confirmation per run, and its own
threat review.

## 5. Proposed stack

| Area | Choice | Why |
|---|---|---|
| Backend | `axum`, `tokio`, `tower`, `sqlx` | reuses the Rust core |
| App database | PostgreSQL: users, sessions, project index, jobs, undo, preferences | concurrent access, scheduled backups |
| Project storage | volume with one folder per project, keeping the SQLite project format | compatibility with desktop projects; no data model rewrite |
| Frontend | React, TypeScript, Vite, CodeMirror 6, `dnd-kit` | accessible drag and drop and editor under a strict CSP |
| Contracts | `utoipa` OpenAPI, generated TypeScript types | no hand-copied shapes |
| Errors | `thiserror`, RFC 9457 responses | |
| Jobs and progress | database-backed queue, SSE | survives reload; cancellable |
| Uploads | resumable chunks, default limit 8 GB | a single long request would hit proxy timeouts |
| Logging | JSON `tracing` to stdout with request IDs | the existing collector already tails containers into Loki/Grafana |
| Health | `/healthz`, `/readyz` | |
| Build | GitHub Actions runs the gates and publishes the image; the host only pulls | keeps Rust compiles off the shared server |
| Deploy | one Compose stack: `app` (API and static files, distroless, non-root, read-only root), `pwsh` sidecar, `postgres`; volumes for projects and database | |

Single application replica: project storage is a local volume.

Layout: `crates/core`, `apps/api`, `apps/web`, `apps/desktop` (the current GUI, rebased on core).

Licensing: GPL-3.0-or-later stays. PSADT is LGPL-3.0; its notices ship with the image and every
exported package.

## 6. Decisions needed

| # | Question | Recommendation |
|---|---|---|
| D1 | How do Run, Sandbox and Remote work? | **A, run kit**, first. B (a small Windows agent) later if the download step is too slow. |
| D2 | Sign-in | existing OIDC provider, new confidential client, role `deployment-editor` |
| D3 | Database | PostgreSQL plus per-project SQLite files |
| D4 | Public hostname | owner's choice |
| D5 | Keep the desktop app? | keep it building against core until web parity, then decide |

Needed from the owner: create the OIDC client and role, and put the client secret into the deployment
environment (not into chat or the repository).

## 7. Delivery slices

Each slice ships schema, core, API with authorization tests, view, Impeccable pass and end-to-end test.

1. Workspace and `crates/core` extraction, desktop still green.
2. Deployable skeleton: sign-in, security headers, health, logging, CI, first deployment.
3. Projects: list, create, demo, import, export.
4. Editor: library, sequence, inspector, undo.
5. Condition builder, preview, generate, checks.
6. Files, MSI/EXE/WinGet import.
7. Detection, `.intunewin`, Intune upload, PDF.
8. Run kit, remote, log reader, executables list.
9. Hardening pass, audits, parity matrix closed.
