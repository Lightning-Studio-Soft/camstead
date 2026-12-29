# User flows, and what tests each

Every flow a person can take through the app, read from the code on
2026-12-14: the router's paths (`app/lib/app/router.dart` and each
feature's `*_routes.dart`), the Settings and Hub rows (`settings.*`,
`hub.*` keys), the sheets (`showCs*Sheet`), the links the app opens
(`camstead://pair`, `camstead://plans`, `core/links/incoming_links.dart`)
and the alert's own buttons (`core/push/push_service.dart`: open, snooze,
settings).

**How each flow is tested**, strongest first:

- **J** `<id>`: a journey in `make journeys` (`app/integration_test/journeys/`):
  the real app wiring, a real hub process, the local cloud, one tap at a
  time. Runs headless here in minutes; the release gate.
- **S**: only by the sweeps in `make journeys` (`sweep-routes` opens every
  path in the router, `sweep-taps-N` taps every control on every page and
  needs each to change something). They catch a page that throws, never
  loads, or a dead button, not a wrong result.
- **I** `<file>`: an `app/integration_test/` script run by hand on a device,
  usually against the test camera or a hand-started hub. Not in any gate.
- **W**: widget, bloc or golden tests with fake repositories only. They
  test a screen, not the way through the app.
- **none**.

A flow counts as **covered** only with **J**. The four bugs that started
this list each had **W** tests that passed: what failed
was the wiring between screens, which only **J** sees.

**Setups**: **H** a real hub at home, **P** Phone only (the hub inside the
app, ADR 0012), **D** the desktop app as the hub, **demo**. **States** that
change a flow: signed out or in; hub linked or not; the plan (free, Plus,
Unlimited 30, Unlimited 180, Cloud AI, per-camera); the role (owner,
admin, member, viewer, guest); the hub offline; the cloud offline.

## Counts

| | Flows | J | S only | I | W only | none, by hand or a hub test |
|---|---|---|---|---|---|---|
| All | 131 | 56 | 7 | 30 | 29 | 9 |

So **56 of 131 flows (43 %) have a journey**, 75 don't (7 of those are at
least opened and tapped by the sweeps; 30 have a script someone runs by
hand). None is marked **known bug** now; one that is fails on purpose
until its fix lands (`KnownBug` in the journey: the run calls it
`known` while it fails for that reason, and `FIXED` once it passes).
Count again after adding rows: the last column of each table.

The sweeps' first run (2026-12-14) found 33 dead taps or pages, listed in
`_toTriage` in `sweep.dart` until someone looks at each. Two were clear bugs,
fixed the same day (a clip opened from History over another tab; Hub, Alert
history with no way to link). Of the rest, many are
`InkWell#1` on camera pages the fake camera can't fill, and some may be
taps on what's already chosen. A new one fails the run.

## First run and pairing

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Pair a new hub by its link | H, first phone | Welcome, Pair hub, paste the link, Open cameras | Owner; "Away from home" asked once | J `setup-first-run` |
| Pair by QR | H | Pair hub, scan | as above | I `real_hub_test.dart` |
| Asked whether to sign in, once | first run, signed out | Get started, or Open cameras after pairing; Not now | setting up goes on; never asked again | J `first-run-sign-in`, W `first_sign_in_test.dart` |
| Sign in when asked, as a new hub's owner | first run, H | pair, sign in, Link | the hub is linked, then "Away from home" | J `first-run-sign-in` |
| Pair by `camstead://pair` from outside | H | open the link | Pair page filled, asks first | W |
| Away from home: Camstead | H, owner | answer Camstead | helper on, Cameras | J (every `_home` journey) |
| Away from home: off | H, owner | answer Off | home only, Cameras | J `setup-first-run` |
| Access request (console code on a hub with an owner) | H | paste, wait, the owner approves | paired with the approved role | I `pair_request_test.dart` |
| Owner approves or denies a request | H, owner | Hub, Requests | phone in, or told no | I `pair_request_test.dart` |
| Demo, and leave it | demo | Welcome, Try the demo, Settings, Leave demo | Welcome | J `demo-in-out` |
| Phone only first run | P | Welcome, Just this phone, add a camera | cameras, no hub | I `phone_only_first_run_test.dart` |
| Desktop as the hub, first run | D | the desktop app, Use as hub | hub inside, pair a phone | I `desktop_as_hub_test.dart` |
| No hub yet: set one up (Email me) | signed in or out | Pair hub, No hub yet?, Email me | mail or share sheet | I `hub_setup_shots_test.dart` |
| Certificate changed | H | the hub's certificate changes | Trust asks once | W |

