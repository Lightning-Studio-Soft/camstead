#!/usr/bin/env bash
# Upload site/dist to the website bucket (cloud/infra/site) the way the CDN
# expects it, then refresh CloudFront:
#   - pages without .html (privacy.html -> "privacy"); index.html stays the
#     root object; cached 5 minutes;
#   - /assets/* (fingerprinted by Vite) cached a year, immutable;
#   - everything else (fonts, icons, robots, sitemap) cached a day;
#   - keys no longer in the build are deleted, except under downloads/ (the
#     hub's downloads, uploaded by hand: hub/release/README.md).
# Run `make deploy` in site/ (pass AWS_PROFILE=<profile> when needed).
set -euo pipefail
cd "$(dirname "$0")/.."
TF="terraform -chdir=../cloud/infra/site"
bucket=$($TF output -raw bucket)
dist_id=$($TF output -raw distribution_id)
[ -d dist ] || { echo "no dist/: run make build"; exit 1; }

page_cache='public, max-age=300'
asset_cache='public, max-age=31536000, immutable'
other_cache='public, max-age=86400'
want=$(mktemp)
trap 'rm -f "$want"' EXIT

# Pages.
while IFS= read -r f; do
  rel=${f#dist/}
  key=$rel
  [ "$rel" = index.html ] || key=${rel%.html}
  aws s3 cp "$f" "s3://$bucket/$key" --only-show-errors \
    --content-type 'text/html; charset=utf-8' --cache-control "$page_cache"
  echo "$key" >> "$want"
done < <(find dist -name '*.html' -type f | sort)

# Fingerprinted assets.
aws s3 sync dist/assets "s3://$bucket/assets" --only-show-errors --cache-control "$asset_cache"
find dist/assets -type f | sed 's|^dist/||' >> "$want"

# Everything else, with explicit types where the CLI would guess wrong.
while IFS= read -r f; do
  rel=${f#dist/}
  type=()
  case "$rel" in
    *.woff2) type=(--content-type font/woff2) ;;
    *.xml) type=(--content-type 'application/xml; charset=utf-8') ;;
    *.txt) type=(--content-type 'text/plain; charset=utf-8') ;;
  esac
  aws s3 cp "$f" "s3://$bucket/$rel" --only-show-errors --cache-control "$other_cache" "${type[@]}"
  echo "$rel" >> "$want"
done < <(find dist -type f ! -name '*.html' ! -path 'dist/assets/*' | sort)

# Delete what the build no longer has; downloads/ isn't the build's.
aws s3api list-objects-v2 --bucket "$bucket" --query 'Contents[].Key' --output text | tr '\t' '\n' \
  | { grep -vxF -f "$want" || true; } | { grep -v '^None$' || true; } \
  | { grep -v '^downloads/' || true; } | while IFS= read -r stale; do
    [ -n "$stale" ] && aws s3 rm "s3://$bucket/$stale" --only-show-errors && echo "deleted $stale"
  done

aws cloudfront create-invalidation --distribution-id "$dist_id" --paths '/*' \
  --query 'Invalidation.Id' --output text | sed 's/^/invalidation /'
echo "deployed $(wc -l < "$want") files to $bucket"
