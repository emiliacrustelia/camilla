# Local editor service

Status: in progress · Since: Unreleased · Designs: none (the editor UI arrives with phase 16)

## What it does

`camilla open` starts the editor service on your computer and opens it in your browser. The service runs only on `127.0.0.1`, so no other computer can reach it, and only your browser session can use it: other websites you visit, other ports on your machine and other users of your computer are refused (E5, E6, DEC-2). It watches your site's files, so edits you make in another program show up at once. In this version the browser shows a placeholder page; the editor itself comes in a later version. The service's interface for it is in place: entries, media, site configuration, modules, the live preview's data and the change feed.

What the editor will do through it, as built now:

- **Entries:** list and search them, create a draft (it gets a new ID), open, save, move, unpublish, delete, and restore what you deleted in the last 30 days. A save needs the version you opened, so two windows can't overwrite each other. An entry from before IDs existed can be given an ID and a module. See [entries, addresses and drafts](entries-and-drafts.md).
- **Pictures and other media:** add a file next to an entry. Files of 100 MiB or more are refused, large ones warned about, SVG files cleaned, and photos checked for location, owner, author credit and camera details, which you can then strip.
- **Site configuration:** open and save `_source/_site/config.toml`, once it exists (the setup wizard creates it in a later version).
- **Modules:** list, install a `.sitemod` package, and remove a version your site doesn't use.

## How to use it

1. Start the editor from a normal terminal, as yourself:

   ```bash
   camilla open
   ```

   Don't run it with `sudo` or "Run as administrator": camilla doesn't need those rights, and files it made with them would belong to root or Administrators. `camilla open` and `camilla serve` refuse to start when you chose to run them that way, and say how to run them instead. When the account has no ordinary way to run (logged in as root, Windows with UAC turned off, or the built-in Administrator account), they start with a warning.

   It opens a page in your default browser and keeps running in the terminal. Stop it with Ctrl-C. It also stops cleanly on `SIGTERM`, for example from `docker stop` or a service manager.

2. If the browser doesn't open, or you're on a machine without one, use:

   ```bash
   camilla open --no-browser
   ```

   It prints the path of a small HTML file. Open that file in your browser within 60 seconds; it works once.

3. If camilla is already running for the same data folder, `camilla open` doesn't start a second copy. It asks the running one for a new sign-in file, opens it and exits.

4. To run the service without opening a browser, for example under a service manager, use `camilla serve`. Then run `camilla open` whenever you want the editor.

5. To check your setup, run `camilla doctor`. It changes nothing and reports:

   - whether the data folder exists, is a camilla data folder and is private to you (on Windows: owned by you, with permissions for you alone);
   - whether the data folder is on a network or shared file system (NFS, SMB, FUSE, 9p, WebDAV or a network drive), where locking and change watching aren't reliable;
   - whether camilla is running for this data folder, and on which port;
   - whether every item directly inside the data folder is yours. On Linux and macOS it names items another user owns (root, after a run with `sudo`). For items root owns it gives a command that hands them back to you. Links and special files are skipped by that command; delete them with `rm`;
   - whether the service can listen on `127.0.0.1`;
   - whether `camilla doctor` itself runs as an ordinary user, not as root or administrator. Run it the way you run camilla;
   - whether camilla can turn off core dumps and, on Linux, close its memory to your other processes; the service does both when it starts.

   It exits with an error when a check fails.

```text
data folder: /home/<login>/.local/share/camilla
ok    data folder: private to this user
ok    file system: the data folder is on a local file system
ok    instance: camilla is running (process 4242) on 127.0.0.1:53817
ok    data folder items: all of them are yours
ok    listening: the editor can listen on 127.0.0.1, and only there
ok    privileges: this command runs as an ordinary user, as camilla should
ok    hardening: camilla can run with core dumps off; its memory closed to your other processes
```

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `CAMILLA_DATA_DIR` | environment variable | your OS's data folder for `camilla` | The data folder the service uses. Each data folder has its own running service. |
| `--no-browser` | `camilla open` flag | off | Print the sign-in file's path instead of opening it. |
| `CAMILLA_ALLOW_ADMIN` | environment variable | unset | Set to `1` to let `camilla open` and `camilla serve` start, with a warning, when you ran them through `sudo` or as administrator. Only for unusual setups; run camilla as yourself instead. |

The service picks a free port on `127.0.0.1` each time it starts. There is no setting for the address: anything but `127.0.0.1` is refused.

## Limitations

