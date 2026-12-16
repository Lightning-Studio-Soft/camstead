# Desktop updates: `release.json`

The desktop app's downloads (ADR 0109, packaging) come with a `release.json`,
written by `app/release/sums.sh` beside `SHA256SUMS`. It goes to
`https://mycamstead.com/downloads/app/<version>/`, and a copy to
`https://mycamstead.com/downloads/app/latest/release.json`.

The app on a computer reads the `latest` one at most once a day
(`app/lib/core/updates/app_updates.dart`, `AppUpdates`) and shows "Update
available" in Settings when it names a newer version with a download for
that computer's OS. Nothing is sent but the request; a failed read is
silent and waits a day.

```json
{
  "name": "camstead",
  "version": "0.2.0",
  "build": 31,
  "commit": "<40 hex>",
  "commitDate": "2026-10-26T07:33:20Z",
  "builtAt": "2026-10-27T10:52:35Z",
  "files": [
    { "file": "camstead-0.2.0-linux-x86_64.AppImage", "platform": "linux-x86_64", "sha256": "<64 hex>", "size": 123 }
  ]
}
```

- `version`: one to four dot-separated numbers (pubspec's version without
  the build); anything else is ignored by the app.
- `build`: pubspec's build number. Same version, higher build: newer.
- `files[].platform`: `<os>-<arch>`, where `<os>` is `macos`, `windows` or
  `linux` (the app checks only the part before the first `-`).
- The app reads only `version`, `build` and `files[].platform`.

Fixture: [`fixtures/updates/release.json`](fixtures/updates/release.json),
written by `sums.sh` itself; `app/test/core/updates/app_updates_test.dart`
parses it and runs `sums.sh` on Linux to parse what it writes.
