# Entries, addresses and drafts

Status: in progress · Since: Unreleased · Designs: 11 (the entries page) and 10 (publishing); neither is built yet

## What it does

An entry is one text file on your computer: a post, a draft or the home page. A post has an address, such as `blog/on-margins`, which is also where its file is. A draft has none: it sits in a folder of its own with its pictures until you publish it, and nothing in that folder ever leaves your computer. You can move a post to another address, take it back to the drafts, or delete it and get it back within 30 days. Its pictures go with it each time (R4, R6, D9, D13, DEC-35).

Links you make to your own entries by ID follow them wherever they go.

The entries page and the publish window aren't built yet. Until then you work with the files, and the editor service's interface does the rest for the coming screens.

## How to use it

### Where the files are

| Entry | File |
|---|---|
| The home page | `_source/index.md` |
| A post at `blog/on-margins` | `_source/blog/on-margins.md` |
| A draft | `_source/_drafts/<id>/entry.md` |

Pictures and other files go in the same folder as the entry, or in a subfolder of it. For an entry at the top of `_source/`, they sit right beside it.

A post becomes a draft in one of two ways, and each is enough: its file is in `_source/_drafts/`, or its header says `draft = true`. A file you add at an ordinary address without `draft = true` is a post and goes out with the next build.

### Header fields

```toml
+++
id = "01jfz3k2q8m4v7x9b2c5d8e1f0"
module = "core.blog@1"
draft = true
aliases = ["blog/margins", "blog/on-margin-notes"]
+++
```

| Field | Meaning |
|---|---|
| `draft` | `true` keeps the entry on your computer. |
| `aliases` | The addresses the entry had while it was on your site, oldest first. For a draft, the last one is offered again when you publish it. The editor keeps this list; you rarely change it. |
| `moved_post` | The ID of a post that used to be at this entry's address. |

A field with the wrong kind of value, or an address in `aliases` that can't be one, is an error (`E-HEADER-TYPE`) and stops the build, unless the entry is a draft.

### Link to your own entries

Write the entry's ID after `entry:`, with a heading or anchor after `#` if you like:

```text
See [my notes on margins](entry:01jfz3k2q8m4v7x9b2c5d8e1f0#setup).
```

The link leads to the entry's page, also after you move it. While the entry isn't on your site, readers see the words without a link, and the build warns you (`W-LINK-MISSING`). The link comes back with the entry. An address you write by hand, such as `../on-margins/`, is treated the same way when no page is there. A full web address is always left as it is.

### Addresses

- An address uses lowercase letters, digits, `-` and `_`, with `/` between its parts, up to 200 bytes. It doesn't start with `_`, no part is `index`, and the first part isn't `shared`.
- The editor offers an address made from the title: `Où est l'été ?` becomes `ou-est-lete`. If another entry has it, the offer gets a number, such as `ou-est-lete-2`.
- An address another post uses can't be taken. One that forwards to a post, or that a draft remembers, can be, once you confirm it.

### Move, unpublish, delete and restore

| Action | What happens |
|---|---|
| **Move** a post | The file and the pictures it shows go to the new address. The ID stays, so links by ID and embeds still work. Entries under its old folder stay where they are. |
| **Unpublish** a post | It goes to `_source/_drafts/<id>/` with its pictures and gets `draft = true`. |
| **Delete** an entry | It leaves the site's files and is kept in the data folder for 30 days, with its pictures. |
| **Restore** a deleted entry | It comes back as a draft with the same ID. |

- A picture that another entry shows too, and the site's default image, stays where it is; the entry takes a copy.
- No file is written over. When the new folder has a different file with the same name, the moved one gets a number (`fig-2.png`) and the entry's references to it change. Otherwise the text stays as you wrote it, apart from `draft` and `aliases`.
- At a top-level address, pictures from subfolders move up beside the entry, because only those can be published.
- Before Unpublish and Delete, the editor names the entries that link to the entry or show part of it, drafts included.
- The home page can't be moved, unpublished or deleted.

## Configuration

None.

## Limitations

- No editor screen yet: the entries page comes in phase 16 and the link box in phase 19.
- **A draft can't become a post through the editor yet.** That comes with publishing (phase 24). Until then, move the file and its pictures to an address yourself and remove `draft = true`.
- Old addresses don't forward yet, and Unpublish and Delete don't remember the address: only an address that was on your site is kept, and the editor can't tell what is on it before phase 24. An `aliases` list you write yourself is respected.
- Undo for 8 seconds, and Unpublish and Delete taking a post off your site at once, also come with phase 24.
- An entry without an `id` in its header can't be moved, unpublished or deleted by the editor until you give it one.
- While `config.toml` or another entry in the same folder can't be read, pictures are copied, not moved, since any of them could be in use.
- An entry with errors can be moved, but its pictures are copied, not moved, since the editor can't be sure which ones it uses. If one would need another name, the move is refused until you fix the entry.
- A file of 100 MiB or more stops a move, since it couldn't be published. Take it out of the folder first.
- If a picture can't be deleted from the old folder after a move, it stays there. Nothing uses it.
- If your computer's clock is 30 days or more ahead, the list of deleted entries is empty until the clock is right again. If it stays ahead while you use the editor on eight days, they are removed for good.
- The 30 days count from the time your clock showed at the delete. If it was 30 days or more behind, you can't restore the entry once the clock is right; if it was ahead, the entry is kept for longer.

## Requirement IDs

R4, R6, A7, TR6, DEC-14 D9, DEC-20 D3, DEC-31, DEC-35; D13; spec §7.6, §7.9; 01 §3.3, §3.5, §5.1, §6.1; 02 J3, §2.1.

## Security notes

- A draft never leaves your computer. Its folder and `draft = true` are checked separately, and the finished list of files to publish is checked once more: if a file of the drafts' folder were on it, nothing would be published (`E-DRAFT-CARRY`; 04 M12(a), T6.9).
- Deleted entries are kept outside the site's files, in `state/deleted/` in the data folder, so no build or publish can see them (04 T6.9). After 30 days you can't restore them any more; the files are removed only after the editor has seen that on seven more days, so a clock that is ahead for a while doesn't lose them (04 M8).
- A build says the same about a link to a draft as about a link to an entry that doesn't exist, since its report can be public (04 T4.7).
- A move writes only inside the data folder. It doesn't follow links, and it treats two names that differ only in case as the same (04 M8). If a step fails before the old file is gone, the steps before it are undone; if it isn't clear whether the old file is gone, both stay. Closing the browser doesn't stop a move half way.

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-25 | Unreleased | First in progress: drafts in their own folder, links by ID, addresses, move, Unpublish, Delete and Restore with their pictures, in render-core and the editor service. | — |
