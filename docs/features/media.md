# Pictures and media

Status: in progress · Since: Unreleased · Designs: none yet (the editor's media warnings need a design)

## What it does

Pictures, videos, sound and PDFs sit next to the entry that uses them in `_source/`. A site build copies each one into that entry's page folder in `site/` unchanged (R6, R7). The build gives every picture its width and height, so the page doesn't shift as it loads. Every picture after the first loads only when the reader scrolls to it (DEC-15). The build warns about very large files and about photos that carry location, owner or camera details (DEC-14 D10). Media that only drafts use never leave your computer.

## How to use it

1. Put the file in the same folder as the entry that uses it, or in a subfolder of that folder. For an entry at the top of `_source/`, the file sits directly in `_source/`.
   A draft's pictures sit in the draft's own folder, `_source/_drafts/<id>/`. When an entry moves, is unpublished or is deleted, the files it shows go with it, and nothing is written over ([entries, addresses and drafts](entries-and-drafts.md)).
2. Refer to it from the entry with a path relative to the entry, for example `![A figure](fig.png)` or `![A photo](img/photo.jpg)`.
3. Build the site. The editor's Save will do this for you in a later phase. Until then, build from the command line with modules installed in a data folder:

   ```bash
   CAMILLA_DATA_DIR=<data folder> camilla build <site folder> --out <output folder>
   ```

   The output folder must be empty or hold an earlier build's output, which has a `.camilla-build` file. The build replaces its contents exactly. It writes nothing when the build has an error.

An entry at `_source/blog/on-margins.md` that uses `fig.png` and `img/photo.jpg` publishes them as `site/blog/on-margins/fig.png` and `site/blog/on-margins/img/photo.jpg`.

### Files the build copies

`png`, `jpg`, `jpeg`, `gif`, `webp`, `avif`, `svg`, `heic`, `heif`, `mp4`, `webm`, `mp3`, `m4a`, `ogg`, `wav` and `pdf`. An entry that uses a file of any other type fails the build (`E-MEDIA-TYPE`). So does an entry that uses two files whose names differ only in case (`E-MEDIA-COLLISION`). An SVG file is cleaned before it's published: only drawing elements and attributes are kept, so scripts, event attributes and references outside the file go. A file that isn't valid SVG fails the build (`E-SVG`).

### Picture sizes and loading

- The build reads each picture's width and height from the file, and turns them for a photo taken sideways. A picture that already has both a width and a height keeps them.
- A picture or video still without both a width and a height gets a warning (`W-IMG-SIZE`, `W-VIDEO-SIZE`). The build can't read a video's size, so give videos their size in the entry.
- The first picture on a page loads at once. Every later one gets `loading="lazy"`, unless it has its own `loading`.

### Warnings and limits

| Code | When |
|---|---|
| `W-MEDIA-LARGE` | A picture in `site/` is over 1 MiB, which makes the page slow to load. |
| `W-MEDIA-VERY-LARGE` | A file in `site/` or the saved `_source/` is over 50 MiB; GitHub warns about such files. |
| `E-MEDIA-SIZE` | A file is 100 MiB or more; GitHub refuses it, so the build fails. |
| `E-SITE-SIZE` | `site/` is 1 GB or more; GitHub Pages doesn't publish it, so the build fails. |
| `W-MEDIA-METADATA` | A picture the save carries, into `site/` or the public `_source/`, holds location, owner, author credit, camera serial number or similar details. The warning lists which. |

### The site's default image

`default-image` in `_source/_site/config.toml` names a picture in `_source/`. It's the image that link previews show for pages without their own `image` header. The build publishes it once, as `site/shared/media/<name>.<hash>.<ext>`. The hash part changes when the picture does, so link previews never show an old copy.

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `default-image` | `_source/_site/config.toml` | none | The picture link previews show for pages without their own `image`. |
| `image` | an entry's header | none | That page's own picture for link previews. |
| `CAMILLA_DATA_DIR` | environment, for `camilla build` | the per-user data folder | The data folder whose installed modules the build uses. |
| `--out` | `camilla build` | required | The output folder: empty, or an earlier build's. |

## Limitations

- The editor doesn't show these warnings yet, and can't yet remove photo details before publishing (DEC-14 D10). The command line build reports them; the editor's media screens come with their Figma design.
- Pictures are published as you provide them: no resized or compressed copies (R7).
- A picture inside a copy of another page's fragment (transclusion) keeps the source page's address and isn't sized again.
- Modules can't yet use the list search or KaTeX files that later phases add. A page that needs them fails the build with `E-ASSEMBLY-RESOURCE`.
- Video and sound get no size or duration from the file.

## Requirement IDs

R6, R7, DEC-14 D9, D10, DEC-15, DEC-19 (photo details), DEC-25, DEC-35; 02 §2.2, §2.6, §3.4; 04 M8, M12(a).

## Security notes

- A picture's location, owner and camera details are published with it, in `site/` and in the public `_source/`, unless you remove them. Read `W-MEDIA-METADATA` before you save (DEC-14 D10).
- Media that only drafts use, everything in the drafts' folder, and files no entry uses stay on your computer (04 M12(a)).
- The build copies only files in the entry's own folder and module files of the entry's modules. A linked file, a path above the entry's folder, or a page file such as `.html` fails the build (04 M8).
- SVG files pass the SVG cleaning profile before they're published (04 M6).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-17 | Unreleased | First available from the command line: copies, picture sizes, lazy loading, size and photo-detail warnings, default image (phase 13). | pending |
| 2026-12-25 | Unreleased | An entry's files move with it, and a draft keeps them in its own folder (DEC-35). | — |
