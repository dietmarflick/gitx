---
name: finalize-feature
description: >-
  Finalizes completed work in gitx by ensuring changes are on a feat/ or fix/
  branch, committing and pushing, opening a GitHub PR, watching CI checks (and
  fixing failures until green), rebase-merging the PR, prompting for a new
  semantic version with suggestions, and tagging to trigger the release
  workflow. Use when the user asks to finalize a feature or fix, ship changes,
  open and merge a PR, or run the full PR-to-release workflow.
---

# Finalize Feature

Follow these steps in order to take uncommitted or local changes from branch
creation through PR merge and GitHub Release.

## Prerequisites

Verify required tooling and repository state:

```bash
git status
git branch --show-current
gh auth status
```

If there are no uncommitted changes and no commits ahead of `origin/main`, stop
and inform the user.

## 1. Ensure a `feat/` or `fix/` Branch

1. Check the current branch (`git branch --show-current`).
2. If already on a non-`main` branch (e.g., `feat/...` or `fix/...`), stay on it.
3. If on `main` (or detached HEAD):
   - Determine the prefix from the changes:
     - `fix/` for bug fixes
     - `feat/` for new features or enhancements
   - Choose a short kebab-case slug describing the work (e.g.,
     `feat/web-ui`, `fix/windows-pr-loader`).
   - Create and switch to the branch without losing working-tree changes:
     ```bash
     git checkout -b <prefix>/<slug>
     ```

## 2. Commit and Push All Changes

1. Review `git status` and `git diff` to ensure no stray, temporary, or secret
   files are included.
2. Stage and commit all relevant changes using a concise Conventional Commit
   message (`feat: ...`, `fix: ...`, `style: ...`, etc.):
   ```bash
   git add -A
   git commit -m "<type>: <short summary>"
   ```
3. Push the branch to `origin` and set upstream:
   ```bash
   git push -u origin HEAD
   ```

## 3. Create a Pull Request

Create a PR targeting `main` with a clear title and summary body:

```bash
gh pr create --base main --title "<type>: <short summary>" --body "<summary of changes and test plan>"
```

If a PR already exists for the current branch, reuse it (`gh pr view`).

## 4. Watch CI Checks and Fix Failures

Watch the PR checks until completion:

```bash
gh pr checks --watch
```

This repository's [ci.yml](../../../.github/workflows/ci.yml) runs:
- **Format & Clippy** (`cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings`)
- **Test** on `ubuntu-latest` and `windows-latest` (`cargo test --locked`, `cargo build --release --locked`)
- **Validate Install Scripts** (`sh -n install.sh`)
- **Validate PowerShell Script** (syntax parse of `install.ps1`)

If any check fails:
1. Inspect the failing run logs:
   ```bash
   gh run list --branch "$(git branch --show-current)" --limit 5
   gh run view <run-id> --log-failed
   ```
2. Fix the root cause locally (e.g., `cargo fmt --all`, Clippy warnings, test
   failures, script syntax issues, or `Cargo.lock` drift for `--locked` builds).
3. Verify the relevant checks locally when possible:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --all-targets --locked -- -D warnings
   cargo test --locked
   ```
4. Commit and push the fix to the same PR branch, then return to `gh pr checks --watch`.
5. Repeat until all required checks pass.

## 5. Merge the PR Using Rebase

Once all checks are passing:

```bash
gh pr merge --rebase --delete-branch
```

Then sync local `main`:

```bash
git checkout main
git pull --ff-only origin main
```

Verify the PR shows as `MERGED` (`gh pr view --json state`).

## 6. Ask for a New Version Number

1. Inspect the latest release tag and `Cargo.toml` version:
   ```bash
   git fetch --tags origin
   git tag --sort=-v:refname | head -n 5
   grep '^version' Cargo.toml
   ```
2. Derive concrete semver suggestions from the latest tag `vX.Y.Z`:
   - **Patch** (`vX.Y.(Z+1)`) — recommend for `fix:` changes
   - **Minor** (`vX.(Y+1).0`) — recommend for `feat:` changes
   - **Major** (`v(X+1).0.0`) — recommend for breaking changes
3. Ask the user which version to release, presenting those suggestions with the
   recommended option first (and allowing a custom version). Wait for their
   answer before modifying version files or creating a tag.

## 7. Tag and Start the Release Workflow

Once the user chooses `vX.Y.Z`:

1. If `Cargo.toml`'s `version` does not match `X.Y.Z`, update it and refresh
   `Cargo.lock` (CI and release builds pass `--locked`):
   - Set `version = "X.Y.Z"` in `Cargo.toml`.
   - Run `cargo update -p gitx --offline` (or `cargo check --offline`).
   - Commit and push to `main`:
     ```bash
     git add Cargo.toml Cargo.lock
     git commit -m "chore: bump version to vX.Y.Z"
     git push origin main
     ```
2. Create an annotated tag and push it to `origin`:
   ```bash
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   git push origin vX.Y.Z
   ```
3. Pushing a `v*` tag automatically triggers
   [release.yml](../../../.github/workflows/release.yml). Confirm the workflow
   started and watch it (or report the run URL):
   ```bash
   gh run list --workflow=release.yml --limit 3
   gh run watch <run-id>
   ```
   (If a tag already existed or automatic triggering did not fire, start it
   manually with `gh workflow run release.yml --ref vX.Y.Z`.)
4. Once complete, report the published release URL (`gh release view vX.Y.Z`).
