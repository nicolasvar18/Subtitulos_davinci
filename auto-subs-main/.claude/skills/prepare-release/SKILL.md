---
name: prepare-release
description: Use this skill whenever the user wants to prepare/draft a new release of AutoSubs. Trigger on phrases like "prepare for release", "make a release", "release the app", "draft a release", or any mention of publishing a new version. This skill reads commits since the last tag, writes user-facing release notes, recommends a semantic version bump, asks the user to confirm, regenerates the Resolve caption template if the macro changed, updates all version files via the bump-version script, commits and tags. The tag makes GitHub build, test and collect every installer in a draft release.
---

# Prepare a new AutoSubs release

You gather the changes, write notes that users understand, recommend a version, ask, and push
a tag. GitHub does the rest: `.github/workflows/installers.yml` builds the installers for
Windows, macOS and Linux, tries each one on a clean system and leaves a **draft** of the
release. Nobody sees it until the user publishes it.

Commands run from the root of the repository unless they say otherwise.

## Before starting

- The working tree is clean and the branch is `main`, up to date with GitHub. If not, stop and ask.
- The last run of the **Tests** workflow on `main` passed: `gh run list --workflow tests.yml --branch main --limit 1`.
- `gh auth status` works.

## 1. What changed

```bash
git fetch --tags
git describe --tags --abbrev=0      # LAST_TAG; without tags, the first commit
git log "$LAST_TAG"..HEAD --no-merges --pretty=format:"%h %s%n%b"
git diff --name-only "$LAST_TAG"..HEAD -- auto-subs-main/Resolve-Integration/autosubs-macro.setting
```

No commits: there is nothing to release, say so. If the last command prints the macro, step 4
applies.

## 2. Notes for users

Write `auto-subs-main/release-notes.md` for people who edit video, not for developers:

```markdown
## What's New
- …

## Improvements
- …

## Bug Fixes
- …
```

- Start with a verb (`Added`, `Improved`, `Fixed`) and say what the user gains.
  Not `refactor(settings): migrate to Zustand` but `Fixed a flash of another language on start`.
- One sentence for each. Group related changes. Leave out what users can't notice, and the
  headings without entries.
- Nothing that was not tried. If something was only tested without a real DaVinci Resolve, say it.

## 3. The version

| Level | When |
|---|---|
| **major** | The user has to do something, a system is no longer supported, or something they use is gone |
| **minor** | A new feature or something they will notice |
| **patch** | Fixes and small changes |

Show the notes, recommend a version with the reason, and ask with AskUserQuestion: the
recommended one first, then the other levels. Don't go on without an answer.

## 4. The caption template, if the macro changed

`src-tauri/resources/caption-bin.drb` is made by Resolve itself. Ask the user to open a project
in DaVinci Resolve and run **AutoSubs - Update Caption Template** from **Workspace > Scripts**
(`npm run setup-resolve` in `AutoSubs-App` installs it). When they say it is done, check with
`git status` that `caption-bin.drb` or `modules/caption_template_version.lua` changed, and commit
them. Without it, stop: the app would ship an old template.

## 5. Bump, commit, tag

```bash
cd auto-subs-main/AutoSubs-App
npm run bump-version <version>       # package.json, Cargo.toml, tauri.conf.json and both lock files
cd ../..
git add -A && git commit -m "chore(release): version <version>"
git tag "v<version>"
git push origin main "v<version>"
```

If the tag already exists, stop and ask.

## 6. Wait for the installers

```bash
gh run list --workflow installers.yml --limit 1
gh run watch <id> --exit-status
```

It takes about an hour. In a private repository its minutes count (macOS tenfold): tell the
user before pushing the tag. If a job fails, read it with `gh run view <id> --log-failed`, fix
the cause, delete the tag here and on GitHub, and start again from step 5 with the same version.

Then put the notes in the draft:

```bash
gh release edit "v<version>" --notes-file auto-subs-main/release-notes.md
```

## 7. Tell the user

- The address of the draft, and that they publish it with **Publish release**.
- What was tested by the workflow and what was not: it has no DaVinci Resolve. The manual
  checklist is in `auto-subs-main/Resolve-Integration/docs/manual-checklist.md`.
- The installers are not signed; the README explains the warnings.
