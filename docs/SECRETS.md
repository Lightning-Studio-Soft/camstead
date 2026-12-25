# Secrets: what they are and how to rotate them

This file names every secret Camstead uses. It never holds a secret value.
Secret files stay out of git: `.gitignore` ignores them, and
`tools/privacy_check.sh` refuses them (`private/`, `*.p8`, Firebase
configs, env files, private keys).

## GitHub Actions environments

Deploys and release builds run in GitHub Actions ([`RELEASING.md`](RELEASING.md)).
Their secrets are copies of the files below, held as GitHub environment
secrets (`dev`, `release`, `prod`; each deployable from `main` only), set
by `tools/setup_github_repo.sh --sync-secrets`, which never prints a value.
Rotating a file below means running it again. AWS needs no stored key: the
workflows take `camstead-github-deploy-{dev,prod}` (`cloud/infra/github`)
through GitHub's OIDC provider, and the environments hold only those roles'
ARNs (as secrets, so the account id stays masked in public logs).

## Gitignored local files (release & cloud operators)

A maintainer keeps key files in the gitignored `private/<provider>/<purpose>/`;
each script that reads one says which in its header.

| Secret | What it is | Used by | Rotate or revoke |
|---|---|---|---|
| App Store Connect API key | App Store Connect API key (`ASC_KEY_ID`, `ASC_ISSUER`) | Registering bundle ids, capabilities, certificates and profiles; archive signing (`app/tool/ios_release.sh`) and TestFlight uploads (`app/tool/testflight_upload.sh`, by `release.yml`) | App Store Connect → Users and Access → Integrations → App Store Connect API |
| Apple Distribution | Apple Distribution certificate (`.p12`, `p12-password`), App Store provisioning profiles (`*.mobileprovision`), and `keychain-password` | `app/tool/ios_release.sh` and `app/tool/mac_signing_keychain.sh` | Revoke in Apple Developer → Certificates; issue new certificate and profiles |
| Developer ID | Developer ID Application certificate "Lightning Studio LLC" (expires 2028-01-08): key, `.cer`, `.p12` and `p12-password`; imported into a signing keychain of its own on the Mac that builds | Signing and notarizing the macOS hub and desktop downloads (`hub/release/release.sh`, `app/release/desktop.sh`; `app/tool/mac_signing_keychain.sh`) | Only the Account Holder can make one (Apple Developer → Certificates → Developer ID Application, G2, with a new CSR); revoking it stops Macs from opening downloads signed with it |
| Windows signing | Which Artifact Signing account and profile sign (`windows_signing.json`), and the Azure app GitHub signs in as (`github-app.json`: `clientId`, `tenantId`). No key or password: Microsoft keeps the key | Signing the Windows hub and desktop downloads (`hub/release/sign_windows.ps1`; `build.yml`'s `windows-package`) | Azure → the app's federated credential, or its role on the certificate profile: delete it ([`RELEASING.md`](RELEASING.md) "Windows signing") |
| Release tag key | SSH deploy key of the GitHub repository with write access (`private/github/release-tag/id_ed25519`) | The release workflow's `vX.Y.Z` tag (`release.yml`; GitHub's `prod` environment) | The repository's Settings → Deploy keys: delete it, then `docs/RELEASING.md` "The tag's key" |
| Sign in with Apple key | Sign in with Apple private key (`com.mycamstead.app` and web Services ID `com.mycamstead.signin`) | Cloud auth service (SSM `/camstead/<env>/apple/signin`) | Apple Developer → Certificates, Identifiers & Profiles → Keys |
| APNs key | APNs authentication key | Uploaded to Firebase Cloud Messaging for iOS push delivery | Apple Developer → Keys; upload replacement in Firebase → Cloud Messaging |
| In-App Purchase key | App Store Connect In-App Purchase key (App Store Server API) | Cloud commerce service (SSM `/camstead/<env>/apple/iap_key`) | App Store Connect → Users and Access → Integrations → In-App Purchase |
| Firebase service account | Firebase Admin SDK service account JSON | Push relay (SSM `/camstead/<env>/fcm/service_account`) | Google Cloud → IAM → Service accounts → Keys |
| Cloudflare TURN | Cloudflare Realtime TURN key + analytics token (`{"accountId","keyId","keyToken","analyticsToken"}`) | Relay ICE & metering (SSM `/camstead/<env>/cloudflare/turn`) | Rotate TURN key via Cloudflare Realtime API, update SSM, redeploy |
| Cloudflare R2 | Cloudflare R2 bucket credentials & token (`{"accountId","bucket","accessKeyId","secretAccessKey","apiToken"}`) | Cloud recording routes & daily sweep (SSM `/camstead/<env>/cloudflare/r2`) | Cloudflare → R2 → Manage API tokens; update SSM, redeploy |
| Android upload key | Android Play App Signing upload keystore and passwords | Release Android App Bundles (`app/android/app/build.gradle.kts`) | Play Console → Setup → App signing → Request upload key reset |
| Google sign-in clients | Google Sign-In OAuth client configs (web, iOS, Android) | App `--dart-define`s and cloud `GoogleAudiences` | Google Cloud → APIs & Services → Credentials |
| Google Play service account | Google Play Developer API service account JSON | Cloud commerce service (SSM `/camstead/<env>/google/play_service_account`) | Google Cloud → IAM → Service accounts → Keys |
| FTPS ingest token and SSH key | Hubless FTPS ingest server token (`{"host","port","serverToken"}`) and host deploy SSH key | `make ftps-ssm` / `make ftps-deploy` in `cloud/` (SSM `/camstead/<env>/ftps`) | Write new token, update SSM `/camstead/<env>/ftps`, redeploy relay & FTPS host |
| `app/android/app/google-services.json`, `app/ios/Runner/GoogleService-Info.plist` | Firebase mobile client configs | Mobile builds with push enabled | Firebase → Project settings → Your apps |
| `app/env/<env>.json` | App `--dart-define` JSON files (`*.example.json` templates are committed) | `make` targets in `app/` | Edit locally |
| `.privacy-denylist` | Local gitignored denylist (serial numbers, MACs, IPs, personal emails) | `tools/privacy_check.sh` and `tools/publish_history.sh` | Edit locally |
| `hub/.data/` | Local development hub identity, SQLite database (`0600`), and clips | `cd hub && make run` | Delete to reset local dev hub |