## Setup guide

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| The card on a new home | H, owner | pair, add a camera | "Finish setting up" with its steps | J `setup-guide-reopens` |
| Each step done | H, owner | alerts on, Away set | card gone | J `setup-guide-all-done` |
| Hide, then Settings, Setup guide | H | Hide, Settings, Setup guide | card back | J `setup-guide-reopens` |
| Settings, Setup guide, all done | H, every step done | Settings, Setup guide | the card says done, or a word | J `setup-guide-all-done` |
| Setup guide as a guest or viewer | H, viewer | | steps for the role only | W |
| Setup guide in Phone only | P | | no hub steps | W |

## Cameras and live view

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Add a camera by address (ONVIF) | H, owner | Add camera, address, login | camera listed | J `setup-first-run` |
| Add a camera found on the network | H | Add camera, the found one | camera listed | W |
| Add by brand (Reolink, Tapo, …: 30+ brands) | H | brand, its steps | camera listed | I (one file per brand), W |
| Add a camera another home claimed | H, linked | add it | "Belongs to another home", Ask owner / Take over | J `camera-zero-serial-two-homes` (**new bug**) |
| Camera passwords needed (restored hub) | H | Cameras, Passwords | cameras back | W |
| Live view | H | tap a camera | LIVE | J `setup-first-run` |
| Live view away (rendezvous, TURN) | H, away on | live from outside | LIVE | I `remote_hub_test.dart`, `relay_test.dart` |
| Live grid | H | Live grid | every tile live | W |
| PTZ, presets | H, a PTZ camera | joystick | camera moves | I `real_camera_controls_test.dart` |
| Talk, siren, light | H | live buttons | done; siren asks first | I `real_camera_controls_test.dart` |
| Record now, snapshot | H | live buttons | clip, picture saved | I `manual_recording_test.dart` |
| Rename, groups, remove a camera | H, owner | camera menu | done | W |
| Camera settings pages (detection, privacy masks, Wi-Fi, SD card, FTP, email, sounds, time-lapse, admin) | H | `/camera/:id/...` | each saves | S, W, I `camera_settings_real_test.dart` |
| A camera offline | H | camera unplugged | offline sheet, Check again | W |

## History and events

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| An event in History | H | the camera sees something | "saw a car" in History | J `setup-first-run` |
| Open an event, play its clip | H | History, event | clip plays | J `history-open-clip`, I `owner_clip_test.dart` |
| Filter, search, day | H | History filters | narrowed | W |
| Save, share, trim a clip | H | clip actions | saved / shared | W |
| Hub recording timeline (24/7) | H, recording on | camera, Recordings | scrub, export | I `hub_recording_real_test.dart` |
| SD card recordings | H, camera with SD | Recordings | plays | I `recordings_real_hub_test.dart` |

