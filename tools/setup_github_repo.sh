#!/usr/bin/env bash
# The GitHub side of Camstead's CI and deploys (docs/RELEASING.md):
# Actions permissions, the deploy environments with their secrets, and the
# branch and tag rulesets, on Lightning-Studio-Soft/camstead.
#
#   tools/setup_github_repo.sh                  dry run: prints what --apply would set
#   tools/setup_github_repo.sh --apply          permissions (incl. fork-PR approval, once public), environments, rulesets
#   tools/setup_github_repo.sh --sync-secrets   every environment secret from the
#                                               gitignored files (values never printed)
#
# Environments (each deployable from main only):
#   dev      every merge to main: the dev cloud (AWS role), dev builds
#   release  signing for prod builds (Android upload key, iOS distribution,
#            macOS Developer ID once exported, Windows' Artifact Signing)
#   prod     the prod cloud, mycamstead.com's downloads, Play and TestFlight;
#            the owner as required reviewer once the repository is public
#            (GitHub Free allows reviewers on public repositories only)
#
# Env:
#   GH_REPO        target (default: Lightning-Studio-Soft/camstead)
#   SECRETS_ROOT   where the gitignored files are (default: this checkout)
#   AWS_PROFILE    for --sync-secrets: reads the deploy roles and the site's
#                  bucket from cloud/infra/github's Terraform outputs
#   APPLE_SIGN_IDENTITY  with private/apple/developer-id/{developer-id.p12,p12-password}:
#                  macOS Developer ID signing ("Developer ID Application: … (TEAM)")
set -euo pipefail

REPO=${GH_REPO:-Lightning-Studio-Soft/camstead}
MODE=dry-run
case "${1:-}" in
  --apply) MODE=apply ;;
  --sync-secrets) MODE=secrets ;;
  --dry-run | "") ;;
  *) echo "usage: $0 [--dry-run|--apply|--sync-secrets]" >&2; exit 2 ;;
esac

ROOT=$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)
# Who bypasses the rulesets below. On main, admins only, and only through a
# pull request: every change lands as a squashed pull request, a release's
# version change too (tools/release_bump.sh), and nobody pushes to main. On
# v* tags, admins, and the repository's one deploy key, which only the release
# workflow has (RELEASE_TAG_KEY in the `prod` environment, behind a
# maintainer's approval; docs/RELEASING.md "The tag's key"). GitHub Actions'
# own app can't be a bypass actor on this organization's repositories
# (2026-12-16: "Actor GitHub Actions integration must be part of the ruleset
# source or owner organization").

for tool in gh jq; do command -v "$tool" > /dev/null || { echo "error: $tool not found (nix develop)" >&2; exit 1; }; done
gh auth status > /dev/null 2>&1 || { echo "error: run 'gh auth login' first" >&2; exit 1; }

run() { # a mutating gh call: printed in a dry run, made otherwise
  if [ "$MODE" = dry-run ]; then echo "[dry-run] gh $*"; else gh "$@" > /dev/null; fi
}

# A fork's pull request brings its own workflow files, so it can ask for a
# self-hosted runner whatever our files say (GitHub: self-hosted runners
# "should almost never be used for public repositories").
no_self_hosted() { # public
  local runners vars
  runners=$(gh api "repos/$REPO/actions/runners" --jq '[.runners[].name] | join(" ")') || { echo "can't list the runners of $REPO" >&2; exit 1; }
  vars=$(gh api "repos/$REPO/actions/variables" --jq '[.variables[].name | select(startswith("RUNNER_"))] | join(" ")') || { echo "can't list the variables of $REPO" >&2; exit 1; }
  if [ -z "$runners$vars" ]; then echo "self-hosted runners: none"; return; fi
  echo "self-hosted runners: ${runners:-none}; variables: ${vars:-none}"
  if [ "$1" = true ]; then
    echo "STOP: a public repository with self-hosted runners lets a stranger's pull request run on those machines. Remove them and the variables (agent-notes/cloud-and-release.md \"Self-hosted runners\"), then run this again." >&2
    [ "$MODE" = dry-run ] || exit 1
  else
    echo "  remove both BEFORE making the repository public"
  fi
}

fork_pr_approval() { # every outside contributor's pull request waits for a maintainer's click
  # before any workflow runs (GitHub answers 422 while the repository is private)
  local body='{"approval_policy":"all_external_contributors"}' path="repos/$REPO/actions/permissions/fork-pr-contributor-approval"
  if [ "$MODE" = dry-run ]; then echo "[dry-run] PUT $path: $body"; return; fi
  if [ "${public:-false}" != true ]; then
    echo "fork pull requests: approval policy NOT set (GitHub refuses it with 422 while the repository is private); run --apply again right after going public, before any outside pull request"
    return
  fi
  printf '%s' "$body" | gh api -X PUT "$path" --input - > /dev/null
  echo "fork pull requests: every outside contributor needs approval"
}