Every hub keeps the same kinds of secret in its own `hub.db` (0600) and in
its sealed backups: camera passwords and, set by the owner, the SMTP
password of the hub's own email (ADR 0037). Neither is ever in an API reply
or a log. A camera's own email and FTP passwords stay on the camera (the
hub passes a new one through and keeps nothing). QA test logins
(`docs/qa/2026-10-17-email-ftp`) are made-up test values. So does the
password of a Wi-Fi network the owner switches a camera to (2026-10-18,
ADR 0045): the app sends it to the hub, the hub to the camera's test and
switch, and neither keeps, logs or audits it (nor the network's name in
logs); the camera answers its own masked, and that isn't read.

Matter pairing on iPhone (ADR 0102) uses the keychain group
`365XF65394.com.mycamstead.shared`, shared only by the app and its
`CamsteadMatter` extension. It holds two `camstead.matter` items, both
`WhenUnlockedThisDeviceOnly` and never synced:
- `target`: the hub's addresses, its pinned fingerprint and this phone's
  device token;
- `result`: the hub's answer, or the window's one-time setup code when
  the extension couldn't reach the hub.

They exist only while Apple's sheet is up. The app deletes both when the
sheet closes, and again at launch. Neither is logged.

Camera passwords the hub makes itself ("Secure this camera", 2026-10-17,
ADR 0041) are kept the same way: 24 letters and digits, in `hub.db`
(`cameras.password`; while one is being set, `cameras.pending_password`
holds the new one beside the old) and in its sealed backups, never shown
to anyone. In Phone only they're in the hub inside the app's own database,
in the app's private folder (ADR 0018), sealed with the phone's key below
(ADR 0044). Rotate: `POST
/v1/cameras/{id}/secure` again (the app offers it only while the camera
has its factory login); a camera whose hub is lost is factory reset and
added again. The passwords of other camera users an
owner adds or changes go to the camera and aren't kept. The temporary QA
users of `docs/qa/2026-10-17-admin-network` (`csqa-*`) got random
passwords the probe never stored, and were deleted.