## Alerts, Home and Away

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Turn alerts on | H | Settings, Alerts, Turn on | iOS asked, on | J `setup-guide-all-done` |
| Send a test alert | H | Alerts, Send test | alert arrives | I `push_test.dart` |
| Per-camera alerts, Home and Away | H | Alerts, a camera | kept by the hub | W |
| Snooze alerts | H | Alerts, Snooze | snoozed, ends | W |
| Alert's buttons: open, snooze, settings | H, locked phone | the alert | the right page | by hand |
| Switch Home / Away | H, owner | Cameras, mode | hub in that mode | J `home-away-switch` |
| Home / Away rules, geofence | H | Home & Away | switches by itself | I `geofence_real_hub_test.dart` |
| Away alerts on the hub inside the app | P | Hub, Away alerts | alerts away | I `away_alerts_test.dart` |
| Automations | H | Settings, Automations, add | runs | I `controls_automation_real_test.dart` |
| Local AI (the hub's) | H | Settings, Local AI | events labelled | W |

## Sharing and roles

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Invite a guest, they pair | H, owner | Hub, Invite | guest sees cameras, no settings | J `guest-invited-removed` |
| Remove a person | H, owner | People, Remove | their app back to Welcome | J `guest-invited-removed` |
| Invite with groups or per-camera access | H, owner | Invite, choose cameras | only those | I `sharing_test.dart` |
| Guest hours | H, guest | outside hours | told when | I `sharing_away_test.dart` |
| Viewer, member, admin: what shows | H | each role | rows per role | I `roles_test.dart`, W |
| Make someone owner | H, owner | Person, Make owner | roles swap | W |

## Account

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Sign in by email code | any | Settings, Account, Continue with email | signed in | J `account-sign-in-out` |
| Sign out | signed in | Account, Sign out | signed out | J `account-sign-in-out` |
| Sign in with Apple / Google | any | Account, Apple | signed in | I `browser_sign_in_desktop_test.dart` (desktop); phone by hand |
| Agree to the terms at sign-in | any | Account: the line above the buttons, its two pages, sign in | the cloud has the account's agreement | J `account-terms-sign-in` |
| Terms: before pairing, and after they change | no agreement, then older terms | Pair (Not now, then Agree); home: "We've updated our terms", live view, Share | asked once at home; live view never waits; sharing waits | J `terms-gate` |
| Delete the account | signed in | Account, Delete, confirm | gone; same email is a new account | J `account-delete` |
| Signed-in devices, sign one out | signed in | Account, a device | out | W |
| Link the hub to the account | H, owner, signed in | Hub, Account, Link | linked; the cloud lists the home | J `hub-link-unlink` |
| Unlink | H, linked | Hub, Account, Unlink | not listed | J `hub-link-unlink` |
| Back up, restore on a new hub | H, linked | Hub, Backup; new hub, Restore | cameras back | I `restore_link_test.dart`, `restore_rejoin_test.dart` |
| Someone of the home gets a new phone | H linked, a member signed in | new phone: Get started (or Restore), sign in, Rejoin | back as what they were; removed people aren't | J `member-new-phone` |
| A new iPhone set up from a backup, the owner's | H linked; the list of homes came along, its keys and the sign-in didn't | Sign in, Rejoin; closed and opened again | the owner again, and the cameras | J `backup-owner`, W `hub_sessions_test.dart` |
| A new iPhone set up from a backup, someone the hub doesn't know | the same, at home | Sign in, Ask owner | the home is found, and it waits for the owner | J `backup-asks` |
| Ask to join: the hub doesn't know this account | H linked, new phone at home | Sign in (or Get started, sign in), Ask owner; closed and opened again | waits, then in by itself as what the owner chose; nothing found away from home | J `ask-to-join`, W `homes_screens_test.dart`, `first_sign_in_test.dart` |
| Let someone in who asks | H linked, owner | Account, Requests, Approve | only their phone opens the invite; role and cameras as chosen | J `owner-lets-in` |
| Ask to join: denied, taken back, a hub nobody linked | new phone at home | Ask owner | says so; Scan invite still works | W `ask_home_cubit_test.dart`, `homes_screens_test.dart` |
| "Get started" tapped first on a new phone | phone only, no camera | Cameras, Sign in, Rejoin | the home opens | W `empty_scan_test.dart`, `homes_screens_test.dart` |
| Move from Phone only to a hub | P to H | Move to a hub | cameras on the hub | I `phone_to_hub_test.dart` |
| Phone only beside a hub | H and P | Settings, Add another home, Phone only, a name | both homes on the phone | W `add_home_test.dart` |
| Hub email | H, owner | Settings, Email | sends | W |

## Plans (Plus, bundles, store)

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Buy Plus monthly, free month | signed in, eligible | Plans, Try free | Plus; one thank you; finished with the store | J `plus-buy-monthly` |
| One purchase delivered twice | signed in | Plans, Subscribe (StoreKit sends it twice) | one thank you | J `plus-duplicate-delivery` |
| Cancel the store's sheet | signed in | Subscribe, cancel | still free, can buy again | J `plus-cancelled-sheet` |
| Ask to buy (pending) | signed in, child | Subscribe | "Waiting for the payment", then Plus | J `plus-ask-to-buy` |
| The store fails | signed in | Subscribe | a word, can try again | J `plus-store-failed` |
| Apple ID pays on another Camstead account | signed in | Restore purchases, Move here | Plus here, not there | J `plus-other-account` |
| Buy while signed out | signed out | Subscribe | sign in, back to Plans, buy | J `plus-signed-out` |
| Cancelled, payment failed, ended | Plus | the store says so | the page says so; can buy again | J `plus-expires` |
| Buy each bundle, monthly and yearly | signed in | Plans, tab, period, Subscribe | that tier | J `plans-each-bundle` |
| Lifetime, top-ups, extras | signed in | Plans | bought | W |
| Stripe Checkout (desktop) | D, signed in | Plans, Subscribe in the browser | Plus | I `stripe_desktop_test.dart` |
| Plus on another store already (Play / Stripe) | signed in | Plans | Switch refused, says where | W |
| The real StoreKit sheet | iPhone | Subscribe | Apple's sheet | by hand |

## Cloud recording

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| A plan for one camera | H, linked | Cloud recording, camera, Subscribe | tier bought, clips upload, clip plays | J `recording-per-camera` |
| Same, hub not linked | H, signed in, not linked | Cloud recording, camera, Subscribe | a way to link, then recorded | J `recording-hub-not-linked` |
| Just after linking | H, linked a moment ago | Cloud recording | cameras listed | J `recording-hub-not-linked` (the 401 itself: the hub test `a_refused_ask_is_asked_again_once_the_rendezvous_is_ready`) |
| A bundle records every camera | H, linked, and the hub asked the cloud already | buy it | the hub has the plan within 15 s, clips upload with nothing else to do | J `recording-bundle-clips` |
| Bought first, then linked | H, signed in, not linked | buy Cloud AI, Link in the offer that follows | the same | J `recording-bundle-before-link` |
| Restored, upgraded, ended, granted; another hub; a hub away at the time | H, linked | the plan changes | each hub is told once, when it can be reached | W `hub_plan_sync_test.dart` |
| Paid for, the hub doesn't have it yet | H, linked, bundle | Cloud recording | "Starting on your hub", then Retry; never "recorded" | W `cloud_recording_cubit_test.dart` |
| Bought on the website, no app near | H, linked, app closed | buy Cloud AI over the cloud's API | the cloud's notice: the hub records within seconds, a clip uploads | J `recording-bought-app-closed`; cloud e2e `a_linked_hub_hears_its_plan_change` |
| The hub was offline when it was bought | H, linked | the hub reconnects | it asks for the plan when the rendezvous is ready | hub test `the_clouds_plan_notice_and_each_reconnection_ask_at_once` |
| A plan bought elsewhere, the next alert | H, linked | the next alert | the hub asks for the plan | hub test `a_plan_bought_elsewhere_shows_in_the_next_alert` |
| A bundle doesn't ask a camera price | H, Cloud AI | Cloud recording, camera | no price | J `recording-paid-bundle` |
| Leave one camera out of the bundle | H, bundle | camera, Off | stops uploading | none |
| Bundle cancelled or expired | H, bundle | the store ends it | cameras end, clips until deleteAt | none |
| Fair-use cap warning, full | H, bundle | usage over 80 %, 100 % | amber bar, sub stream only | none |
| Remove a camera's plan | H, per-camera | Remove, confirm | ends | W |
| Replace the camera's own FTP | H, camera with FTP | Subscribe, Replace | plan, FTP off | W |
| Phone only: the camera uploads itself | P | Cloud recording, camera | FTPS plan | I `organize_phone_only_test.dart` |
| Clip keys (end-to-end sealed clips) | H | Cloud recording, Keys | other phones can read | W |

## Cloud AI

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Without the plan: what it adds | H, linked, free | Settings, Cloud AI, See plans | Plans | J `ai-describe-and-ask` |
| Buy Cloud AI, turn it on (consent) | H, linked | Plans, Cloud AI; Cloud AI, switch, Turn on | on | J `ai-describe-and-ask` |
| Events described | H, Cloud AI on | the camera sees something | a caption | J `ai-describe-and-ask` |
| Ask | H, Cloud AI on | Ask, a question | an answer | J `ai-describe-and-ask` |
| Daily summary | H, Cloud AI on | the morning | a summary | none |
| Owner only: a member sees it off | H, member | Cloud AI | "owner only" | W |
| Cloud offline | H, the cloud down | Cloud AI | short offline state | W |

## The hub

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Hub offline, back | H | the hub stops, starts | offline shown, then cleared by itself | J `hub-offline-back` |
| Rename the hub | H, owner | Hub, Name | renamed | S, W |
| Activity log | H | Hub, Activity | entries | S, W |
| Camera time | H | Hub, Camera time | set | S, W |
| Clip storage (disk, NAS) | H | Settings, Storage | saved | I `storage_real_hub_test.dart` |
| Relay (away viewing) usage | H, Plus | Hub, Relay | usage | I `relay_test.dart` |
| Use this phone as the hub, and off | P | Hub, Use as hub | on / off | I `use_as_hub_test.dart`, `use_as_hub_off_test.dart` |
| Forget the hub | H | Hub, Forget, confirm | Welcome | W |
| Desktop app update | D | Settings, Update | download page | S |
| Pair another phone from the hub | D | Hub, Pair a phone | QR | I `desktop_hub_test.dart` |

## Settings that only change the app

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Appearance: theme, dark, text size | any | Settings, Appearance | applied | S, W (goldens) |
| App lock: set, verify, off | any | Settings, App lock | asks on open | I `app_lock_test.dart` |
| About, terms, privacy | any | Settings, About | pages open | S |
| Developer menu | debug builds | `/dev` | | not swept (not in store builds) |

## Every page, every button (sweeps)

| Flow | Setup / state | Steps | Expected end | Test |
|---|---|---|---|---|
| Every router path opens | H owner | each path with this home's ids | no exception, loads in 15 s, not empty | J `sweep-routes` |
| Same, in the demo | demo | as above | as above | J `sweep-routes-demo` |
| Every control on every page | H owner | tap each once | each changes something | J `sweep-taps-1` … `sweep-taps-8` |
| Every toast or empty state that asks for something has its button | any | | a button, or a reason in `askAllowed` | J (every journey checks its toasts; `sweep-routes` every empty state) |

## What can't be automated here (by hand)

Run before a store release.

- Apple's real StoreKit sheet: buy, cancel, Ask to Buy, on a sandbox
  account (an iPhone, in TestFlight).
- Google Play's real billing sheet (an Android phone, Play's
  internal track).
- An alert on a locked phone, its picture, and its buttons (open, snooze,
  settings), on iOS and Android.
- Sign in with Apple and Google on a phone.
- Live view away from home on mobile data.
- The test camera: PTZ, talk, light, Wi-Fi, SD card (with the
  camera lock, `agent-notes/owners-camera.md`; never the siren unasked).
