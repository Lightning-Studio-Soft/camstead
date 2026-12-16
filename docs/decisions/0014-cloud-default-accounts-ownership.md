# Our cloud by default, accounts, restore and camera ownership

## Context

The goal (2026-10-09) is less friction:

- **Our cloud by default.** Camstead's hosted helpers (domain
  `mycamstead.com`) are the default for remote access and alerts, offered in
  the first-time setup. A VPN or a self-hosted helper stays for power users.
- **Hub or Cloud at first run.** The app's first run lets people choose a
  hub or the cloud.
- **Subscriptions survive a reinstall.** A subscriber who deletes and
  reinstalls the app keeps the subscription.
- **No taking someone's camera.** A camera already set up by someone can't
  be added elsewhere without the owner's consent, or a way for owners to
  reset that.

## Decision

1. **The hub offers Camstead cloud first, but asks.**
   - A fresh hub stays on the home network until its owner finishes setup
     in the app.
   - That step, "Away from home", preselects **Camstead cloud** (free:
     remote video and alerts, no account). "Home only" is the
     alternative; "Your own helper" sits under Advanced.
   - The choice is a hub setting the owner can change in Settings → Hub.
   - `--cloud-url`, `--no-cloud` and the add-on option override it for
     headless installs.
   - One helper URL is enough: the helper says where its rendezvous lives
     (`GET /v1/helper`), because the hosted HTTP and WebSocket APIs are
     separate endpoints.
2. **First run in the app: "Hub" or "Cloud".**
   - **Hub** is today's pairing.
   - **Cloud** is phase 2d's no-hub setup. The phone talks to the cameras,
     and Camstead cloud adds alerts and clips (camera webhook, email,
     FTPS), and remote view through the camera's own P2P (opt-in).
   - Cloud needs an account, because there is no hub to hold the home's
     identity.
3. **Accounts are optional, except where something must outlive the
   phone.**
   - Home use and free remote access need none.
   - An account (Apple, Google or an email code; the `cloud/` auth service)
     is required for:
     - a subscription;
     - the Cloud setup;
     - restoring after a reinstall.
4. **Restore after a reinstall.**
   - **Subscriptions:**
     - entitlements live on the account, never on the device;
     - App Store and Play receipts are checked by the cloud (with the
       stores' server notifications);
     - signing in after a reinstall brings the subscription back;
     - "Restore purchases" relinks a receipt to the signed-in account.
   - **Hub ownership:**
     - an owner may link the hub to their account;
     - a phone signed in to that account can rejoin the hub as owner only
       from the home network;
     - the hub checks a short-lived token signed by our cloud, whose keys
       it pinned when linked;
     - every rejoin is in the activity log and notifies the other owners
       and admins.
   - Without an account: approval from an owner or admin, an invite, or
     the hub's shell (`camstead-hub pair --owner`). (Corrected 2026-10-26
     by ADR 0107: the hub's pairing QR no longer lets a phone in by itself
     once the hub has an owner.)
5. **A camera belongs to one home.**
   - **With a hub:**
     - setup gives the camera a strong generated admin password that only
       that hub knows;
     - adding it anywhere else needs that password, or a factory reset
       (physical access).
   - **In the cloud,** a camera added to an account-linked home is claimed
     by that account (by a hash of its UID or serial). Anyone else gets
     "Belongs to another home":
     - **Ask to join:** the owner approves in the app or by email, which
       makes it an invite, not a transfer.
     - **Take over after a factory reset:** this proves physical access.
       The claim moves and the previous owner is told by email.
   - Owners release a camera by removing it. Lost access to every device
     is recovered through the account's email.

## Consequences

- Remote access works with zero typing for most people. Our helpers now serve
  every user who accepts the default, which stays cheap because they carry no
  video.
- Free homes get a relay allowance (ADR 0015), so the ~1 in 5 networks that
  block direct video still get remote video.
- The hub trusts our cloud for one narrow thing, the owner's rejoin from the
  home network, and only when that owner linked the hub. Everything else stays
  verified by the hub's own keys.
- Accounts and claims live in phase 4a (accounts, plans, IAP) and phase 2d
  (Cloud setup). Phase 2e ships the cloud-by-default part.