- The browser shows a placeholder page until the editor UI arrives (phase 16).
- Saving to GitHub, the setup wizard, sign-in with GitHub, discarded saves and reference import answer "not built yet" (phases 20, 23 and 24). Captures and excerpts come in 0.2.
- `POST /modules/link` (a module folder in development) answers "not built yet" until phase 26.
- Stripping photo details from a file doesn't yet tell other open editor windows; they see it after a reload.
- The data folder must be on a local disk. On a network or shared file system, the single-instance lock and change watching may not work; `camilla doctor` warns about it.
- The data folder, and its `run` and `logs` folders, can't be links. On Windows that includes junctions and cloud-sync placeholders such as a OneDrive folder. On Windows the data folder must also be on an NTFS drive, since FAT and exFAT keep no permissions; camilla refuses to start there and says why.
- On Windows, if other accounts could write to the data folder before camilla first made it private, use a new, empty folder instead: one of them could change something inside while camilla checks it. Later starts check only the items directly inside the data folder, so a folder you move deeper into it keeps its own permissions.
- On Windows, files made while camilla, or another program, runs as administrator may belong to the Administrators group. camilla accepts them inside the data folder. The data folder itself must be yours.
- On Linux and macOS, files made by a run with `sudo` belong to root, and camilla can't change them later. `camilla doctor` names those directly inside the data folder, and gives a command that makes the folder's root-owned items yours again. It doesn't list deeper ones, but the command covers them too, except links.
- On Windows, a data folder that isn't private yet still refuses items owned by Administrators while camilla first makes it private. Run camilla once as yourself first; after that, items an elevated program leaves are accepted.
- `camilla build` only warns when it runs as root or administrator, since containers and CI often build that way.
- Core dumps are turned off on Linux and macOS. Closing the service's memory to your other processes works on Linux only. On Windows neither is done yet.

## Requirement IDs

E1, E5, E6, R6, R7, requirement M2 (module install and removal), TR6, DEC-2, DEC-10, DEC-14 D3, D6, D9 and D10, DEC-19, DEC-22, DEC-24, DEC-29, DEC-35; 01 §1.1, §6.1–§6.4, §7.1–§7.4; 02 J3, J8; research `localhost-security.md` A–C.

## Security notes

- Signing in to the editor uses a one-time file, readable only by you, that works once within 60 seconds. The token is never on the command line.
- Only your browser session can use the service. Every request is checked for the exact address `127.0.0.1:<port>`, so a website whose name is made to point at your computer is refused (04 M1, DNS rebinding). Every API request needs both the session cookie and a header that other sites can't send; changes also need the editor's exact origin and a JSON body. Other ports on your machine are treated as other sites.
- Another user of your computer can't use your running service or ask it for a sign-in file: its local socket (a named pipe on Windows) accepts only you (04 M1, T13.1).
- The editor's pages carry a content security policy that blocks scripts from anywhere but the editor itself and forbids framing by other sites (04 M3).
- An uploaded file's name must be a single file name, not a path, and can't start with `_` or end in `.md`, so it can't overwrite an entry or the site's own files. A name that differs from an existing file's only in case is refused (04 M8).
- Uploaded SVG files keep only drawing elements; scripts, event attributes and outside references are removed (04 M6).
- The live preview's files are served under a per-session secret path, with a sandbox policy that keeps preview code away from the editor (04 M4).
- The data folder is private to you. On Linux and macOS its mode is 700. On Windows camilla gives it permissions for you alone the first time it starts there, after checking everything inside it. A link, junction, cloud-sync placeholder or compressed file, or an item that belongs to another account or gives another account access, stops the start with a message naming it. Each later start checks the items directly inside the data folder the same way (04 M1, M2, T5.5).
- Logs go to the terminal and `<data folder>/logs/editor.log` (readable only by you, at most 10 MiB plus one older file). Tokens, cookies, sign-in codes and secret paths are masked in every log line, crash reports included; entry text is never logged (04 M2).
- The service's sign-out ends every browser session. Module installs and removals, and sign-outs, are recorded in `<data folder>/state/audit/` (04 T1.5).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-18 | Unreleased | First in progress: `camilla open`, `serve` and `doctor`, the session and ingress lockdown, the change feed, entries, media uploads, site configuration, modules, preview data and the preview capability route. | — |
| 2026-12-25 | Unreleased | New entries are drafts without an address. Moves take the pictures along; Unpublish, the list of deleted entries and Restore (DEC-35). | — |