environment() { # name, reviewers (true/false)
  local name=$1 reviewers=$2 body
  body='{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}'
  if [ "$reviewers" = true ]; then
    body+=",\"reviewers\":[{\"type\":\"User\",\"id\":$(gh api user --jq .id)}]"
  fi
  body+='}'
  if [ "$MODE" = dry-run ]; then
    echo "[dry-run] environment $name: $body; branch policy: main"
    return
  fi
  printf '%s' "$body" | gh api -X PUT "repos/$REPO/environments/$name" --input - > /dev/null
  if ! gh api "repos/$REPO/environments/$name/deployment-branch-policies" --jq '.branch_policies[].name' | grep -qx main; then
    gh api -X POST "repos/$REPO/environments/$name/deployment-branch-policies" -f name=main -f type=branch > /dev/null
  fi
  echo "environment $name: main only$([ "$reviewers" = true ] && echo ', owner reviews')"
}

ruleset() { # name, payload
  local name=$1 payload=$2 id
  if [ "$MODE" = dry-run ]; then
    echo "[dry-run] ruleset $name:"; printf '%s\n' "$payload" | jq -c .
    return
  fi
  if ! id=$(gh api "repos/$REPO/rulesets" --jq ".[] | select(.name == \"$name\") | .id" 2> /dev/null); then
    echo "ruleset $name: not available (GitHub Free allows rulesets on public repositories only); run --apply again once public"
    return
  fi
  if [ -n "$id" ]; then
    printf '%s\n' "$payload" | gh api -X PUT "repos/$REPO/rulesets/$id" --input - > /dev/null
    echo "ruleset $name: updated"
  else
    printf '%s\n' "$payload" | gh api -X POST "repos/$REPO/rulesets" --input - > /dev/null
    echo "ruleset $name: created"
  fi
}

if [ "$MODE" != secrets ]; then
  public=$([ "$(gh api "repos/$REPO" --jq .private)" = false ] && echo true || echo false)
  echo "$REPO (public: $public)"
  no_self_hosted "$public"

  run api -X PUT "repos/$REPO/actions/permissions/workflow" -f default_workflow_permissions=read -F can_approve_pull_request_reviews=false
  fork_pr_approval
  # Squash only: a pull request lands as one commit whose title and message
  # are the pull request's.
  run api -X PATCH "repos/$REPO" -F delete_branch_on_merge=true -F allow_auto_merge=true \
    -F allow_squash_merge=true -F allow_merge_commit=false -F allow_rebase_merge=false \
    -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY -F allow_update_branch=true
  environment dev false
  environment release false
  environment prod "$public"

  # The merge queue runs ci.yml's jobs for what the queued change touches,
  # with the hub on Linux, macOS and Windows, on the exact commit that lands
  # (agent-notes/cloud-and-release.md "CI and the merge queue"). `ci`,
  # `privacy` and `dco` all report on merge_group: a required check that
  # doesn't would hold every queued pull request until
  # check_response_timeout_minutes (above the Windows hub job's 150-minute
  # limit) runs out.
  # No approving review is required: only people with write access can merge
  # or queue, so an outsider still can't land anything, and a maintainer's own
  # pull request goes through the queue instead of `gh pr merge --admin` past
  # it. Review threads must still be resolved.
  ruleset main-protection "$(jq -n '{
    name: "main-protection", target: "branch", enforcement: "active",
    bypass_actors: [
      {actor_id: 5, actor_type: "RepositoryRole", bypass_mode: "pull_request"}
    ],
    conditions: {ref_name: {include: ["refs/heads/main"], exclude: []}},
    rules: [
      {type: "deletion"},
      {type: "non_fast_forward"},
      {type: "pull_request", parameters: {required_approving_review_count: 0, dismiss_stale_reviews_on_push: false,
        require_code_owner_review: false, require_last_push_approval: false, required_review_thread_resolution: true,
        allowed_merge_methods: ["squash"]}},
      {type: "required_status_checks", parameters: {strict_required_status_checks_policy: false, do_not_enforce_on_create: true,
        required_status_checks: [{context: "privacy"}, {context: "dco"}, {context: "ci"}]}},
      {type: "merge_queue", parameters: {merge_method: "SQUASH", grouping_strategy: "ALLGREEN",
        max_entries_to_build: 2, min_entries_to_merge: 1, max_entries_to_merge: 5, min_entries_to_merge_wait_minutes: 0,
        check_response_timeout_minutes: 180}}
    ]}')"
  ruleset release-tags "$(jq -n '{
    name: "release-tags", target: "tag", enforcement: "active",
    bypass_actors: [
      {actor_id: 5, actor_type: "RepositoryRole", bypass_mode: "always"},
      {actor_id: null, actor_type: "DeployKey", bypass_mode: "always"}
    ],
    conditions: {ref_name: {include: ["refs/tags/v*"], exclude: []}},
    rules: [{type: "creation"}, {type: "update"}, {type: "deletion"}]}')"
  [ "$MODE" = dry-run ] && echo "Run '$0 --apply' to apply, then '$0 --sync-secrets'."
  exit 0