<!-- maker accounts (ADR 0060) -->
**Maker accounts** (Xiaomi, eufy; ADR 0060, only for a camera whose owner
turned on "Uses Xiaomi's servers to connect"): the account's email is the
camera's user and its password the camera's password, kept like any
camera password (`hub.db`'s `cameras.password`; sealed with the phone's
key in Phone only), never in an API answer or a log line, and sent only
to that maker's login. What the login gives back (Xiaomi's
`serviceToken`, `passToken` and `ssecurity`; eufy's auth token, its
session key and the station's cipher keys) and each connection's keys
live in the hub's memory only, so a hub that restarts logs in again.
The owner's opt-in is kept with the camera (`extra.makerCloud`), not a
secret. Rotate: change the password with the maker, then give it to the
hub (`PUT /v1/cameras/{id}/password`). The QA fakes'
(`docs/qa/2026-10-21-cloud-keys`) accounts, ids and keys are made up.

<!-- Tapo's TP-Link password (ADR 0059) -->
**Tapo's TP-Link password** (ADR 0059):
the owner's TP-Link account password, which a Tapo camera or hub checks
itself on the home network for its local API and its encrypted stream.
Kept beside the camera's own password in `hub.db`'s
`cameras.cloud_password` (place `camera-cloud-password`; sealed with the
phone's key in Phone only), carried by sealed backups and "Move to a hub",
only for the `tapo` brand. Never in an API answer, a log line, the
camera's stored details or the cloud; it goes only to the camera (the
secure and TPAP logins prove it without sending it, the old plain login
sends its MD5 over the pinned TLS, the stream a Digest of its hash). What
a login gives back (the `stok`, session keys) lives in memory only.
Rotate: change it with TP-Link (the camera learns it through TP-Link's
cloud), then give it to the hub in the passwords sheet (`PUT
/v1/cameras/{id}/password` with `cloudPassword`). The QA fakes'
(`docs/qa/2026-10-21-tapo`) passwords and device ids are made up.

<!-- Bridges (ADR 0074) -->
**Bridges' logins** (ADR 0074): the login of a server of the owner's that
holds cameras is each of its cameras' password (`hub.db`'s
`cameras.password`; sealed with the phone's key in Phone only), never in
an API answer, a log line or the camera's stored details (`extra` keeps
the server's scheme, port and certificate pin only), and sent only to
that server. A refused one is sent once, then held 30 minutes.
- **Home Assistant** (ADR 0075): a long-lived access token (the owner's
  profile, Security), sent as the WebSocket's login and as REST's
  `Authorization: Bearer`. A camera's own `access_token` attribute (it
  turns over every 5 minutes) is never kept. Rotate: delete the token in
  Home Assistant, make another, give it to the hub (`PUT
  /v1/cameras/{id}/password`, each of the server's cameras).
- **Synology Surveillance Station** (ADR 0076): a DSM account and its
  password, sent only to the NAS's login (POST, never in a URL). The
  session id and each live view path's stream key (it carries the account
  and a key valid about an hour) live in memory only, asked for again at
  each connect. Rotate: change the password in DSM, then in Camstead.
- **Frigate** (ADR 0077): a Frigate user and password (none on port
  5000), sent only to `POST /api/login`. Its JWT (a day) and go2rtc's RTSP
  login, read from Frigate's config for its restream, live in memory
  only. Rotate: change the user's password in Frigate (older tokens stop
  at their refresh), then in Camstead.
- **Blue Iris** (ADR 0078): a Blue Iris user and password; the login
  sends only `MD5("user:session:password")`, and the password goes to
  Blue Iris's RTSP server as its Digest login (the hub's stream source,
  as any camera's). The session lives in memory only. Rotate: change the
  user's password in Blue Iris, then in Camstead.
- **TP-Link Kasa** (ADR 0079; a camera, not a bridge): the TP-Link
  account's email and password are the camera's user and password, kept
  as any camera's (sealed in Phone only) and sent only to the camera, as
  its stream's Basic login over TLS (the certificate pinned when added).
  Rotate: change the TP-Link password in the Kasa app (the camera takes
  it from TP-Link), then in Camstead.
