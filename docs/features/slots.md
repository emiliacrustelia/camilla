# Slots and contributions

Status: in progress · Since: Unreleased · Designs: 22 (slot management, not built yet)

## What it does

Every published page has four standard slots: `head-links` (links in the page's head, such as a feed), `header`, `after-entry` and `footer`. A module can add items to these slots on other pages, such as a feed module's "subscribe" link, by declaring contributions in its manifest. You decide in your site's config which items to hide, which to move to another slot and in what order they appear (A5, DEC-20 D8). Page assembly fills the slots, and `site-editor build` writes the assembled pages to `site/` (see [media](media.md) for the command).

## How to use it

1. A module declares each contribution in its `module.toml` with a `name` that is unique in the module:

   ```toml
   [[contributions]]
   name = "feed"
   slot = "head-links"
   item = "head-link"
   rel = "alternate"
   mime = "application/atom+xml"
   href = "{instance}/feed.xml"
   label = "{title}"

   [[contributions]]
   name = "home"
   slot = "header"
   item = "link"
   href = "{instance}"
   label = "{title}"
   order = 1
   ```

   Each entry that uses the module adds its items. `{instance}` becomes the URL of that entry's page, relative to the page being built. `{title}` becomes the entry's title: as plain text in a `label`, and as one percent-encoded path segment in an `href`, so a title with spaces still makes a working link. An entry whose title is `.` or `..` can't fill an `href`: its item is left off, with `W-SLOT-HREF`.

2. To change what appears, edit `_source/_site/config.toml`. Name each item as `<module-id>/<name>`:

   ```toml
   [slots]
   hide = ["core.feed/old"]
   move = { "core.feed/about" = "footer" }
   order = { header = ["core.feed/home", "core.page/contact"] }
   ```

   - `hide` leaves the item off every page.
   - `move` puts the item in another slot. A `head-link` can only be in `head-links`, and a slot must exist on the page. Otherwise the item stays where it was, with the warning `W-SLOTS-OVERRIDE`.
   - `order.<slot>` puts the listed items first, in that order. The rest follow by their `order` value (items without one come last), then by module ID, page path and name.

3. A page module can also offer its own slots inside the page. It lists them under `[slots] provides` in its manifest and places `<site-slot name="NAME"></site-slot>` in its output. A slot with no items is removed from the page.

If an override names an item that no installed module contributes, for example after you removed the module, you get `W-SLOTS-OVERRIDE` and the build carries on.

## Configuration

| Setting | Where | Default | Meaning |
|---|---|---|---|
| `[[contributions]]` `name`, `slot`, `item` | module manifest | none (required) | The item's name, its slot, and `link` or `head-link`. |
| `href`, `label`, `rel`, `mime` | module manifest | no `rel` or `mime` | The link. `href` is page-relative, `{instance}` followed by `/`, `?`, `#` or nothing, or `https://`. `rel` is `alternate`, `author`, `license` or `me`. |
| `order` | module manifest | none (after every number) | The item's place in its slot. |
| `requires-js` | module manifest | `false` | The item works only with JavaScript: it's left off pages that work without JavaScript, and hidden on the others when JavaScript is off; see [pages without JavaScript](noscript.md). |
| `target = { modules = [...] }` | module manifest | every page | Only pages of these modules and modules that inherit from them get the item. |
| `[slots] provides` | page module's manifest | `[]` | Slots the module offers inside its pages. |
| `slots.hide` | `_source/_site/config.toml` | `[]` | Items to leave off. |
| `slots.move` | `_source/_site/config.toml` | `{}` | Items to put in another slot. |
| `slots.order.<slot>` | `_source/_site/config.toml` | none | Items to put first in a slot, in this order. |

A `[slots]` value that isn't `<module-id>/<name>`, a slot name that isn't lowercase letters, digits and hyphens, or an item listed twice makes the config invalid.

## Limitations

- The editor doesn't write assembled pages to `site/` yet: that starts in phase 13.
- The slot management screen (Design 22) isn't built: edit `config.toml` by hand. Until Design 22, the slots have no styling of their own, and a `link`'s `icon` isn't shown.
- A contribution that needs JavaScript is left off pages whose module works without it, with `W-SLOT-NEEDS-JS`. On a page whose module needs JavaScript, its item is marked so that it's hidden when the reader has JavaScript off.

## Requirement IDs

A5, DEC-20 D8; 01 §3.2 step 2; phase 12 decisions E and F.

## Security notes

- Every item's link and text are escaped, and an item's `href` is checked again after `{instance}` and `{title}` are filled in. An item that fails the check is left off with `W-SLOT-HREF` (04 M7).
- Links in the page's head are built only from checked fields: one of the four allowed `rel` values and an `href` that passes the install rule. An item that install would refuse is left off, even if the site's files were edited by hand (04 M7, T8.6).
- Items stay in their slot, and the whole page body, items included, goes through render-core's policy check before it is written (04 M6, M7).

## Changelog

| Date | Version | Change | PR |
|---|---|---|---|
| 2026-12-17 | Unreleased | Page assembly fills the standard slots and a page module's own slots from contributions; `config.toml [slots]` hides, moves and orders items. | [#40](https://github.com/emiliacrustelia/camilla/pull/40) |