fi

# --sync-secrets: each environment's secrets from the gitignored files
# (docs/SECRETS.md). A missing file is reported and skipped; values are
# never printed.
# The gitignored files (a worktree has none: SECRETS_ROOT=<main checkout>).
S=${SECRETS_ROOT:-$ROOT}
P=$S/private
set_secret() { # env, name, value on stdin
  gh secret set "$2" --env "$1" --repo "$REPO" > /dev/null
  echo "  $1/$2"
}
have() { local f; for f in "$@"; do [ -s "$f" ] || { echo "  skip: no ${f#"$S"/}"; return 1; }; done; }

echo "Secrets for $REPO:"

# AWS deploy roles and the site's bucket (cloud/infra/github's outputs).
outputs=$(cd "$ROOT/cloud" && make -s github-init > /dev/null 2>&1 && make -s github-outputs 2> /dev/null) || outputs=
if [ -n "$outputs" ]; then
  jq -r '.role_arns.value.dev' <<< "$outputs" | set_secret dev AWS_DEPLOY_ROLE_ARN
  jq -r '.role_arns.value.prod' <<< "$outputs" | set_secret prod AWS_DEPLOY_ROLE_ARN
  jq -r '.site_bucket.value' <<< "$outputs" | set_secret prod SITE_BUCKET
  jq -r '.site_distribution_id.value' <<< "$outputs" | set_secret prod SITE_DISTRIBUTION_ID
else
  echo "  skip: AWS roles (cloud/infra/github: make github-plan github-apply first, with AWS_PROFILE)"
fi

# The apps' dart-defines: prod's file for release builds, the same pointed at
# the dev cloud for dev builds (no update checks: dev desktops stay quiet).
if have "$S/app/env/prod.json"; then
  jq -c . "$S/app/env/prod.json" | set_secret release APP_ENV_JSON
  jq -c '.CAMSTEAD_ENV = "dev" | .DEV_MENU = true
    | .CLOUD_URL = "https://api-dev.mycamstead.com" | .RENDEZVOUS_URL = "https://api-dev.mycamstead.com"
    | .UPDATE_URL = ""' "$S/app/env/prod.json" | set_secret dev APP_ENV_JSON
fi

# Firebase's client files (push).
if have "$S/app/android/app/google-services.json"; then
  for e in dev release; do set_secret "$e" GOOGLE_SERVICES_JSON < "$S/app/android/app/google-services.json"; done
fi
if have "$S/app/ios/Runner/GoogleService-Info.plist"; then
  set_secret release GOOGLE_SERVICE_INFO_PLIST < "$S/app/ios/Runner/GoogleService-Info.plist"
fi

# Android: the Play upload key (release), the team's debug key (dev, so
# Google sign-in's debug client accepts dev APKs).
if have "$P/android/upload/upload-keystore.jks" "$P/android/upload/key.properties"; then
  kp=$P/android/upload/key.properties
  base64 -w 0 "$P/android/upload/upload-keystore.jks" | set_secret release ANDROID_KEYSTORE_BASE64
  sed -n 's/^storePassword=//p' "$kp" | tr -d '\n' | set_secret release ANDROID_KEYSTORE_PASSWORD
  sed -n 's/^keyAlias=//p' "$kp" | tr -d '\n' | set_secret release ANDROID_KEY_ALIAS
  sed -n 's/^keyPassword=//p' "$kp" | tr -d '\n' | set_secret release ANDROID_KEY_PASSWORD
fi
if have "$HOME/.android/debug.keystore"; then
  base64 -w 0 "$HOME/.android/debug.keystore" | set_secret dev ANDROID_DEBUG_KEYSTORE_BASE64
fi