- **DoorBird** (ADR 0080; a camera, not a bridge): a DoorBird user and
  its password, kept as any camera's, sent only to the door station (its
  API's Basic login, over HTTPS where it answers, and its RTSP's). Rotate:
  change the user's password in the DoorBird app, then in Camstead.
- **ESeeCloud and dvr163 devices** (ADR 0081; a camera): the device's own
  login, kept as any camera's. The bubble protocol sends it in plain text
  (as the device's app does), so it goes only to the device on the home
  network. Rotate: change it in the device's menu or app, then in
  Camstead. Newer cameras' `/livestream` stream (ADR 0090) takes the same
  login as HTTP Basic auth, also in plain text on the home network.
- **Flussonic Media Server** (ADR 0092): a login its config names
  (`view_auth` is enough), kept as any camera's, sent only to the server
  as Basic auth (over HTTPS where it answers, its certificate pinned when
  added). Rotate: change it in Flussonic's config, then in Camstead.
- **Milestone XProtect** (ADR 0098): an XProtect user's password, a basic
  user's or a Windows user's (`DOMAIN\name`), kept as any camera's (sealed
  in Phone only), sent only to the system's identity provider: a basic
  user's in the token request through the API Gateway (over HTTPS where it
  answers, its certificate pinned when added), a Windows user's never
  (NTLMv2's challenge and response). The access token it gives stays in
  memory, never stored or logged, and is asked again before it runs out.
  Rotate: change the user's password in XProtect's Management Client (a
  Windows user's in Windows or the domain), then in Camstead.
- **GoPro and Creality K2** (ADR 0091, 0093): no login; nothing is kept.
The QA's tokens and passwords (`docs/qa/2026-10-23-bridges`,
`docs/qa/2026-10-23-more-sources`, `docs/qa/2026-10-23-xprotect`) are made per
run; the real Home Assistant there is onboarded with a random password in
its private folder.

<!-- Ring (ADR 0061) -->
**Ring accounts** (ADR 0061): the account's password and Ring's two-step
code go to Ring's OAuth once, when a Ring camera is added or signed in
again, and are never kept (a sign-in waits in the hub's memory for 15
minutes so each chosen camera is added without another code). What the
hub keeps is Ring's **refresh token** with a random hardware id (base64
JSON `{"rt","hid"}`), as each of the account's cameras' password
(`hub.db`'s `cameras.password`; sealed with the phone's key in Phone
only, ADR 0044), never in an API answer or a log line. Ring answers every
refresh with a new refresh token; the hub stores the newest for every
camera of the account. Access tokens and live-view tickets live in
memory only. The camera's user is the account's email; its host is a
hash of it. Rotate or revoke: sign out the "Camstead hub" device in
Ring's Control Center (the camera shows "Sign in to Ring again"), then
sign in again (`PUT /v1/cameras/{id}/password` with the code). The QA
fake's (`docs/qa/2026-10-21-ring`) account, code, tokens and device ids
are made up.

