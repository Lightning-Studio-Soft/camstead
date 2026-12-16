# v1 final on Windows: 2026-12-05

The Windows part of the final v1 check, plus two fixes: the administrator prompt for the firewall
rules named "Windows Command Processor", and the uninstaller's named
"Network Command Shell"; both now go through Camstead.

**Result:** every check run passes on the final code. Both fixes are in
and checked without a prompt. The real UAC prompt and a phone on a Private
network weren't checked here; both need someone at the PC (below).

## Machine

Windows 11 x86_64; each step checks for 16 GB of free memory first. Tools as on 2026-12-04
(`../../2026-12-04-v1/windows/README.md`): Rust 1.98.1,
Flutter 3.47.5, Inno Setup 7.1.0. Windows has the PC's network as **Public**;
UAC prompts on the secure desktop (`PromptOnSecureDesktop=1`).

## The fix: Windows' prompt names Camstead

"This computer" ran `cmd.exe /c netsh …` as an administrator, so UAC said
"Windows Command Processor, Microsoft Windows". Now the runner runs **its
own `camstead.exe` elevated with `--add-firewall-rules <tcp> <udp>`**
(`app/windows/runner/firewall_rules.{h,cpp}`). That copy takes exactly
those three arguments (ports 1 to 65535 in digits, anything else starts the
app as usual), adds the two rules through the Firewall API
(`INetFwPolicy2`): inbound, allow, **Private profile only**, named "Camstead
hub" for this program as before (the uninstaller removes them by that name
and program), group "Camstead". It exits before any window, link hand-off
or registry write. No cmd, no netsh. The sheet before the prompt now says
"Windows asks to allow Camstead" and "Only on a Private network" (golden
`os_prompt_firewall`). ADR 0109 and `docs/STATUS.md` updated.

**The uninstaller too.** It deleted the rules with an
elevated `netsh`, whose prompt said "Network Command Shell". Now it reads
them through the Firewall API (no administrator needed) and runs the
installed `camstead.exe --remove-firewall-rules`: elevated through UAC,
which names Camstead, or directly when the uninstaller already is an
administrator (no prompt). No netsh call is left in `camstead.iss`. That copy
removes only **this program's** "Camstead hub" rules (each renamed to a
unique name, then removed: the API removes by name); adding rules clears
this program's earlier ones the same way, so another installed copy's
rules now stay. The uninstall log says which way it went (`Firewall:` lines).

What UAC will show: the exe's own details. Unsigned (these builds):
"camstead.exe", Publisher: Unknown. Signed by the workflow: "Camstead"
(`FileDescription`), the signer's name. `camstead.exe` stays `asInvoker`.

## Scripts here

As on 2026-12-04 (`ship.sh`, `hub_checks.ps1`, `build_app.ps1`,
`install_check.ps1`, `embed_run.ps1`, `walk.ps1`), with:

| Change | What |
|---|---|
| `build_app.ps1` step `runner` | builds the runner's C++ tests (`runner_tests`, not part of the app) in the flutter step's CMake tree, and runs them |
| `install_check.ps1 -Firewall` | the installed `camstead.exe --add-firewall-rules 8443 8555` from SSH's administrator token (what the elevated copy does after the prompt), the rules read back, run twice; then a decoy "Camstead hub" rule for another path, the uninstall with `/LOG` while WMI (`Win32_ProcessStartTrace`) lists every process started: no netsh, `camstead.exe` ran, the decoy kept (then removed by its id), ours gone |
| `walk.ps1 -Fake` | the hub tests' fake ONVIF camera (`<Root>\fakes\fake_onvif_camera.exe`) on **loopback only** (no firewall alert), stopped by PID; shot names cleaned for Windows file names |

```sh
PC=<user>@<host> docs/qa/2026-12-05-v1-final/windows/ship.sh hub   # then hub_checks.ps1 on the PC
PC=<user>@<host> docs/qa/2026-12-05-v1-final/windows/ship.sh app   # then build_app.ps1 -Steps embed,flutter,runner,iscc,test
ssh <user>@<host> 'cd /d %USERPROFILE%\camstead-v1 && powershell -NoProfile -ExecutionPolicy Bypass -File install_check.ps1 -Setup out\installer\camstead-0.1.0-windows-x86_64-setup.exe -Firewall'
# on the PC's screen, with the OK of whoever uses it: a one-off scheduled task, /IT
schtasks /Create /TN CamsteadWalk /SC ONCE /SD 01/01/2026 /ST 00:00 /IT /F /TR "powershell -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File C:\Users\<user>\camstead-v1\walk.ps1 -Name tour -Test integration_test\windows_v1_tour_test.dart -Fake -Defines CLEAN_UP=true,CAMERA_HOST=127.0.0.1:18145"
schtasks /Run /TN CamsteadWalk   # … then schtasks /Delete /TN CamsteadWalk /F
```

## Results