# iOS: the Apple Distribution certificate and the three App Store profiles.
D=$P/apple/distribution
if have "$D/distribution.p12" "$D/p12-password" "$D/camstead-app-store.mobileprovision" \
  "$D/camstead-notification-service-app-store.mobileprovision" "$D/camstead-matter-app-store.mobileprovision"; then
  base64 -w 0 "$D/distribution.p12" | set_secret release IOS_DIST_P12
  tr -d '\n' < "$D/p12-password" | set_secret release IOS_DIST_P12_PASSWORD
  tar -czf - -C "$D" camstead-app-store.mobileprovision camstead-notification-service-app-store.mobileprovision \
    camstead-matter-app-store.mobileprovision | base64 -w 0 | set_secret release IOS_PROFILES_TGZ
fi

# The stores' upload keys (prod): Play's Camstead service account, and the
# App Store Connect API key for TestFlight (ASC_KEY_ID, ASC_ISSUER_ID in the
# environment; the key file is private/apple/app-store-connect/AuthKey_<id>.p8).
if have "$P/google/play/camstead-play.json"; then
  set_secret prod PLAY_SERVICE_ACCOUNT_JSON < "$P/google/play/camstead-play.json"
fi
if [ -n "${ASC_KEY_ID:-}" ] && [ -n "${ASC_ISSUER_ID:-}" ] && have "$P/apple/app-store-connect/AuthKey_$ASC_KEY_ID.p8"; then
  envs=prod
  # Notarization needs it in release too, once the Developer ID certificate is there.
  [ -s "$P/apple/developer-id/developer-id.p12" ] && envs="prod release"
  for e in $envs; do
    set_secret "$e" ASC_KEY_P8 < "$P/apple/app-store-connect/AuthKey_$ASC_KEY_ID.p8"
    printf '%s' "$ASC_KEY_ID" | set_secret "$e" ASC_KEY_ID
    printf '%s' "$ASC_ISSUER_ID" | set_secret "$e" ASC_ISSUER_ID
  done
else
  echo "  skip: App Store Connect key (ASC_KEY_ID=… ASC_ISSUER_ID=… $0 --sync-secrets)"
fi

# The release tag's deploy key (docs/RELEASING.md "The tag's key"): the
# private half for the `prod` environment, the public half on the repository.
# It must stay the only deploy key with write access: the v* tags' ruleset
# lets in deploy keys as a kind, not one by name.
T=$P/github/release-tag
if have "$T/id_ed25519" "$T/id_ed25519.pub"; then
  pub=$(cut -d' ' -f1,2 "$T/id_ed25519.pub")
  keys=$(gh api "repos/$REPO/keys" --jq '.[] | select(.read_only | not) | .key')
  others=$(printf '%s\n' "$keys" | grep -vxF -e "$pub" -e '' || true)
  if [ -n "$others" ]; then
    echo "  skip: another deploy key can write to $REPO, and could make v* tags: remove it first" >&2
  else
    [ -n "$keys" ] || gh api -X POST "repos/$REPO/keys" -f title="release workflow: v* tags" -f key="$pub" -F read_only=false > /dev/null
    set_secret prod RELEASE_TAG_KEY < "$T/id_ed25519"
  fi
fi

# macOS Developer ID (the owner exports it: docs/RELEASING.md).
if [ -n "${APPLE_SIGN_IDENTITY:-}" ] && have "$P/apple/developer-id/developer-id.p12" "$P/apple/developer-id/p12-password"; then
  base64 -w 0 "$P/apple/developer-id/developer-id.p12" | set_secret release MACOS_CERT_P12
  tr -d '\n' < "$P/apple/developer-id/p12-password" | set_secret release MACOS_CERT_PASSWORD
  printf '%s' "$APPLE_SIGN_IDENTITY" | set_secret release APPLE_SIGN_IDENTITY
else
  echo "  skip: macOS Developer ID (export it to private/apple/developer-id/, then APPLE_SIGN_IDENTITY=… $0 --sync-secrets)"
fi

# Windows signing (docs/RELEASING.md "Windows signing"): the Artifact Signing
# account's metadata and the app Azure lets the release environment in as,
# {"clientId": "…", "tenantId": "…"}. No password or key among them.
W=$P/microsoft/artifact-signing
if have "$W/windows_signing.json" "$W/github-app.json"; then
  jq -c . "$W/windows_signing.json" | set_secret release WINDOWS_SIGNING_JSON
  jq -r .clientId "$W/github-app.json" | set_secret release AZURE_CLIENT_ID
  jq -r .tenantId "$W/github-app.json" | set_secret release AZURE_TENANT_ID
fi

echo "Done. Names per environment:"
for e in dev release prod; do
  echo "  $e: $(gh secret list --env "$e" --repo "$REPO" --json name --jq '[.[].name] | join(", ")')"
done
