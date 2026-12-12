---
description: Create or update a feature's user documentation (docs/features/<slug>.md from the template), its row in docs/FEATURES.md and a CHANGELOG.md entry under Unreleased. Use whenever a phase makes a feature, or part of one, available, or changes how it behaves.
argument-hint: <feature-slug> [planned|in-progress|available] [version]
---

# Document feature: $0

Arguments: slug `$0` (as in the "Feature doc slugs" table of `docs/FEATURES.md`, e.g. `annotations`); new status `$1` (`planned`, `in-progress` or `available`; write `in-progress` as "in progress" in the files; default: keep the current status); version `$2` (default: "Unreleased").

1. **Find the feature** whose doc is `features/$0.md` in the "Feature doc slugs" table of `docs/FEATURES.md`, then its row in the status tables. If there is none, add a row to both tables in the right section, with its requirement IDs from `planning/REQUIREMENTS.md`, and say so in your reply.
2. **Check the code first.** Read the code and tests that implement the feature in this branch (`git diff origin/main...HEAD --stat`, then the relevant files). Document what is built and tested, not what the design docs promise. Anything designed but not built goes under "Limitations" or isn't mentioned.
3. **Feature doc.** If `docs/features/$0.md` doesn't exist, copy `docs/features/_TEMPLATE.md`. Fill in or update every section:
   - **What it does:** two to four sentences for the site's author.
   - **How to use it:** numbered steps that match the UI's real labels (from the Figma copy and the code), or the CLI commands with examples.
   - **Configuration:** keys in `_source/_site/config.toml`, manifest fields or CLI flags, each with its default.
   - **Limitations:** known gaps, deferred parts (with the iteration), browser coverage.
   - **Requirement IDs:** the requirement, DEC and spec references implemented so far.
   - **Security notes:** what the author should know (for example "Save makes the version public at once", RR2), and which 04 actions protect this feature.
   - **Changelog:** a dated line per change, linking the PR once it exists.
4. **FEATURES.md row:** status (`planned` → `in progress` → `available`), version (the target until available, then the release that ships it, or "Unreleased"), docs link, IDs.
5. **CHANGELOG.md:** add one line per user-visible change under `## [Unreleased]`, in the right subsection (Added, Changed, Fixed, Security, …), with IDs. Don't duplicate an existing line; edit it instead.
6. Follow `.claude/rules/docs-style.md`. Don't describe visual design: refer to the Figma design number instead.
7. Reply with the list of files changed and the new status.