| # | Check | Result |
|---|---|---|
| 1 | Hub `cargo fmt --all -- --check` | clean (15 s) |
| 2 | Hub `cargo clippy --workspace --all-targets -j 8 -- -D warnings` | clean (215 s) |
| 3 | Hub `cargo test --workspace --no-fail-fast -j 8` | **1,903 passed, 0 failed, 3 ignored** (1,599 s) |
| 4 | Python sample driver | `Ran 4 tests` OK |
| 5 | Hub library (`camstead-embed`, `--profile embed`, `+crt-static`, `-j 8`) | 487 s, `camstead_embed.dll` 95.3 MB |
| 6 | `flutter build windows --release` (prod example defines, 0.1.0+23) | 376 s; the runner compiles with `/W4 /WX` |
| 7 | Runner C++ tests (`runner_tests`) | **48 ok, 0 failed**: the add arguments (15 cases: no ports, extra or earlier arguments, 0, 65536, signs, spaces, hex, a command, another case…), `--remove-firewall-rules` (exact, not add, nothing before or after), both rules as built (name, program with a non-ASCII path, port, Private, protocol, inbound, allow, enabled), and which rules removal takes (own; own with the path in another case; not another copy's, a longer path, another name) |
| 8 | ISCC | `camstead-0.1.0-windows-x86_64-setup.exe`, 54.2 MB, `NotSigned`; sha256 `c75785c4…07be` |
| 9 | `flutter test --exclude-tags demo-assets --concurrency 8` | **2,510 passed, 422 skipped (goldens off Linux), 0 failed** (182 s) |
| 10 | Silent per-user install, checks, uninstall (`install_check.ps1 -Firewall`) | **pass, 40 checks, 0 failed**: files, shortcut, keys, uninstall entry, no admin to install |
| 11 | The installed `camstead.exe --add-firewall-rules 8443 8555` | exit 0; **2 rules**: "Camstead hub" Inbound Allow TCP 8443 and UDP 8555, **Profile Private**, group Camstead, program `%LOCALAPPDATA%\Programs\Camstead\camstead.exe`; a second run replaces them (still 2) |
| 12 | Silent uninstall (from SSH, already elevated: no prompt) | everything gone, **our firewall rules too**; **no netsh started** during it, `camstead.exe` did; log: `Firewall: …\camstead.exe --remove-firewall-rules (already an administrator)`, `started 1, exit code 0`; **another copy's rule kept** |
| 13 | `desktop_hub_smoke_test` in the window (`CLEAN_UP`, `NO_FIREWALL`) | **pass**: the firewall sheet first (Private note shown, shot), Continue; this computer is the hub (home, sealed, Wi-Fi address first); tray, login item on; a phone asks at `<pc>:8443` (202), approved, its token works (200); window closed, hub answers (200); window back; login item off |
| 14 | `windows_v1_tour_test` in the window (`-Fake`, `CLEAN_UP`) | **pass, 17 shots, no step failed**: Welcome; **firewall sheet** ("Windows asks to allow Camstead", "Only on a Private network"); This computer as the hub; a camera (fake, loopback); **3-step guide** (Add a camera done, Alerts on your phone, Watch away) and **status line** ("1 camera watching · Alerts on"); Settings → Notifications and **the alerts sheet** ("Alerts are on, they show while Camstead runs": Windows asks no permission, so no Turn on or Send test here); **Home/Away cards** both ways; **AI on this hub** (three models, "A computer, 32 cores"); **Plans** (no Cloud AI tab); then demo: **camera tiles** beside live view, **events as sentences** in History, **Popular** brands and **"Get it ready"** (Reolink), **motion zone** (turned on, painted canvas), **sound alerts** (Loud sounds, Crying) |
| 15 | `desktop_journey_test` | **not run**: at this point it tapped `welcome.phoneOnly`, which no longer exists (Welcome has `welcome.start`), and has no `NO_FIREWALL`, so on Windows it would show the real prompt |
| 16 | Left behind | nothing running (camstead, dart, flutter_tester, the fake camera, cargo); no "Camstead hub" rule; no Run entry; the hub's data erased; not installed; scheduled task deleted |

The tour's shots (demo pictures and the fake camera) aren't in git.

## Not checked here

- **The real UAC prompts** (adding and, when not elevated, uninstalling). They show on the secure desktop: a script can't
  see it, answer it or take its picture, and it would hold the
  whole screen until answered. To see it: install
  (`install_check.ps1 … -Keep`, or run the setup), open Camstead, Get
  started → This computer → the firewall sheet → Continue. Expected:
  "camstead.exe", Publisher: Unknown (unsigned). Yes adds row 11's rules;
  uninstalling from Settings → Apps asks again, also naming Camstead, and
  removes them.
- **A phone on a Private network reaching the hub.** The PC's network was
  Public, so the Private-only rules didn't apply to it (by design). With it Private: a phone at
  `https://<pc>:8443/v1/hub` gets an answer once the rules exist.

## Seen, not fixed

- Two **Block** rules named "camstead.exe" (Private and Public) for the
  debug build, made during the 2026-12-04 walk, likely by a Windows Security
  Alert answered with Cancel (that report said no rule had changed). They
  block that debug build only.
- Settings' row says "AI on this computer"; the page it opens is titled "AI
  on this hub".