<!-- Google Nest (ADR 0064) -->
**Google Nest sign-ins** (ADR 0064): each owner brings their own Google
Cloud OAuth client; its **client secret** is typed once in Add camera, and
Google's consent gives a one-time **code** (inside the address the owner
pastes), exchanged once and never kept. What the hub keeps, as each of the
project's cameras' password (`hub.db`'s `cameras.password`; sealed with
the phone's key in Phone only, ADR 0044), is Google's **refresh token**
with the client's id and secret and the Pub/Sub subscription's name
(`nest1.` + base64url JSON `{"rt","cid","cs","sub"}`): every refresh needs
the secret. Never in an API answer or a log line; access tokens, stream
links (`?auth=` tokens), media session ids and event picture tokens live
in memory only. The camera's user is the Device Access project id; its
host is a hash of it. Google's refresh tokens don't turn over. Rotate or
revoke: remove Camstead's access at
`nestservices.google.com/partnerconnections` (or reset the client's
secret in Google Cloud: then add the cameras again), and the camera shows
"Sign in to Google again"; Google also expires an unused token after 6
months, and after 7 days when the OAuth consent screen is left in
"Testing". The QA fake's (`docs/qa/2026-10-22-nest`) project, client,
secret, codes and tokens are made up.
<!-- Arlo (ADR 0065) -->
**Arlo accounts** (ADR 0065): Arlo's tokens last two hours and Arlo gives
no refresh token, so the hub **keeps the account's password**, with a
random device id and Arlo's **trusted-browser cookie** (which skips Arlo's
code), as each of the account's cameras' password (base64 JSON
`arlo1.{"pw","did","bt"}`; `hub.db`'s `cameras.password`; sealed with the
phone's key in Phone only, ADR 0044), never in an API answer or a log
line. The password goes only to Arlo's sign-in (`ocapi-app.arlo.com`);
Arlo's code goes there once and is never kept. Arlo turns the cookie over
at each sign-in; the hub stores the newest. Session tokens, the event
broker's login and stream links (`egressToken`) live in memory only.
Rotate: change the password with Arlo (the cameras show "Sign in to Arlo
again"), then give the new one (`PUT /v1/cameras/{id}/password`, with the
code if Arlo asks); removing the browser in Arlo's app revokes the cookie.
The QA fake's (`docs/qa/2026-10-22-arlo-blink`) account, code, tokens,
certificate authority and device ids are made up.

<!-- Blink (ADR 0066) -->
**Blink accounts** (ADR 0066): the account's password and Blink's PIN go
to Blink's sign-in (`api.oauth.blink.com`) once, when a Blink camera is
added or signed in again, and are never kept (a half-done sign-in waits in
the hub's memory for 15 minutes). What the hub keeps is Blink's **refresh
token** with a random hardware id (base64 JSON `blink1.{"rt","hid"}`), as
each of the account's cameras' password (`hub.db`'s `cameras.password`;
sealed with the phone's key in Phone only, ADR 0044), never in an API
answer or a log line. Blink answers every refresh with a new refresh
token; the hub stores the newest. Access tokens, live-view links and their
connection ids live in memory only. Revoke: sign the hub out in Blink's
app or change the password (the camera shows "Sign in to Blink again"),
then sign in again (`PUT /v1/cameras/{id}/password` with the PIN). The QA
fake's account, PIN, tokens, serials and certificate authority are made up.

<!-- Tuya (ADR 0067) -->
**Tuya cloud projects** (ADR 0067): the owner's own project on Tuya's IoT
Development Platform. Every request to Tuya is signed with the project's
**Access Secret** (HMAC-SHA256; the secret itself is never sent), so the
hub **keeps the Access ID and Access Secret** with the project's data
center (base64url JSON `tuya1.{"id","s","dc"}`) as each of the project's
cameras' password (`hub.db`'s `cameras.password`; sealed with the phone's
key in Phone only, ADR 0044), never in an API answer or a log line. Access
and refresh tokens, the message service's login (an MD5 of the ID and the
secret's MD5) and each view's RTSPS link with its own login live in memory
only. Rotate: reset the Access Secret on Tuya's platform (the cameras show
"Sign in to Tuya again"), then give the new one
(`PUT /v1/cameras/{id}/password`); every camera of the project takes it.
The QA fake's (`docs/qa/2026-10-22-tuya`) Access ID, secrets, tokens, links
and certificate authority are made up.

<!-- SimpliSafe (ADR 0068) -->
**SimpliSafe accounts** (ADR 0068): the account's password and
SimpliSafe's own code go to SimpliSafe's sign-in page (`auth.simplisafe.com`,
in the owner's browser), never to Camstead. The hub gets the address that
page ended on once (its one-time code, exchanged with a PKCE verifier the
hub keeps in memory for 30 minutes) and keeps SimpliSafe's **refresh
token** with the user id (base64 JSON `ss1.{"rt","uid"}`) as each of the
account's cameras' password (`hub.db`'s `cameras.password`; sealed with
the phone's key in Phone only, ADR 0044), never in an API answer or a log
line; the newest when SimpliSafe turns it over. Access tokens, LiveKit
tokens, Kinesis' signed channel addresses and TURN credentials live in
memory only. Revoke: sign out of other devices or change the password in
SimpliSafe's app (the cameras show "Sign in to SimpliSafe again"), then
sign in on SimpliSafe's page again (`PUT /v1/cameras/{id}/password` with
`oauth`). The QA fake's (`docs/qa/2026-10-22-simplisafe-canary`) account,
codes, tokens and TURN password are made up.

<!-- Wyze (ADR 0070) -->
**Wyze accounts** (ADR 0070): the account's password (hashed three times
with MD5, as Wyze's sign-in takes it), the owner's developer API key and
its id (made at developer-api-console.wyze.com, sent as the `apikey` and
`keyid` headers) and Wyze's code go to Wyze's sign-in
(`auth-prod.api.wyze.com`) once, through the hub, and are never kept or
logged. The hub keeps Wyze's **refresh token** with the user id and the
phone id it signs in as (base64url JSON `wyze1.{"rt","uid","pid"}`) as each
of the account's cameras' password (`hub.db`'s `cameras.password`; sealed
with the phone's key in Phone only, ADR 0044), never in an API answer or a
log line; the newest when Wyze turns it over. Access tokens, the Kinesis
channels' signed addresses and their TURN credentials live in memory only.
Revoke: change the password in Wyze's app, or delete the key on Wyze's
console (the cameras show "Sign in to Wyze again"), then sign in again with
the password and a key (`PUT /v1/cameras/{id}/password` with `makerKey`,
then the code). The QA fake's (`docs/qa/2026-10-23-wyze-furbo`) account,
key, code and tokens are made up. `hub/crates/camstead-wyze/src/certs`
holds DigiCert's public Global Root CA certificate, not a secret.

<!-- TUTK (ADR 0082) -->
**TUTK keys** (ADR 0082; Wyze and Xiaomi cameras at home): a Wyze camera's
TUTK **UID** and **ENR** come with Wyze's device list, a Xiaomi camera's
UID with `miss_get_vendor`. The ENR is the camera's key: the auth key its
discovery checks (SHA-256 of the ENR and the MAC, 6 bytes) and the DTLS PSK
(SHA-256 of the ENR) are made from it; both, the UID and the ENR live in
memory only, read from the maker again on each connect (the last ones kept
while the hub runs, so video goes on with the maker's cloud down), never in
`hub.db`, an API answer or a log line (UIDs and ENRs are never logged, not
even in part). They change when the camera is reset or re-added to the
maker's app; nothing to rotate on Camstead's side. The DTLS sessions' keys
are ephemeral. The QA's fakes (`docs/qa/2026-10-23-tutk`) use made-up UIDs,
ENRs and MACs.

<!-- Vivint (ADR 0072) -->
**Vivint accounts** (ADR 0072): the account's password and Vivint's code
go to Vivint's sign-in (`id.vivint.com`) only, never kept. The hub keeps
Vivint's **refresh token** alone (base64url JSON `vivint1.{"rt"}`) as each
of the account's cameras' password (`hub.db`'s `cameras.password`; sealed
with the phone's key in Phone only, ADR 0044), never in an API answer or a
log line; the newest when Vivint turns it over. The access token, the
sign-in step's cookies, the cameras' and the panel's **RTSP logins**, their
addresses and the account's PubNub channel (`mbc`, which is all a
subscriber needs) live in memory only. Revoke: change the Vivint
password or sign out of other devices in Vivint's app (the cameras show
"Sign in to Vivint again"), then sign in again with the code (`PUT
/v1/cameras/{id}/password` with `makerCode`). The QA fake's
(`docs/qa/2026-10-23-vivint-verkada`) account, code, tokens, channel and
RTSP passwords are made up.

<!-- Verkada (ADR 0073) -->
**Verkada organizations** (ADR 0073): the organization's **API key**, made
by its admin in Verkada Command (Admin, API & Integrations; shown once,
with an expiry Verkada lets the admin choose), is kept as each of the
organization's cameras' password (`hub.db`'s `cameras.password`; sealed
with the phone's key in Phone only, ADR 0044), never in an API answer or a
log line, and sent only to Verkada's API (`api.verkada.com` or the
organization's region: `x-api-key` on `POST /token` and on the streaming
token). The organization's id (the cameras' user name) isn't a secret.
Verkada's API token (30 minutes) and the streaming token (a JWT in each
stream request's address) live in memory only. Revoke: delete the key in
Command (the cameras show "Sign in to Verkada again"), make a new one and
give it (`PUT /v1/cameras/{id}/password`); every camera of the
organization takes it. The QA fake's (`docs/qa/2026-10-23-vivint-verkada`)
organization, keys and tokens are made up.

<!-- Roborock (ADR 0094) -->
**Roborock accounts** (ADR 0094): the code Roborock emails goes to
Roborock's sign-in only, never kept. Each vacuum's camera keeps a login of
its own as its password (`hub.db`'s `cameras.password`; sealed with the
phone's key in Phone only, ADR 0044): base64url JSON `rr1.{…}` with the
account's token, its `rriot` keys (the MQTT login and the Hawk signing
key), the vacuum's local key (which seals its messages) and the MD5 of the
camera's pattern, never the pattern itself; never in an API answer or a
log line (`Login`'s `Debug` is redacted). The broker connection and the
WebRTC session live in memory only. Revoke: change the Roborock password
or sign out in Roborock's app; once Roborock's broker refuses the kept
keys (checked against the fake only), the cameras show "Sign in to
Roborock again" (the code once; the account's
other cameras within 15 minutes without one). The QA fake's
(`docs/qa/2026-10-23-more-sources`) account, code, token, keys and
pattern are made up.

<!-- Ivideon (ADR 0101) -->
**Ivideon accounts** (ADR 0101): the account's **password** goes to
Ivideon's token endpoint (`openapi-alpha-eu01.ivideon.com/auth/oauth/
token`, the web app's `web-client`) once, when the owner signs in, and is
never kept or logged. What's kept is Ivideon's **refresh token** with the
owner id, the API's host and the hub's device id (base64url JSON
`iv1.{"rt","owner","api","did"}`) as each of the account's cameras'
password (`hub.db`'s `cameras.password`; sealed with the phone's key in
Phone only, ADR 0044), never in an API answer or a log line; the newest
when Ivideon turns it over. The access token lives in memory, sent only to
the account's API host (Ivideon's domain): as a bearer token for the
camera list, as `access_token` in the live preview's and live stream's
addresses (never logged); the live stream's WebSocket address carries a
key of Ivideon's (never logged). Revoke: change the Ivideon password or
end the hub's session in Ivideon's account (the cameras show "Sign in to
Ivideon again"), then give the password again (`PUT
/v1/cameras/{id}/password`). The QA fake's
(`docs/qa/2026-10-23-ivideon`) account, tokens and keys are made
up.

<!-- HomeKit (ADR 0062) -->
**HomeKit pairings** (ADR 0062): a HomeKit camera's 8-digit setup code
goes to the camera once (SRP: the code itself never crosses the network)
and isn't kept. What the hub keeps is its **pairing** with the accessory:
the hub's controller id and Ed25519 seed, made for that accessory, and
the accessory's id and public key (`hk1.` and base64, as the camera's
password in `hub.db`'s `cameras.password`; sealed with the phone's key in
Phone only, ADR 0044), never in an API answer or a log line. Each
connection's session keys and each stream's SRTP keys live in memory
only. Rotate or revoke: remove the camera in Camstead (the hub removes its
pairing from the camera), or reset the camera (the pairing is then
refused: give the code again, `PUT /v1/cameras/{id}/password`). The QA
fakes' (`docs/qa/2026-10-22-homekit`) setup codes and ids are made up.
<!-- Matter (ADR 0063) -->
**The hub's Matter fabric** (ADR 0063): made on the first Matter camera's
add, on the hub itself: the fabric's **root private key** (P-256; it signs
every camera's operational certificate, so whoever holds it can join the
hub's fabric to any camera that trusts it), the hub's own operational
private key and certificate, and the fabric's **IPK** (identity
protection key). No separate file: each Matter camera keeps the whole
fabric with its node ID and fabric index as its password (`matter1:` and
base64 JSON; `hub.db`'s `cameras.password`, sealed with the phone's key in
Phone only, ADR 0044, carried by backups), never in an API answer or a
log line. The camera's **setup code** (its passcode) goes to the camera
once, over PASE, and is never kept or logged; its commissioning window
closes after the add. Rotate: remove the cameras (each one's fabric is
removed from it), restart the hub, and add them again with new codes (a
hub with no Matter camera makes a new fabric on the next add). Revoke one camera's trust: remove
"Camstead" in the camera's other app. The QA fake's passcodes are the
spec's test values (`20202021`), not secrets.

<!-- phone-hub key (ADR 0044) -->
**The phone hub's key** (Phone only and "Use as hub", ADR 0044): 32 random
bytes each phone's app makes once and never shows, which seals the hub
inside the app's secrets in its `hub.db`. Those are the camera passwords
(and pending ones), automations' rules, clip copy logins and the `meta`
secrets (`hub_email`, `storage_target`, `cloud_alerts`, `backup_key`,
`history_key`, `recording_key`). The database's own data key is in `meta`
`store_secrets_dek`, wrapped by this key.
- **Where:** iOS keeps it in the Keychain, one item (account
  `camstead.phone_hub`, `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`,
  never synced or in a backup). Android keeps it in `no_backup/phone-hub.key`
  in the app's data, wrapped with AES-256-GCM by the Keystore key
  `camstead_phone_hub`, which never leaves the Keystore.
- **Who reads it:** the app, at each hub start (`secretKey` in
  `camstead_hub_start`'s config); on Android also the hub's service at
  boot. It's never logged, never in the service's saved config, never sent
  anywhere.
- **Rotate or revoke:** there's no rotation in the app yet. The store
  rewraps only its data key, so a new key costs one row (`sealed.rs`).
  Settings → Hub → Remove erases what it sealed; the key itself goes when
  the app is uninstalled. A lost key costs the sealed secrets: the app
  asks for each camera's password again, and automations and secret
  settings are made again.
- QA runs (`docs/qa/2026-10-17-phone-keystore`) use a made-up test camera
  password per run, kept in that folder's gitignored `private/`.

A test camera's login (`CAM_USER`, `CAM_PASS`) stays outside the checkout, in
`~/.config/camstead/cam.env` (`0600`, optional). The privacy check reads
`CAM_PASS` from there when present and refuses any file or commit containing
it.

## Hosted Cloud SSM Parameters (`/camstead/<env>/…`)

For deployments of the hosted AWS stack (`cloud/template.yaml`, initialized by
`cloud/infra/ssm-init.sh`):

- `auth/signing_keys` and `auth/otp_pepper` — JWT signing keys and email OTP pepper;
- `e2e/email_code` — synthetic e2e test code (`dev` only, never in `prod`);
- `review/account` — `{"email", "code"}`: the store reviewers' account, which signs in with a fixed 6-digit code instead of an email and gets what a paying user has (`prod` since 2026-12-18; Google Play's "Sign in details" hold the same pair);
- `fcm/service_account` — Firebase Cloud Messaging service account JSON;
- `relay/budget_usd` and `cloudflare/turn` — monthly free-relay cap and Cloudflare TURN credentials;
- `cloudflare/r2` — Cloudflare R2 credentials for optional encrypted cloud recording;
- `apple/signin` and `apple/iap_key` — Sign in with Apple and App Store Server API keys;
- `google/play_service_account` and `google/rtdn` — Play Developer API credentials and RTDN OIDC audience;
- `stripe/api_key` and `stripe/webhook_secret` — Stripe restricted API key (`rk_live_…` in prod) and webhook signing secret (`whsec_…`);
- `plans/launch_at` — optional RFC 3339 launch timestamp for the 90-day Founder window;
- `ftps` — hubless FTPS ingest server host, port, and SHA-256-verified server token;
- `support/inbox` — forwarding destination for inbound `support@` mail.
- `anthropic/api_key` — the Claude API key for Cloud AI (ADR 0116; a plain string or SecureString). The template's `AnthropicKeyParameter` (`ANTHROPIC_KEY_PARAM`, passed by `make deploy`) can name another parameter instead. `make deploy` stops when `ai/enabled` is `true` and the parameter is missing. Absent: Cloud AI is off (`ai_unavailable`). Locally: `ANTHROPIC_API_KEY_FILE` pointing at a gitignored file.
- `ai/enabled` — the switch for Cloud AI (ADR 0116; not a secret, a plain `true`). Cloud AI runs only when it is `true` and the key above resolves; absent (the default): off, and the app offers no Cloud AI. Locally: `AI_ENABLED=true`.
